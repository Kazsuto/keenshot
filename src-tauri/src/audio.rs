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

/// What can be recorded: a microphone (`None`: the one Windows uses by default), or the PC's own sound.
#[derive(Clone, Debug)]
pub enum Input {
    Mic(Option<String>),
    System,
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

/// A sound being captured on a thread of its own, until dropped.
pub struct Source {
    samples: Arc<Mutex<Vec<i16>>>,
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
        let samples = Arc::new(Mutex::new(Vec::new()));
        let peak = Arc::new(AtomicU16::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let lost = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::channel();
        let (into, high, halt, failed) =
            (samples.clone(), peak.clone(), stop.clone(), lost.clone());
        let thread = thread::spawn(move || {
            if let Err(error) = capture(input, &into, &high, &halt, &ready) {
                eprintln!("sound: {error}");
                failed.store(true, Ordering::SeqCst);
                let _ = ready.send(Err(error));
            }
        });
        started
            .recv()
            .map_err(|_| "the sound did not start".to_string())??;
        Ok(Source {
            samples,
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
        std::mem::take(&mut *self.samples.lock().unwrap())
    }

    /// The loudest sample since the last call, from 0 to 1.
    pub fn level(&self) -> f32 {
        self.peak.swap(0, Ordering::SeqCst) as f32 / i16::MAX as f32
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn capture(
    input: Input,
    into: &Mutex<Vec<i16>>,
    peak: &AtomicU16,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let _com = init_thread()?;
    // SAFETY: `init_thread` initialized COM on this thread. `GetBuffer` returns `frames` frames of
    // `CHANNELS` i16 samples (the format set below), valid until the matching `ReleaseBuffer`.
    unsafe {
        let enumerator = enumerator().map_err(text)?;
        let device = match &input {
            Input::Mic(Some(id)) => enumerator.GetDevice(&HSTRING::from(id.as_str())),
            Input::Mic(None) => enumerator.GetDefaultAudioEndpoint(eCapture, eConsole),
            Input::System => enumerator.GetDefaultAudioEndpoint(eRender, eConsole),
        }
        .map_err(|_| "absent".to_string())?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(text)?;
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
        if matches!(input, Input::System) {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None)
            .map_err(text)?;
        let reader: IAudioCaptureClient = client.GetService().map_err(text)?;
        client.Start().map_err(text)?;
        let _ = ready.send(Ok(()));
        // Debug builds only: KEENSHOT_DEV_MIC_STOP=<seconds> fails a microphone that long after it starts,
        // as an unplugged one does (`AUDCLNT_E_DEVICE_INVALIDATED`).
        let fail_at = std::env::var("KEENSHOT_DEV_MIC_STOP")
            .ok()
            .and_then(|seconds| seconds.parse().ok())
            .filter(|_| cfg!(debug_assertions) && matches!(input, Input::Mic(_)))
            .map(|seconds| Instant::now() + Duration::from_secs(seconds));
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(10));
            if fail_at.is_some_and(|at| Instant::now() >= at) {
                return Err("stopped (KEENSHOT_DEV_MIC_STOP)".into());
            }
            while reader.GetNextPacketSize().map_err(text)? > 0 {
                let (mut data, mut frames, mut state) = (std::ptr::null_mut(), 0, 0);
                reader
                    .GetBuffer(&mut data, &mut frames, &mut state, None, None)
                    .map_err(text)?;
                let count = frames as usize * CHANNELS;
                let mut samples = into.lock().unwrap();
                if state & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    let length = samples.len() + count;
                    samples.resize(length, 0);
                } else {
                    let read = std::slice::from_raw_parts(data as *const i16, count);
                    let loudest = read
                        .iter()
                        .map(|sample| sample.unsigned_abs())
                        .max()
                        .unwrap_or(0);
                    peak.fetch_max(loudest.min(i16::MAX as u16), Ordering::SeqCst);
                    samples.extend_from_slice(read);
                }
                drop(samples);
                reader.ReleaseBuffer(frames).map_err(text)?;
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Feed the same queues and one-shot device loss flag as the WASAPI thread.
    #[derive(Default)]
    pub(crate) struct Feed {
        samples: Arc<Mutex<Vec<i16>>>,
        lost: Arc<AtomicBool>,
    }

    impl Feed {
        pub fn source(&self) -> Source {
            Source {
                samples: self.samples.clone(),
                lost: self.lost.clone(),
                peak: Default::default(),
                stop: Default::default(),
                thread: None,
            }
        }

        pub fn push(&self, stereo: &[i16]) {
            self.samples.lock().unwrap().extend_from_slice(stereo);
        }

        pub fn unplug(&self) {
            self.lost.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn unplug_is_reported_once_and_preserves_queued_samples() {
        let feed = Feed::default();
        let source = feed.source();
        feed.push(&[20, 30]);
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
