//! Sound through WASAPI, built into Windows: a microphone, or what the PC plays (loopback, nothing to
//! install), always as 48 kHz 16-bit stereo whatever the device's own format.

use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};

use crate::media::{init_thread, RATE};
use crate::text;

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) mod apps;

/// Every source gives stereo.
pub const CHANNELS: usize = 2;

#[derive(Serialize, Clone, Debug)]
pub struct Microphone {
    pub id: String,
    pub name: String,
    pub muted: bool,
}

/// The microphones plugged in, and the id of the one Windows uses by default, if any.
#[derive(Serialize)]
pub struct Microphones {
    pub list: Vec<Microphone>,
    pub default: Option<String>,
}

/// What can be recorded: a microphone (`None`: the one Windows uses by default), the PC's own sound, or one
/// application alone, which never turns into the PC's sound.
#[derive(Clone, Debug)]
pub enum Input {
    Mic(Option<String>),
    System,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    App(apps::App),
}

/// # Safety
/// COM is initialized on the calling thread (`init_thread`).
unsafe fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    // SAFETY: the caller initialized COM on this thread.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// # Safety
/// `text` is a null-terminated string allocated with `CoTaskMemAlloc`, unused after this call.
unsafe fn take(text: PWSTR) -> String {
    // SAFETY: the caller hands over a valid CoTaskMem string; it is read once, then freed once.
    unsafe {
        let value = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as *const _));
        value
    }
}

/// # Safety
/// COM is initialized on the calling thread (`init_thread`).
unsafe fn describe(device: &IMMDevice) -> windows::core::Result<Microphone> {
    // SAFETY: COM is initialized (caller); `GetId` and `PropVariantToStringAlloc` return CoTaskMem
    // strings, which `take` frees.
    let (id, name) = unsafe {
        let id = take(device.GetId()?);
        let store = device.OpenPropertyStore(STGM_READ)?;
        let name = take(PropVariantToStringAlloc(
            &store.GetValue(&PKEY_Device_FriendlyName)?,
        )?);
        (id, name)
    };
    // SAFETY: COM is initialized on this thread (caller).
    let muted = unsafe { device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
        .and_then(|volume| unsafe { volume.GetMute() })
        .inspect_err(|error| eprintln!("microphone {name}: mute state: {error}"))
        .is_ok_and(|muted| muted.as_bool());
    Ok(Microphone { id, name, muted })
}

pub fn microphones() -> Result<Microphones, String> {
    // SAFETY: called after COM initialization in microphones_from.
    microphones_from(|| unsafe { enumerator() })
}

fn microphones_from(
    enumerator: impl FnOnce() -> windows::core::Result<IMMDeviceEnumerator>,
) -> Result<Microphones, String> {
    let _com = init_thread()?;
    // SAFETY: `init_thread` initialized COM on this thread.
    unsafe {
        let enumerator = enumerator().map_err(text)?;
        let all = enumerator
            .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
            .map_err(text)?;
        let mut found = Vec::new();
        for index in 0..all.GetCount().map_err(text)? {
            match all.Item(index).and_then(|device| describe(&device)) {
                Ok(microphone) => found.push(microphone),
                Err(error) => eprintln!("microphone {index}: {error}"),
            }
        }
        let default = enumerator
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .ok()
            .and_then(|device| device.GetId().ok())
            .map(|id| take(id));
        Ok(Microphones {
            list: found,
            default,
        })
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
#[derive(Debug)]
pub(crate) struct Packet {
    pub at: i64,
    pub position: u64,
    pub discontinuity: bool,
    pub stereo: Vec<i16>,
}

#[derive(Default)]
struct Buffer {
    raw: Vec<i16>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    timed: Option<std::collections::VecDeque<Packet>>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    frames: usize,
}

impl Buffer {
    fn dated(&self) -> bool {
        #[cfg(any(test, all(debug_assertions, feature = "studio")))]
        return self.timed.is_some();
        #[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
        false
    }

    fn push(&mut self, pcm: &[i16], _at: u64, _position: u64, _flags: u32) {
        #[cfg(any(test, all(debug_assertions, feature = "studio")))]
        if let Some(queue) = &mut self.timed {
            let frames = pcm.len() / CHANNELS;
            if frames == 0
                || frames > RATE as usize
                || _at > i64::MAX as u64
                || _flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0
            {
                return;
            }
            // A stalled writer loses old sound, never the timestamps of newer packets.
            while queue.len() >= 256 || self.frames + frames > RATE as usize {
                let Some(old) = queue.pop_front() else { return };
                self.frames -= old.stereo.len() / CHANNELS;
            }
            self.frames += frames;
            queue.push_back(Packet {
                at: _at as i64,
                position: _position,
                discontinuity: _flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0,
                stereo: pcm.to_vec(),
            });
            return;
        }
        self.raw.extend_from_slice(pcm);
    }
}

/// A sound being captured on a thread of its own, until dropped.
pub struct Source {
    samples: Arc<Mutex<Buffer>>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub(crate) endpoint: String,
    /// The loudest sample since the last `level`.
    peak: Arc<AtomicU16>,
    stop: Arc<AtomicBool>,
    /// The capture stopped on an error after it started, as when the device is unplugged.
    lost: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Source {
    /// Starts capturing; fails when the device is absent or will not open.
    pub fn start(input: Input) -> Result<Source, String> {
        Self::open(input, None, Buffer::default())
    }

    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub(crate) fn timed(input: Input, endpoint: Option<String>) -> Result<Source, String> {
        Self::open(
            input,
            endpoint,
            Buffer {
                timed: Some(Default::default()),
                ..Default::default()
            },
        )
    }

    fn open(input: Input, endpoint: Option<String>, buffer: Buffer) -> Result<Source, String> {
        let samples = Arc::new(Mutex::new(buffer));
        let peak = Arc::new(AtomicU16::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let lost = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::channel();
        let (into, high, halt, failed) =
            (samples.clone(), peak.clone(), stop.clone(), lost.clone());
        let thread = thread::spawn(move || {
            if let Err(error) = capture(input, endpoint, &into, &high, &halt, &ready) {
                eprintln!("sound: {error}");
                failed.store(true, Ordering::SeqCst);
                let _ = ready.send(Err(error));
            }
        });
        let _endpoint = started
            .recv()
            .map_err(|_| "the sound did not start".to_string())??;
        Ok(Source {
            samples,
            #[cfg(any(test, all(debug_assertions, feature = "studio")))]
            endpoint: _endpoint,
            peak,
            stop,
            lost,
            thread: Some(thread),
        })
    }

    /// True once, at the first call after the capture stopped on an error.
    pub fn lost(&self) -> bool {
        self.lost.swap(false, Ordering::SeqCst)
    }

    /// The samples captured since the last call, interleaved stereo.
    pub fn take(&self) -> Vec<i16> {
        std::mem::take(&mut self.samples.lock().unwrap().raw)
    }

    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub(crate) fn packets(&self) -> std::collections::VecDeque<Packet> {
        let mut buffer = self.samples.lock().unwrap();
        buffer.frames = 0;
        std::mem::take(buffer.timed.as_mut().expect("a dated project input"))
    }

    /// The loudest sample since the last call, from 0 to 1.
    pub fn level(&self) -> f32 {
        self.peak.swap(0, Ordering::SeqCst) as f32 / i16::MAX as f32
    }

    pub(crate) fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The sound to read, and the identity a project opens it again with (`dated`).
///
/// # Safety
/// COM is initialized on the calling thread (`init_thread`).
unsafe fn open_client(
    input: &Input,
    endpoint: Option<String>,
    dated: bool,
) -> Result<(IAudioClient, String), String> {
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    if let Input::App(app) = input {
        // SAFETY: COM is initialized on this thread (caller).
        return Ok((unsafe { apps::client(app) }?, app.id.clone()));
    }
    // SAFETY: COM is initialized on this thread (caller); `GetId` returns a CoTaskMem string, which `take` frees.
    unsafe {
        let enumerator = enumerator().map_err(text)?;
        let device = match (input, &endpoint) {
            (_, Some(id)) | (Input::Mic(Some(id)), None) => {
                enumerator.GetDevice(&HSTRING::from(id.as_str()))
            }
            (Input::Mic(None), None) => enumerator.GetDefaultAudioEndpoint(eCapture, eConsole),
            (_, None) => enumerator.GetDefaultAudioEndpoint(eRender, eConsole),
        }
        .map_err(|_| "absent".to_string())?;
        let id = if dated {
            let id = take(device.GetId().map_err(text)?);
            if id.is_empty() {
                return Err("missing endpoint identity".into());
            }
            id
        } else {
            String::new()
        };
        Ok((device.Activate(CLSCTX_ALL, None).map_err(text)?, id))
    }
}

fn capture(
    input: Input,
    endpoint: Option<String>,
    into: &Mutex<Buffer>,
    peak: &AtomicU16,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<String, String>>,
) -> Result<(), String> {
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    if matches!(input, Input::Mic(_)) && std::env::var_os("KEENSHOT_DEV_MIC_TONE").is_some() {
        return tone(into, peak, stop, ready);
    }
    let _com = init_thread()?;
    // SAFETY: `init_thread` initialized COM on this thread. `GetBuffer` returns `frames` frames of
    // `CHANNELS` i16 samples (the format set below), valid until the matching `ReleaseBuffer`.
    unsafe {
        // A resumed project must reopen the original endpoint even if the default changed.
        let dated = into.lock().unwrap().dated();
        let (client, id) = open_client(&input, endpoint, dated)?;
        let block = (CHANNELS * 2) as u16;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: CHANNELS as u16,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * block as u32,
            nBlockAlign: block,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // Windows converts from the device's format to this one.
        let mut flags =
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if !matches!(input, Input::Mic(_)) {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None)
            .map_err(text)?;
        let reader: IAudioCaptureClient = client.GetService().map_err(text)?;
        client.Start().map_err(text)?;
        let _ = ready.send(Ok(id));
        // Debug builds only: KEENSHOT_DEV_MIC_STOP=<seconds> fails a microphone that long after it starts,
        // as an unplugged one does (`AUDCLNT_E_DEVICE_INVALIDATED`).
        let fail_at = std::env::var("KEENSHOT_DEV_MIC_STOP")
            .ok()
            .and_then(|seconds| seconds.parse().ok())
            .filter(|_| cfg!(debug_assertions) && matches!(input, Input::Mic(_)))
            .map(|seconds| Instant::now() + Duration::from_secs(seconds));
        #[cfg(any(test, all(debug_assertions, feature = "studio")))]
        let mut read = 0;
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(10));
            // Asked before the last packets are read, so none of them is left behind.
            #[cfg(any(test, all(debug_assertions, feature = "studio")))]
            let ended = matches!(&input, Input::App(app) if app.ended());
            if fail_at.is_some_and(|at| Instant::now() >= at) {
                return Err("stopped (KEENSHOT_DEV_MIC_STOP)".into());
            }
            while reader.GetNextPacketSize().map_err(text)? > 0 {
                let (mut data, mut frames, mut state) = (std::ptr::null_mut(), 0, 0);
                let (mut position, mut at) = (0, 0);
                reader
                    .GetBuffer(
                        &mut data,
                        &mut frames,
                        &mut state,
                        dated.then_some(&mut position),
                        dated.then_some(&mut at),
                    )
                    .map_err(text)?;
                // Windows leaves the position of an application at zero.
                #[cfg(any(test, all(debug_assertions, feature = "studio")))]
                if matches!(input, Input::App(_)) {
                    position = read;
                    read += u64::from(frames);
                }
                let count = frames as usize * CHANNELS;
                let mut samples = into.lock().unwrap();
                if state & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    if dated {
                        samples.push(&vec![0; count], at, position, state);
                    } else {
                        let length = samples.raw.len() + count;
                        samples.raw.resize(length, 0);
                    }
                } else {
                    let read = std::slice::from_raw_parts(data as *const i16, count);
                    let loudest = read
                        .iter()
                        .map(|sample| sample.unsigned_abs())
                        .max()
                        .unwrap_or(0);
                    peak.fetch_max(loudest.min(i16::MAX as u16), Ordering::SeqCst);
                    samples.push(read, at, position, state);
                }
                drop(samples);
                reader.ReleaseBuffer(frames).map_err(text)?;
            }
            // Windows would go on with silence, and says nothing.
            #[cfg(any(test, all(debug_assertions, feature = "studio")))]
            if ended {
                return Err("the application closed".into());
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}

/// Debug builds only: with KEENSHOT_DEV_MIC_TONE set, a trial hears this instead of a microphone, and records nobody. A
/// tone of 50 ms starts at each second of the clock its packets are dated with.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn tone(
    into: &Mutex<Buffer>,
    peak: &AtomicU16,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<String, String>>,
) -> Result<(), String> {
    use crate::media::SECOND;
    let now = || crate::record::date().ok_or("no clock");
    let _ = ready.send(Ok("tone".into()));
    let (mut at, mut position) = (now()?, 0);
    while !stop.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(10));
        while at + SECOND / 100 <= now()? {
            let part = (0..480).flat_map(|n| {
                let since = (at + n * SECOND / i64::from(RATE)) % SECOND;
                let turns = since as f64 / SECOND as f64 * 1000. * std::f64::consts::TAU;
                let loud = if since < SECOND / 20 { 8000. } else { 1. };
                [(turns.sin() * loud) as i16; CHANNELS]
            });
            let part: Vec<_> = part.collect();
            let loudest = part.iter().map(|sample| sample.unsigned_abs()).max();
            peak.fetch_max(loudest.unwrap_or(0), Ordering::SeqCst);
            into.lock().unwrap().push(&part, at as u64, position, 0);
            (at, position) = (at + SECOND / 100, position + 480);
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Feed the same queues and one-shot device loss flag as the WASAPI thread.
    #[derive(Default)]
    pub(crate) struct Feed {
        samples: Arc<Mutex<Buffer>>,
        lost: Arc<AtomicBool>,
        peak: Arc<AtomicU16>,
    }

    impl Feed {
        pub fn source(&self) -> Source {
            Source {
                samples: self.samples.clone(),
                endpoint: "fixture".into(),
                lost: self.lost.clone(),
                peak: self.peak.clone(),
                stop: Default::default(),
                thread: None,
            }
        }

        pub fn timed(&self) -> Source {
            self.samples.lock().unwrap().timed = Some(Default::default());
            self.source()
        }

        pub fn push(&self, at: i64, position: u64, stereo: &[i16]) {
            if let Some(peak) = stereo.iter().map(|sample| sample.unsigned_abs()).max() {
                self.peak.fetch_max(peak, Ordering::SeqCst);
            }
            self.samples
                .lock()
                .unwrap()
                .push(stereo, at as u64, position, 0);
        }

        pub fn unplug(&self) {
            self.lost.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn project_recording_bounds_both_packet_count_and_pcm_and_rejects_bad_dates() {
        let feed = Feed::default();
        let source = feed.timed();
        for n in 0..300 {
            feed.push(n, n as u64, &[1, 2]);
        }
        let packets = source.packets();
        assert_eq!(packets.len(), 256);
        assert_eq!(packets[0].at, 44);
        for n in 0..110 {
            feed.push(n, n as u64, &[1; 960]);
        }
        feed.samples.lock().unwrap().push(
            &[2, 3],
            110,
            110,
            AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32,
        );
        let packets = source.packets();
        assert_eq!(packets.len(), 100);
        assert_eq!(packets[0].at, 10);
        assert_eq!(packets[99].at, 109);
    }

    #[test]
    fn unplug_is_reported_once_and_preserves_queued_samples() {
        let feed = Feed::default();
        let source = feed.source();
        feed.push(0, 0, &[20, 30]);
        feed.unplug();
        assert!(source.lost());
        assert_eq!(source.take(), [20, 30]);
        assert!(!source.lost());
        assert!(source.take().is_empty());
    }

    #[test]
    fn review_audio_setup_error_releases_com() {
        std::thread::spawn(|| {
            assert!(microphones_from(|| Err(windows::core::Error::empty())).is_err());
            crate::media::assert_com_released();
        })
        .join()
        .unwrap();
    }

    #[test]
    fn the_pc_sound_and_the_microphones_can_be_read() {
        // GitHub's machines have no sound device: this runs on a PC only (`pnpm check`).
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            return;
        }
        let Microphones {
            list: microphones,
            default,
        } = microphones().unwrap();
        println!(
            "{} microphone(s), default {default:?}: {microphones:?}",
            microphones.len()
        );
        let system = Source::start(Input::System).unwrap();
        thread::sleep(Duration::from_millis(300));
        // Loopback gives nothing while the PC plays nothing: only check that it runs.
        println!("system: {} samples", system.take().len());
        if default.is_some() {
            let mic = Source::start(Input::Mic(None)).unwrap();
            thread::sleep(Duration::from_millis(300));
            let taken = mic.take().len();
            assert!(
                taken > RATE as usize * CHANNELS / 10,
                "{taken} samples in 300 ms"
            );
        }
    }
}
