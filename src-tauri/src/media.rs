//! Video through Media Foundation, built into Windows: nothing to install. An H.264 and AAC writer whose
//! file stays readable when KeenShot stops in the middle (fragmented MP4, which players, File Explorer and the
//! web read as any MP4), a reader of decoded frames, and the GIF made from those frames.

use std::collections::VecDeque;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Once;

use crate::shell::Apartment;
use image::RgbaImage;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToUInt64, PROPVARIANT};
use windows::Win32::System::Com::COINIT_MULTITHREADED;

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
use crate::clean::{Clean, Meter, Reducer, MARGIN};
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
use crate::stretch::Stretch;
use crate::text;
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
use crate::video_project::{
    backdrop::Scene,
    effects::{Effect, Kind},
    follow::Camera,
};

/// Audio samples per second, of every track.
pub const RATE: u32 = 48_000;
/// Media Foundation counts time in 100 ns units.
pub const SECOND: i64 = 10_000_000;
/// Bits per pixel and frame of a screen recording.
pub const SCREEN_BPP: f64 = 0.12;

const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL_STREAMS: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;

// Short studio portions share the CPU with the encoder and the display.
// Bound decoder parallelism before the first sample, without reordering
// timestamps through the low-latency mode.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn preview_workers(reader: &IMFSourceReader) -> windows::core::Result<()> {
    let reader: IMFSourceReaderEx = reader.cast()?;
    let mut decoder = None;
    // SAFETY: Video was selected and negotiated. The first transform is
    // the decoder. Both the output and the LONG value live across the call.
    unsafe {
        reader.GetTransformForStream(VIDEO_STREAM, 0, None, &mut decoder)?;
        let api: ICodecAPI = decoder.ok_or_else(windows::core::Error::empty)?.cast()?;
        api.SetValue(&CODECAPI_AVDecNumWorkerThreads, &2_i32.into())
    }
}

/// The H.264 bit rate of a video of `size` at `fps`: `bpp` bits per pixel and frame, and never under the
/// share of 2 Mbit/s that `bpp` is of a screen recording's.
pub fn bitrate((width, height): (u32, u32), fps: u32, bpp: f64) -> u32 {
    (width as f64 * height as f64 * fps as f64 * bpp).max(2_000_000.0 * bpp / SCREEN_BPP) as u32
}

/// Bytes per second of an AAC track of `channels`.
pub fn aac_bytes(channels: u32) -> u32 {
    if channels == 1 {
        16_000
    } else {
        24_000
    }
}

/// Joins the calling thread to COM and starts Media Foundation, once for the process.
pub fn init_thread() -> Result<Option<Apartment>, String> {
    let com = Apartment::join(COINIT_MULTITHREADED)?;
    static STARTED: Once = Once::new();
    // SAFETY: COM and Media Foundation startup take no pointer; `Once` runs MFStartup a single time for the process.
    unsafe {
        STARTED.call_once(|| {
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                eprintln!("Media Foundation: {error}");
            }
        });
    }
    Ok(com)
}

pub(crate) fn pack(high: u32, low: u32) -> u64 {
    (high as u64) << 32 | low as u64
}

fn unpack(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

/// # Safety
/// Media Foundation is started on the calling thread (`init_thread`).
unsafe fn video_type(
    subtype: &GUID,
    (width, height): (u32, u32),
    fps: u32,
) -> windows::core::Result<IMFMediaType> {
    // SAFETY: Media Foundation is started on this thread (caller); no pointer is passed.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        kind.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
        kind.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
        kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        Ok(kind)
    }
}

/// # Safety
/// Media Foundation is started on the calling thread (`init_thread`).
unsafe fn audio_type(
    subtype: &GUID,
    channels: u32,
    bytes_per_second: u32,
) -> windows::core::Result<IMFMediaType> {
    // SAFETY: Media Foundation is started on this thread (caller); no pointer is passed.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
        kind.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_second)?;
        if *subtype == MFAudioFormat_PCM {
            kind.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 2)?;
        }
        Ok(kind)
    }
}

/// # Safety
/// Media Foundation is started on the calling thread (`init_thread`).
unsafe fn sample(bytes: &[u8], time: i64, duration: i64) -> windows::core::Result<IMFSample> {
    // SAFETY: Media Foundation is started on this thread (caller). The buffer is made `bytes.len()` long,
    // so the copy into its locked memory stays in bounds, and it is unlocked before use.
    unsafe {
        let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
        let mut data = std::ptr::null_mut();
        buffer.Lock(&mut data, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(duration)?;
        Ok(sample)
    }
}

/// Writes an MP4 as it is recorded: BGRA frames of `source` pixels, encoded to H.264 at `size`, and 16-bit
/// PCM tracks encoded to AAC. Fragmented, the file holds everything written so far even if `finish` never runs.
pub struct Writer {
    sink: IMFSinkWriter,
    video: u32,
    audio: Vec<(u32, u32)>,
    fps: u32,
    // Last so the sink is released while COM is still active.
    _com: Option<Apartment>,
}

struct Encoding {
    /// Bits per second of the picture.
    rate: u32,
    /// Keeps every picture this close to its original, from 1 to 100, whatever it takes. An encoder that can't
    /// follows the rate.
    steady: Option<u32>,
    preserve_timing: bool,
    hardware: bool,
    low_latency: bool,
}

/// Who compresses the picture, when Windows tells.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
#[derive(serde::Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Encoder {
    Card,
    Processor,
}

/// Opens with the graphics card allowed, then with the processor alone when that fails.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn card_or_processor<T>(mut open: impl FnMut(bool) -> Result<T, String>) -> Result<T, String> {
    open(true).or_else(|card| {
        eprintln!("graphics card encoder: {card}");
        open(false)
    })
}

/// Debug builds only: `KEENSHOT_DEV_ENCODER=1920x1080@30` refuses a movie of more pixels or pictures per second, as the
/// encoder of another PC does.
#[cfg(debug_assertions)]
fn beyond_trial((width, height): (u32, u32), fps: u32) -> bool {
    let Ok(most) = std::env::var("KEENSHOT_DEV_ENCODER") else {
        return false;
    };
    let most: Vec<u32> = most
        .split(['x', '@'])
        .filter_map(|n| n.parse().ok())
        .collect();
    matches!(most[..], [w, h, rate] if width * height > w * h || fps > rate)
}

enum Destination<'a> {
    File(&'a Path),
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    Memory(&'a IMFByteStream),
}

impl Writer {
    /// `tracks` gives the channels (1 or 2) of each audio track; `bpp` the video's bits per pixel and frame.
    pub fn create(
        path: &Path,
        source: (u32, u32),
        size: (u32, u32),
        fps: u32,
        tracks: &[u32],
        bpp: f64,
    ) -> Result<Writer, String> {
        Self::open(path, source, size, fps, tracks, bpp, false)
    }

    /// As `create`, on the processor when the graphics card cannot open its encoder.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub fn recording(
        path: &Path,
        source: (u32, u32),
        size: (u32, u32),
        fps: u32,
        tracks: &[u32],
    ) -> Result<Writer, String> {
        card_or_processor(|hardware| {
            Self::encode(
                Destination::File(path),
                source,
                size,
                fps,
                tracks,
                Encoding {
                    rate: bitrate(size, fps, SCREEN_BPP),
                    steady: None,
                    preserve_timing: false,
                    hardware,
                    low_latency: false,
                },
            )
        })
    }

    /// `None` when Windows does not say which one it chose.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub fn encoder(&self) -> Option<Encoder> {
        let sink: IMFSinkWriterEx = self.sink.cast().ok()?;
        // SAFETY: the live sink owns its transforms; both outputs live across each call, and the string
        // length is only read.
        unsafe {
            for index in 0.. {
                let (mut category, mut transform) = (GUID::zeroed(), None);
                sink.GetTransformForStream(self.video, index, Some(&mut category), &mut transform)
                    .ok()?;
                if category != MFT_CATEGORY_VIDEO_ENCODER {
                    continue;
                }
                let told = transform?.GetAttributes().ok()?;
                // Only a hardware transform carries the link of its driver. An asynchronous one
                // without it stays unknown.
                return if told
                    .GetStringLength(&MFT_ENUM_HARDWARE_URL_Attribute)
                    .is_ok()
                {
                    Some(Encoder::Card)
                } else if told.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) == 0 {
                    Some(Encoder::Processor)
                } else {
                    None
                };
            }
        }
        None
    }

    pub(crate) fn open(
        path: &Path,
        source: (u32, u32),
        size: (u32, u32),
        fps: u32,
        tracks: &[u32],
        bpp: f64,
        preserve_timing: bool,
    ) -> Result<Writer, String> {
        Self::encode(
            Destination::File(path),
            source,
            size,
            fps,
            tracks,
            Encoding {
                rate: bitrate(size, fps, bpp),
                steady: None,
                preserve_timing,
                hardware: !preserve_timing || source == size,
                low_latency: false,
            },
        )
    }

    fn encode(
        destination: Destination<'_>,
        source: (u32, u32),
        size: (u32, u32),
        fps: u32,
        tracks: &[u32],
        Encoding {
            rate,
            steady,
            preserve_timing,
            hardware,
            low_latency,
        }: Encoding,
    ) -> Result<Writer, String> {
        #[cfg(debug_assertions)]
        if beyond_trial(size, fps) {
            return Err("beyond KEENSHOT_DEV_ENCODER".into());
        }
        let com = init_thread()?;
        // SAFETY: `init_thread` started COM and Media Foundation on this thread; `attributes` is written by MFCreateAttributes before use.
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 2).map_err(text)?;
            let attributes = attributes.ok_or("no attributes")?;
            // On our two-track clips the Windows reader advances video by
            // one track tick across MP4 fragments, losing the join frame.
            // Finalize project films with a single sample table: a player also
            // knows from the start how long one lasts, with a sound or not.
            attributes
                .SetGUID(
                    &MF_TRANSCODE_CONTAINERTYPE,
                    if preserve_timing {
                        &MFTranscodeContainerType_MPEG4
                    } else {
                        &MFTranscodeContainerType_FMPEG4
                    },
                )
                .map_err(text)?;
            // Opening a hardware encoder per reduced project portion costs
            // more than encoding the short preview in software.
            if hardware {
                attributes
                    .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                    .map_err(text)?;
            }
            if low_latency {
                attributes.SetUINT32(&MF_LOW_LATENCY, 1).map_err(text)?;
            }
            // Converting to the nominal frame rate can move an excluded
            // frame across a cut. Preserve timestamps on both paths.
            if preserve_timing {
                attributes.SetUINT32(&MF_XVP_DISABLE_FRC, 1).map_err(text)?;
            }
            let sink = match destination {
                Destination::File(path) => {
                    MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attributes)
                }
                #[cfg(any(test, all(debug_assertions, feature = "studio")))]
                Destination::Memory(stream) => {
                    MFCreateSinkWriterFromURL(windows::core::PCWSTR::null(), stream, &attributes)
                }
            }
            .map_err(text)?;

            let output = video_type(&MFVideoFormat_H264, size, fps).map_err(text)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, rate).map_err(text)?;
            let video = sink.AddStream(&output).map_err(text)?;
            let input = video_type(&MFVideoFormat_RGB32, source, fps).map_err(text)?;
            // Positive: the rows run top-down, as the screen gives them.
            input
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, source.0 * 4)
                .map_err(text)?;
            let mut set = Err(windows::core::Error::empty());
            if let Some(care) = steady {
                let mut asked = None;
                MFCreateAttributes(&mut asked, 3).map_err(text)?;
                let asked = asked.ok_or("no attributes")?;
                let mode = eAVEncCommonRateControlMode_Quality.0 as u32;
                asked
                    .SetUINT32(&CODECAPI_AVEncCommonRateControlMode, mode)
                    .and_then(|()| asked.SetUINT32(&CODECAPI_AVEncCommonQuality, care))
                    // A whole picture every second. Left alone, a card waits up to three, depending on the size, and
                    // the weight of `spent` is wrong.
                    .and_then(|()| asked.SetUINT32(&CODECAPI_AVEncMPVGOPSize, fps))
                    .map_err(text)?;
                set = sink.SetInputMediaType(video, &input, &asked);
            }
            set.or_else(|_| sink.SetInputMediaType(video, &input, None))
                .map_err(text)?;

            let mut audio = Vec::new();
            for &channels in tracks {
                let output =
                    audio_type(&MFAudioFormat_AAC, channels, aac_bytes(channels)).map_err(text)?;
                let stream = sink.AddStream(&output).map_err(text)?;
                let input =
                    audio_type(&MFAudioFormat_PCM, channels, RATE * channels * 2).map_err(text)?;
                sink.SetInputMediaType(stream, &input, None).map_err(text)?;
                audio.push((stream, channels));
            }
            sink.BeginWriting().map_err(text)?;
            Ok(Writer {
                _com: com,
                sink,
                video,
                audio,
                fps,
            })
        }
    }

    /// A frame shown from `time` (100 ns units since the start) for one frame's duration.
    pub fn video(&mut self, bgra: &[u8], time: i64) -> Result<(), String> {
        self.video_for(bgra, time, SECOND / self.fps as i64)
    }

    pub(crate) fn video_for(
        &mut self,
        bgra: &[u8],
        time: i64,
        duration: i64,
    ) -> Result<(), String> {
        #[cfg(test)]
        crate::video_project::recovery::check_write()?;
        // SAFETY: Media Foundation was started on the thread that created this writer, and the sink writer is free-threaded.
        unsafe {
            let sample = sample(bgra, time, duration).map_err(text)?;
            self.sink.WriteSample(self.video, &sample).map_err(text)
        }
    }

    /// Interleaved samples of audio track `track`, starting at `time`.
    pub fn audio(&mut self, track: usize, pcm: &[i16], time: i64) -> Result<(), String> {
        let (_, channels) = self.audio[track];
        let frames = pcm.len() as i64 / channels as i64;
        if frames == 0 {
            return Ok(());
        }
        self.audio_for(track, pcm, time, frames * SECOND / RATE as i64)
    }

    pub(crate) fn audio_for(
        &mut self,
        track: usize,
        pcm: &[i16],
        time: i64,
        duration: i64,
    ) -> Result<(), String> {
        let (stream, _) = self.audio[track];
        // SAFETY: an i16 slice is `pcm.len() * 2` initialized bytes, with no stricter alignment for u8.
        let bytes = unsafe { std::slice::from_raw_parts(pcm.as_ptr() as *const u8, pcm.len() * 2) };
        // SAFETY: Media Foundation was started on the thread that created this writer, and the sink writer is free-threaded.
        unsafe {
            let sample = sample(bytes, time, duration).map_err(text)?;
            self.sink.WriteSample(stream, &sample).map_err(text)
        }
    }

    // The MP4 sink's track ids, in the order used by Writer::audio.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub fn audio_ids(&self) -> Result<Vec<u32>, String> {
        self.audio
            .iter()
            .map(|&(index, _)| {
                let mut raw = std::ptr::null_mut();
                // SAFETY: the live sink owns this stream and returns an owned
                // reference for exactly the requested interface on success.
                unsafe {
                    self.sink
                        .GetServiceForStream(index, &GUID::zeroed(), &IMFStreamSink::IID, &mut raw)
                        .map_err(text)?;
                    IMFStreamSink::from_raw(raw).GetIdentifier().map_err(text)
                }
            })
            .collect()
    }

    pub fn finish(self) -> Result<(), String> {
        // SAFETY: Media Foundation was started on the thread that created this writer.
        unsafe { self.sink.Finalize().map_err(text) }
    }
}

/// # Safety
/// Media Foundation is started on the calling thread (`init_thread`).
unsafe fn reader(path: &Path, preserve_timing: bool) -> windows::core::Result<IMFSourceReader> {
    // SAFETY: Media Foundation is started on this thread (caller); `attributes` is written before use.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or_else(windows::core::Error::empty)?;
        // Color conversion and resizing by Windows, on the graphics card when it can.
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        // Even a full-size RGB conversion may otherwise repeat a private
        // image with a new presentation time inside a kept interval.
        if preserve_timing {
            attributes.SetUINT32(&MF_XVP_DISABLE_FRC, 1)?;
        }
        MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attributes)
    }
}

/// The decoded frames of a video, in order.
pub struct Frames {
    reader: IMFSourceReader,
    pub width: u32,
    pub height: u32,
    /// Frames per second the file announces, 30 when it does not.
    pub fps: f64,
    /// Bytes from one row to the next, negative when they run bottom-up.
    stride: i32,
    /// What `decode` was given, to open it again.
    source: (PathBuf, Option<u32>, bool),
    /// Something was read since it was opened.
    used: bool,
    _com: Option<Apartment>,
}

impl Frames {
    /// The frames at the video's size, or `width` pixels wide (never wider than the video), the height following,
    /// made even as H.264 needs.
    pub fn open(path: &Path, width: Option<u32>) -> Result<Frames, String> {
        Self::decode(path, width, false)
    }

    pub(crate) fn decode(
        path: &Path,
        width: Option<u32>,
        preserve_timing: bool,
    ) -> Result<Frames, String> {
        let source = (path.to_owned(), width, preserve_timing);
        let com = init_thread()?;
        // SAFETY: `init_thread` started COM and Media Foundation on this thread.
        unsafe {
            let reader = reader(path, preserve_timing).map_err(text)?;
            reader
                .SetStreamSelection(ALL_STREAMS, false)
                .map_err(text)?;
            reader
                .SetStreamSelection(VIDEO_STREAM, true)
                .map_err(text)?;
            let native = reader.GetNativeMediaType(VIDEO_STREAM, 0).map_err(text)?;
            let (full_width, full_height) =
                unpack(native.GetUINT64(&MF_MT_FRAME_SIZE).map_err(text)?);
            let kind = MFCreateMediaType().map_err(text)?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(text)?;
            kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(text)?;
            if let Some(width) = width.filter(|&width| width > 0 && width < full_width) {
                let height =
                    ((full_height as u64 * width as u64 / full_width as u64) as u32 & !1).max(2);
                kind.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))
                    .map_err(text)?;
            }
            reader
                .SetCurrentMediaType(VIDEO_STREAM, None, &kind)
                .map_err(text)?;
            let current = reader.GetCurrentMediaType(VIDEO_STREAM).map_err(text)?;
            let (width, height) = unpack(current.GetUINT64(&MF_MT_FRAME_SIZE).map_err(text)?);
            // Without the attribute, RGB runs bottom-up.
            let stride = current
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map_or(-(width as i32) * 4, |stride| stride as i32);
            let fps = match native.GetUINT64(&MF_MT_FRAME_RATE).map(unpack) {
                Ok((count, per)) if count > 0 && per > 0 => count as f64 / per as f64,
                _ => 30.0,
            };
            Ok(Frames {
                _com: com,
                reader,
                width,
                height,
                fps,
                stride,
                source,
                used: false,
            })
        }
    }

    /// Length of the video in 100 ns units: what the file tells, or when its last frame shows.
    pub fn length(&self, path: &Path) -> Result<i64, String> {
        // SAFETY: Media Foundation was started on the thread that opened this reader.
        let told = unsafe {
            self.reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
        };
        let told = told
            .ok()
            // SAFETY: `value` is a PROPVARIANT the reader returned, read and dropped here.
            .and_then(|value| unsafe { PropVariantToUInt64(&value) }.ok())
            .map(|value| value as i64)
            .filter(|&value| value > 0);
        told.map_or_else(|| last_frame(path), Ok)
    }

    // Clip AAC padding beyond the final picture. Existing descriptors may
    // still use the container duration. Keep the two clocks distinct.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub fn project_length(&self, path: &Path) -> Result<i64, String> {
        let duration = self.length(path)?;
        let end = video_tail(path, Some(duration))?;
        if end <= 0 {
            return Ok(duration);
        }
        // PTS and duration are converted separately from track units.
        Ok(match end % SECOND {
            1 => end - 1,
            n if n == SECOND - 1 => end.saturating_add(1),
            _ => end,
        })
    }

    /// The next frame and when it shows, `None` at the end.
    pub fn next(&mut self) -> Result<Option<(i64, RgbaImage)>, String> {
        self.next_from(i64::MIN)
    }

    /// Moves the reading to a key frame at or before `time`, where Media Foundation typically lands, so that
    /// `next_from(time)` decodes from there instead of from the start.
    pub fn seek(&mut self, time: i64) -> Result<(), String> {
        // Moved after a read, the H.264 decoder of Windows can wait for ever, or lose pictures, on a loaded processor.
        // One that has just been opened never did.
        if self.used {
            let (path, width, preserve_timing) = &self.source;
            *self = Self::decode(path, *width, *preserve_timing)?;
        }
        // The first picture after a move can come with a date well before its own: never land on one due after `time`.
        let time = if self.source.2 {
            (time - EARLY).max(0)
        } else {
            time
        };
        // SAFETY: Media Foundation was started on the thread that opened this reader; GUID_NULL with a VT_I8
        // position is the format every source takes.
        unsafe {
            self.reader
                .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(time))
        }
        .map_err(text)
    }

    /// The next frame that shows at `from` or later. Earlier ones are still decoded and converted by Media
    /// Foundation, only not copied out.
    pub fn next_from(&mut self, from: i64) -> Result<Option<(i64, RgbaImage)>, String> {
        let Some((time, mut pixels)) = self.next_bgra(from)? else {
            return Ok(None);
        };
        crate::capture::opaque_rgba(&mut pixels);
        let image =
            RgbaImage::from_raw(self.width, self.height, pixels).ok_or("the frame is truncated")?;
        Ok(Some((time, image)))
    }

    fn next_sample(&mut self, from: i64) -> Result<Option<(i64, IMFSample)>, String> {
        self.used = true;
        // SAFETY: Media Foundation was started on the thread that opened this reader.
        unsafe {
            loop {
                let (mut flags, mut time, mut read) = (0, 0, None);
                self.reader
                    .ReadSample(
                        VIDEO_STREAM,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut time),
                        Some(&mut read),
                    )
                    .map_err(text)?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
                // The rows below are copied at the size `open` read: a video whose frames change size midway
                // would have them read past its buffers.
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    let current = self
                        .reader
                        .GetCurrentMediaType(VIDEO_STREAM)
                        .map_err(text)?;
                    if unpack(current.GetUINT64(&MF_MT_FRAME_SIZE).map_err(text)?)
                        != (self.width, self.height)
                    {
                        return Err("the video changes size midway".into());
                    }
                }
                #[cfg(any(test, all(debug_assertions, feature = "studio")))]
                let time = if self.source.2 { on_slot(time) } else { time };
                if let Some(read) = read.filter(|_| time >= from) {
                    return Ok(Some((time, read)));
                }
            }
        }
    }

    /// Like `next_from`, the frame left as top-down BGRA rows, which the writer takes.
    pub fn next_bgra(&mut self, from: i64) -> Result<Option<(i64, Vec<u8>)>, String> {
        let Some((time, read)) = self.next_sample(from)? else {
            return Ok(None);
        };
        Ok(Some((time, self.bgra(&read)?)))
    }

    fn bgra(&self, read: &IMFSample) -> Result<Vec<u8>, String> {
        // SAFETY: Each buffer stays locked while reading. Its length is checked against
        // `height` rows of `width` * 4 bytes at the pitch used, and next_sample checks the size.
        unsafe {
            let line = self.width as usize * 4;
            let short = || "the frame is truncated".to_string();
            // A 2D buffer tells where its first row is and the step to the next, negative when they
            // run bottom-up; a plain one follows the stride of the media type.
            let buffer = read.GetBufferByIndex(0).map_err(text)?;
            let flat = buffer.cast::<IMF2DBuffer>().ok();
            let (first, pitch, plain) = match &flat {
                Some(flat) => {
                    if (flat.GetContiguousLength().map_err(text)? as usize)
                        < line * self.height as usize
                    {
                        return Err(short());
                    }
                    let (mut first, mut pitch) = (std::ptr::null_mut(), 0);
                    flat.Lock2D(&mut first, &mut pitch).map_err(text)?;
                    // Rows closer than a line overlap: the frame would be read wrong, the plain branch refuses it too.
                    if (pitch.unsigned_abs() as usize) < line {
                        let _ = flat.Unlock2D();
                        return Err(short());
                    }
                    (first, pitch as isize, None)
                }
                None => {
                    let buffer = read.ConvertToContiguousBuffer().map_err(text)?;
                    let (mut data, mut length) = (std::ptr::null_mut(), 0);
                    buffer
                        .Lock(&mut data, None, Some(&mut length))
                        .map_err(text)?;
                    let needed = self.stride.unsigned_abs() as usize
                        * (self.height as usize).saturating_sub(1)
                        + line;
                    if (length as usize) < needed || (self.stride.unsigned_abs() as usize) < line {
                        let _ = buffer.Unlock();
                        return Err(short());
                    }
                    let first = if self.stride < 0 {
                        data.offset(-(self.stride as isize) * (self.height as isize - 1))
                    } else {
                        data
                    };
                    (first, self.stride as isize, Some(buffer))
                }
            };
            let mut bgra = Vec::with_capacity((self.width * self.height * 4) as usize);
            for row in 0..self.height as isize {
                bgra.extend_from_slice(std::slice::from_raw_parts(
                    first.offset(row * pitch),
                    self.width as usize * 4,
                ));
            }
            match (flat, plain) {
                (Some(flat), _) => flat.Unlock2D().map_err(text)?,
                (_, Some(plain)) => plain.Unlock().map_err(text)?,
                _ => {}
            }
            Ok(bgra)
        }
    }
}

/// The first frame of a video, and its length in milliseconds (read to the end when the file does not tell it).
pub fn probe(path: &Path) -> Result<(RgbaImage, u64), String> {
    let mut frames = Frames::open(path, None)?;
    let duration = frames.length(path)?;
    let (_, first) = frames.next()?.ok_or("the video has no frame")?;
    Ok((first, (duration / 10_000) as u64))
}

/// When the last frame shows, read without decoding: a file cut short by a crash does not tell its length.
pub fn last_frame(path: &Path) -> Result<i64, String> {
    video_tail(path, None)
}

fn video_tail(path: &Path, duration: Option<i64>) -> Result<i64, String> {
    // SAFETY: Media Foundation is started on this thread by the `Frames::open` or `probe` that calls this.
    unsafe {
        let reader =
            MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).map_err(text)?;
        reader
            .SetStreamSelection(ALL_STREAMS, false)
            .map_err(text)?;
        reader
            .SetStreamSelection(VIDEO_STREAM, true)
            .map_err(text)?;
        if let Some(duration) = duration.filter(|&d| d > SECOND) {
            reader
                .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(duration - SECOND))
                .map_err(text)?;
        }
        let mut last = 0;
        loop {
            let (mut flags, mut time, mut read) = (0, 0, None);
            reader
                .ReadSample(
                    VIDEO_STREAM,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut read),
                )
                .map_err(text)?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(last);
            }
            if let Some(sample) = read {
                if duration.is_some() {
                    if let Ok(span) = sample.GetSampleDuration() {
                        last = last.max(time.checked_add(span).ok_or("invalid video duration")?);
                    }
                } else {
                    last = time;
                }
            }
        }
    }
}

/// The audio streams of a reader, by the reader's numbering, which is not the file's track order.
/// # Safety
/// Media Foundation is started on the calling thread (`init_thread`).
unsafe fn audio_streams(reader: &IMFSourceReader, project: bool) -> Result<Vec<u32>, String> {
    let mut streams = Vec::new();
    // SAFETY: Media Foundation is started on this thread (caller); no pointer is passed.
    unsafe {
        for index in 0.. {
            let kind = match reader.GetNativeMediaType(index, 0) {
                Ok(kind) => kind,
                Err(error) if !project || error.code() == MF_E_INVALIDSTREAMNUMBER => break,
                Err(error) => return Err(text(error)),
            };
            if project && index >= 64 {
                return Err("too many streams for a project".into());
            }
            match kind.GetGUID(&MF_MT_MAJOR_TYPE) {
                Ok(major) if major == MFMediaType_Audio => streams.push(index),
                Err(error) if project => return Err(text(error)),
                _ => {}
            }
        }
    }
    Ok(streams)
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn project_streams(path: &Path) -> Result<Vec<u32>, String> {
    let _com = init_thread()?;
    // SAFETY: COM and Media Foundation were started above for this reader's lifetime.
    unsafe {
        let reader =
            MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).map_err(text)?;
        audio_streams(&reader, true)
    }
}

// The reader's stream indices can be in reverse order. Match by ES_ID
// from the sample description of the prototype's own AAC writer.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn recorded_streams(path: &Path) -> Result<Vec<(u32, u32)>, String> {
    let _com = init_thread()?;
    // SAFETY: COM is initialized and GetBlob has a fixed-size output
    // buffer. Only read the descriptor after checking its full length.
    unsafe {
        let reader =
            MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).map_err(text)?;
        let mut streams = Vec::new();
        for index in audio_streams(&reader, true)? {
            let kind = reader.GetNativeMediaType(index, 0).map_err(text)?;
            let mut desc = [0; 100];
            let mut size = 0;
            kind.GetBlob(&MF_MT_MPEG4_SAMPLE_DESCRIPTION, &mut desc, Some(&mut size))
                .map_err(text)?;
            if size != 100 || &desc[56..60] != b"esds" || desc[64] != 3 {
                return Err("unsupported recorded audio description".into());
            }
            let id = u32::from(u16::from_be_bytes([desc[69], desc[70]]));
            if id == 0 || streams.iter().any(|&(_, other)| id == other) {
                return Err("missing or duplicate recorded audio id".into());
            }
            streams.push((index, id));
        }
        Ok(streams)
    }
}

/// The video at `path` has a sound track.
pub fn has_sound(path: &Path) -> bool {
    let Ok(_com) = init_thread() else {
        return false;
    };
    // SAFETY: `init_thread` started COM and Media Foundation on this thread.
    unsafe {
        MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)
            .is_ok_and(|reader| audio_streams(&reader, false).is_ok_and(|ids| !ids.is_empty()))
    }
}

/// These bytes start a file of sound that holds all it plays: a playlist under the name of one would have Windows open
/// what it points to.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn sound_file(head: &[u8]) -> bool {
    let whole = |at: usize, mark: &[u8]| head.get(at..).is_some_and(|rest| rest.starts_with(mark));
    whole(0, b"ID3")
        || whole(0, b"fLaC")
        || (whole(0, b"RIFF") && whole(8, b"WAVE"))
        || whole(4, b"ftyp")
        || matches!(head, [0xff, second, ..] if second & 0xe0 == 0xe0)
}

/// The first track of a file of sound, whole: interleaved stereo at `RATE`, whatever it was made in.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn whole_sound(path: &Path, longest: i64) -> Result<Vec<i16>, String> {
    use std::io::Read;
    let mut head = Vec::new();
    let file = File::open(path).map_err(text)?;
    file.take(12).read_to_end(&mut head).map_err(text)?;
    if !sound_file(&head) {
        return Err("unreadable sound".into());
    }
    let _com = init_thread()?;
    let most = 2 * sample_at(longest);
    let mut pcm = Vec::new();
    // SAFETY: COM and Media Foundation were started above for this reader's lifetime. Each buffer is read while locked,
    // as the `size / 2` samples of 16 bits asked for, and nothing between `Lock` and `Unlock` returns.
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)
            .map_err(|error| format!("unreadable sound: {error}"))?;
        let stream = *audio_streams(&reader, false)?.first().ok_or("no sound")?;
        reader
            .SetStreamSelection(ALL_STREAMS, false)
            .map_err(text)?;
        reader.SetStreamSelection(stream, true).map_err(text)?;
        // Windows adds what brings any rate and any number of channels to these.
        let kind = audio_type(&MFAudioFormat_PCM, 2, 4 * RATE).map_err(text)?;
        reader
            .SetCurrentMediaType(stream, None, &kind)
            .map_err(|error| format!("unreadable sound: {error}"))?;
        loop {
            let (mut flags, mut read) = (0, None);
            reader
                .ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut read))
                .map_err(|error| format!("unreadable sound: {error}"))?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("unreadable sound".into());
            }
            if let Some(read) = read {
                let buffer = read.ConvertToContiguousBuffer().map_err(text)?;
                let (mut data, mut size) = (std::ptr::null_mut(), 0);
                buffer
                    .Lock(&mut data, None, Some(&mut size))
                    .map_err(text)?;
                pcm.extend_from_slice(std::slice::from_raw_parts(
                    data as *const i16,
                    size as usize / 2,
                ));
                buffer.Unlock().map_err(text)?;
            }
            if pcm.len() > most {
                return Err("sound too long".into());
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
    }
    if pcm.len() < 2 {
        return Err("no sound".into());
    }
    Ok(pcm)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackLevel {
    pub stream: u32,
    pub percent: u16,
}

/// The sound of every audio track of a video from `start` to `end` (100 ns units), mixed into interleaved stereo
/// at `RATE`, silent where no track plays, handed out a part at a time (`take`): only what one track decoded ahead
/// of the others is held.
pub struct Mix {
    reader: IMFSourceReader,
    streams: Vec<u32>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    shifts: Vec<i64>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    shifted: Vec<Option<IMFSourceReader>>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    silence: Vec<std::ops::Range<i64>>,
    /// Rate, channels and project gain. Quick retouch keeps its global volume after mixing.
    formats: Vec<(u32, usize, Option<f64>)>,
    ended: Vec<bool>,
    /// Where each track's last packet ended, in samples of the cut.
    next: Vec<Option<f64>>,
    start: i64,
    end: i64,
    /// Samples (stereo frames) in the cut.
    length: usize,
    /// The samples given out so far.
    taken: usize,
    /// What is mixed from `taken` on, interleaved.
    mixed: VecDeque<f64>,
    _com: Option<Apartment>,
}

impl Mix {
    /// The sound of the video at `path` from `start` to `end`; `None` when the video has no sound.
    pub fn open(path: &Path, start: i64, end: i64) -> Result<Option<Self>, String> {
        Self::decode(path, start, end, None)
    }

    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub fn project(
        path: &Path,
        start: i64,
        end: i64,
        levels: &[TrackLevel],
    ) -> Result<Option<Self>, String> {
        Self::decode(path, start, end, Some(levels))
    }

    fn decode(
        path: &Path,
        start: i64,
        end: i64,
        levels: Option<&[TrackLevel]>,
    ) -> Result<Option<Self>, String> {
        let com = init_thread()?;
        // SAFETY: `init_thread` started COM and Media Foundation on this thread; the position is a VT_I8 PROPVARIANT
        // with GUID_NULL, the format every source takes.
        unsafe {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)
                .map_err(text)?;
            let streams = audio_streams(&reader, levels.is_some())?;
            if levels.is_some_and(|levels| levels.len() != streams.len()) {
                return Err("the audio tracks have changed".into());
            }
            if streams.is_empty() {
                return Ok(None);
            }
            reader
                .SetStreamSelection(ALL_STREAMS, false)
                .map_err(text)?;
            // 16-bit samples at the track's own rate and channels, read back from what the decoder gives.
            let mut formats = Vec::new();
            for &stream in &streams {
                let gain = if let Some(levels) = levels {
                    let level = levels
                        .iter()
                        .find(|level| level.stream == stream && level.percent <= 200)
                        .ok_or("missing or invalid track level")?;
                    Some(f64::from(level.percent) / 100.)
                } else {
                    None
                };
                reader.SetStreamSelection(stream, true).map_err(text)?;
                let kind = MFCreateMediaType().map_err(text)?;
                kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                    .map_err(text)?;
                kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
                    .map_err(text)?;
                kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                    .map_err(text)?;
                reader
                    .SetCurrentMediaType(stream, None, &kind)
                    .map_err(text)?;
                let current = reader.GetCurrentMediaType(stream).map_err(text)?;
                let rate = current
                    .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
                    .map_err(text)?
                    .max(1);
                let channels = current
                    .GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)
                    .map_err(text)?
                    .max(1) as usize;
                formats.push((rate, channels, gain));
            }
            // Straight to the cut rather than decoding all that comes before; a packet that starts before it is cut
            // where the cut starts. A source that cannot seek is read from its start.
            // Prime the project decoder before the join, including the packet
            // that straddles the boundary. The mixer discards the preroll.
            let seek = if levels.is_some() {
                start.saturating_sub(SECOND / 10)
            } else {
                start
            };
            if seek > 0 {
                if let Err(error) =
                    reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(seek))
                {
                    eprintln!("sound seek: {error}");
                }
            }
            let length = ((end - start).max(0) as i128 * RATE as i128 / SECOND as i128) as usize;
            Ok(Some(Mix {
                _com: com,
                reader,
                #[cfg(any(test, all(debug_assertions, feature = "studio")))]
                shifts: vec![0; streams.len()],
                #[cfg(any(test, all(debug_assertions, feature = "studio")))]
                shifted: vec![None; streams.len()],
                #[cfg(any(test, all(debug_assertions, feature = "studio")))]
                silence: Vec::new(),
                formats,
                ended: vec![false; streams.len()],
                next: vec![None; streams.len()],
                streams,
                start,
                end,
                length,
                taken: 0,
                mixed: VecDeque::new(),
            }))
        }
    }

    /// The samples from the last one given up to sample `until` of the cut (never past its end), interleaved stereo.
    pub fn take(&mut self, until: usize) -> Result<Vec<i16>, String> {
        let mixed = self.take_until(until, || false)?;
        // Rust's float-to-integer cast saturates once, after all contributions.
        Ok(mixed.iter().map(|value| value.round() as i16).collect())
    }

    fn take_until(
        &mut self,
        until: usize,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<f32>, String> {
        let until = until.min(self.length).max(self.taken);
        // Every track decoded up to `until`, or done.
        while let Some(pending) = (0..self.streams.len()).find(|&at| {
            !self.ended[at] && self.next[at].is_none_or(|next| next.ceil() < until as f64)
        }) {
            if cancelled() {
                return Err(SUPERSEDED.into());
            }
            self.read(pending)?;
        }
        let count = (until - self.taken) * 2;
        if self.mixed.len() < count {
            self.mixed.resize(count, 0.);
        }
        self.taken = until;
        Ok(self
            .mixed
            .drain(..count)
            .map(|value| value as f32)
            .collect())
    }

    /// Reads one packet of track `at` and mixes it in. Asking for that track leaves the finished ones alone:
    /// deselecting a track while Windows prepares another can shut the whole reader down.
    fn read(&mut self, at: usize) -> Result<(), String> {
        let (mut flags, mut time, mut read) = (0, 0, None);
        let reader = &self.reader;
        #[cfg(any(test, all(debug_assertions, feature = "studio")))]
        let reader = self.shifted[at].as_ref().unwrap_or(reader);
        // SAFETY: Media Foundation was started on the thread that opened this reader (`open`, and the reader is not
        // `Send`). The buffer is read while locked, as `size / 2` i16 samples (16-bit PCM, set in `open`; Media
        // Foundation buffers are aligned), and nothing between `Lock` and `Unlock` can return early.
        unsafe {
            reader
                .ReadSample(
                    self.streams[at],
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut read),
                )
                .map_err(text)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("the sound cannot be read".into());
            }
            #[cfg(any(test, all(debug_assertions, feature = "studio")))]
            let time = time.saturating_add(self.shifts[at]);
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || time >= self.end {
                self.ended[at] = true;
                return Ok(());
            }
            let Some(read) = read else { return Ok(()) };
            let buffer = read.ConvertToContiguousBuffer().map_err(text)?;
            let (mut data, mut size) = (std::ptr::null_mut(), 0);
            buffer
                .Lock(&mut data, None, Some(&mut size))
                .map_err(text)?;
            let pcm = std::slice::from_raw_parts(data as *const i16, size as usize / 2);
            self.add(at, time, pcm);
            buffer.Unlock().map_err(text)
        }
    }

    /// Mixes in a packet `pcm` of track `at` that starts at `time`.
    fn add(&mut self, at: usize, time: i64, pcm: &[i16]) {
        let (rate, channels, gain) = self.formats[at];
        let frames = pcm.len() / channels;
        if frames == 0 {
            return;
        }
        let step = RATE as f64 / rate as f64;
        let mut first =
            (i128::from(time) - i128::from(self.start)) as f64 * RATE as f64 / SECOND as f64;
        // The decoder's times drift by a sample or so: a packet starting within 1 ms of where the
        // track's last one ended follows it, or the sample at the seam would count twice or not at all.
        if let Some(expected) =
            self.next[at].filter(|expected| (first - expected).abs() < RATE as f64 / 1000.0)
        {
            first = expected;
        }
        self.next[at] = Some(first + frames as f64 * step);
        // What is before the cut, or already given out, is left.
        let begin = (first.ceil().max(0.0) as usize).max(self.taken);
        let stop = ((first + frames as f64 * step).ceil().max(0.0) as usize).min(self.length);
        if begin >= stop || gain == Some(0.) {
            return;
        }
        // A resampling tap outside a kept interval can expose audio from a
        // cut, even when the target sample itself is inside. Bound both
        // neighbours by the packet's actual presentation timestamp.
        let (lo, hi) = if gain.is_some() {
            let rate = i128::from(rate);
            let second = i128::from(SECOND);
            let offset = |tick: i64| (i128::from(tick) - i128::from(time)) * rate;
            let lo = (offset(self.start).max(0) + second - 1) / second;
            // A packet timestamp can be rounded down by less than one
            // tick after a seek. Keep only taps whose offset fits through
            // the last whole tick before the exclusive end.
            let hi = if time < self.end {
                offset(self.end - 1) / second + 1
            } else {
                0
            };
            (
                lo.min(frames as i128) as usize,
                hi.min(frames as i128) as usize,
            )
        } else {
            (0, frames)
        };
        if lo >= hi {
            return;
        }
        let held = (stop - self.taken) * 2;
        if self.mixed.len() < held {
            self.mixed.resize(held, 0.);
        }
        #[cfg(any(test, all(debug_assertions, feature = "studio")))]
        let mut spans = self.silence.as_slice();
        for target in begin..stop {
            let source = (target as f64 - first) / step;
            let (before, weight) = ((source as usize).clamp(lo, hi - 1), source.fract());
            let after = (source as usize + 1).clamp(lo, hi - 1);
            // Advance only to the first tap. The next interpolation can
            // still reuse it, including at a fractional protection edge.
            #[cfg(any(test, all(debug_assertions, feature = "studio")))]
            let muted = if spans.is_empty() {
                [false; 2]
            } else {
                let rate = i128::from(rate);
                let at =
                    |frame: usize| i128::from(time) * rate + frame as i128 * i128::from(SECOND);
                while spans
                    .first()
                    .is_some_and(|s| i128::from(s.end) * rate <= at(before))
                {
                    spans = &spans[1..];
                }
                [before, after].map(|frame| {
                    spans
                        .iter()
                        .take_while(|s| i128::from(s.start) * rate < at(frame) + i128::from(SECOND))
                        .any(|s| i128::from(s.end) * rate > at(frame))
                })
            };
            let channel = |frame: usize, side: usize| {
                #[cfg(any(test, all(debug_assertions, feature = "studio")))]
                if muted[usize::from(frame != before)] {
                    return 0.;
                }
                pcm[frame * channels + side.min(channels - 1)] as f64
            };
            for side in 0..2 {
                let left = channel(before, side);
                let value = left + (channel(after, side) - left) * weight;
                self.mixed[(target - self.taken) * 2 + side] += match gain {
                    Some(gain) => value * gain,
                    None => value.trunc(),
                };
            }
        }
    }
}

/// What the sound of a retouched video becomes.
#[derive(serde::Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    Keep,
    Mono,
    Off,
}

/// A part of a video written again: from `start` to `end` (100 ns units), `width` pixels wide (0 keeps the
/// video's, never wider), its picture at `bpp` bits per pixel and frame, its tracks mixed into one at `volume`.
pub struct Cut {
    pub start: i64,
    pub end: i64,
    pub width: u32,
    pub bpp: f64,
    pub sound: Sound,
    pub volume: f32,
}

/// Writes the part of the video at `from` that `cut` keeps, as an MP4 at `to`.
pub fn cut(from: &Path, to: &Path, cut: &Cut) -> Result<(), String> {
    let mut frames = Frames::open(from, Some(cut.width))?;
    if cut.start > 0 {
        frames.seek(cut.start)?;
    }
    let source = (frames.width, frames.height);
    let size = ((source.0 & !1).max(2), (source.1 & !1).max(2));
    let fps = (frames.fps.round() as u32).clamp(1, 120);
    let channels = if cut.sound == Sound::Mono { 1 } else { 2 };
    let mut mix = match cut.sound {
        Sound::Off => None,
        _ => Mix::open(from, cut.start, cut.end)?,
    };
    let tracks: &[u32] = if mix.is_some() { &[channels] } else { &[] };
    let mut writer = Writer::create(to, source, size, fps, tracks, cut.bpp)?;
    let (mut first, mut written) = (true, 0);
    // A frame due less than half a frame before the end belongs to what follows.
    let edge = cut.end - SECOND / fps as i64 / 2;
    while let Some((time, bgra)) = frames.next_bgra(cut.start)? {
        if time >= edge {
            break;
        }
        // The frame showing at the start opens the cut, even when it came a little before.
        let at = if first { 0 } else { time - cut.start };
        first = false;
        writer.video(&bgra, at)?;
        if let Some(mix) = &mut mix {
            written = feed(
                &mut writer,
                mix,
                (channels, cut.volume),
                written,
                at + SECOND / fps as i64,
            )?;
        }
    }
    if first {
        return Err("no frame between these two moments".into());
    }
    if let Some(mix) = &mut mix {
        feed(
            &mut writer,
            mix,
            (channels, cut.volume),
            written,
            cut.end - cut.start,
        )?;
    }
    writer.finish()
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn boundary(index: i64, rate: u32) -> i64 {
    (i128::from(index) * i128::from(SECOND) / i128::from(rate)) as i64
}

/// How much earlier than written, at most, Windows reads the pictures of a take once its sound splits it in fragments: one
/// unit of the track, 1/30000 s rounded up.
const EARLY: i64 = SECOND / 30_000 + 1;

/// The date a picture was written at: a take starts each one on a multiple of 1/60 s. Read early, a cut or a mask would
/// take the wrong one at its edges.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn on_slot(time: i64) -> i64 {
    let slot = boundary(time.saturating_mul(60).div_euclid(SECOND) + 1, 60);
    if slot - time <= EARLY {
        slot
    } else {
        time
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn sample_at(time: i64) -> usize {
    (i128::from(time) * i128::from(RATE) / i128::from(SECOND)) as usize
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
struct ProjectSound {
    origin: usize,
    lead: i64,
    written: usize,
    /// Where nothing that comes from the take is heard, ...
    muted: Vec<std::ops::Range<usize>>,
    /// ... and where nothing at all is, the added sounds included.
    silence: Vec<std::ops::Range<usize>>,
    added: Option<crate::video_project::sounds::Added>,
    /// The samples each click starts at, and what one sounds like.
    clicks: Vec<usize>,
    click: Vec<i16>,
    #[cfg(test)]
    trace: Option<BufWriter<File>>,
}

/// How long the sound of a click lasts.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
const CLICK: i64 = SECOND * 3 / 100;

/// A short dry tick: two tones that die out at once.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn click() -> Vec<i16> {
    let tone = |at: f64, hertz: f64| (at * hertz * std::f64::consts::TAU).sin();
    (0..sample_at(CLICK))
        .map(|n| {
            let at = n as f64 / f64::from(RATE);
            let body =
                tone(at, 1900.) * (-at / 0.004).exp() + tone(at, 4300.) * (-at / 0.0015).exp();
            (body * 7000.) as i16
        })
        .collect()
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
impl ProjectSound {
    fn new(offset: i64) -> Self {
        let origin = sample_at(offset);
        Self {
            origin,
            lead: 0,
            written: origin,
            muted: Vec::new(),
            silence: Vec::new(),
            added: None,
            clicks: Vec::new(),
            click: Vec::new(),
            #[cfg(test)]
            trace: None,
        }
    }

    fn stamp(&self, n: usize) -> i64 {
        boundary((n - self.origin) as i64, RATE)
    }

    fn feed(
        &mut self,
        writer: &mut Writer,
        mut voice: Option<&mut Voice>,
        until: i64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), String> {
        let target = sample_at(until);
        while self.written < target {
            let next = (self.written + RATE as usize / 10).min(target);
            let mut pcm = match &mut voice {
                Some(voice) => voice.take(next - self.written, cancelled)?,
                None => vec![0.; 2 * (next - self.written)],
            };
            let first = self
                .clicks
                .partition_point(|at| at + self.click.len() <= self.written);
            for at in self.clicks[first..].iter().take_while(|at| **at < next) {
                let skipped = self.written.saturating_sub(*at);
                let pairs = pcm.as_chunks_mut::<2>().0.iter_mut();
                let pairs = pairs.skip(at.saturating_sub(self.written));
                for (pair, value) in pairs.zip(&self.click[skipped..]) {
                    *pair = pair.map(|sample| sample + f32::from(*value));
                }
            }
            let quiet = |spans: &[std::ops::Range<usize>], pcm: &mut [f32]| {
                let first = spans.partition_point(|s| s.end <= self.written);
                for span in spans[first..].iter().take_while(|s| s.start < next) {
                    let a = span.start.clamp(self.written, next);
                    let b = span.end.clamp(self.written, next);
                    pcm[2 * (a - self.written)..2 * (b - self.written)].fill(0.);
                }
            };
            quiet(&self.muted, &mut pcm);
            if let Some(added) = &self.added {
                added.mix(self.written, &mut pcm)?;
                quiet(&self.silence, &mut pcm);
            }
            // The only place where the film is limited, once all is in it.
            let pcm: Vec<_> = pcm.iter().map(|sample| sample.round() as i16).collect();
            #[cfg(test)]
            if let Some(trace) = &mut self.trace {
                use std::io::Write;
                for sample in &pcm {
                    trace.write_all(&sample.to_le_bytes()).map_err(text)?;
                }
            }
            let time = self.stamp(self.written);
            writer.audio_for(0, &pcm, time + self.lead, self.stamp(next) - time)?;
            self.written = next;
        }
        Ok(())
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
#[derive(Default)]
pub(crate) struct ProjectTrial {
    // All protection times use the original, uncut source clock.
    pub masks: Vec<(std::ops::Range<i64>, [f64; 4])>,
    pub silence: Vec<std::ops::Range<i64>>,
    // Stream id and signed milliseconds, applied before cuts.
    pub shifts: Vec<(u32, i32)>,
    /// The voices made cleaner: they need more than their own samples, but never past a cut or in a silence.
    pub cleans: Vec<(u32, Clean)>,
    // Source crop and output dimensions.
    #[cfg(test)]
    pub zoom: Option<([u32; 4], (u32, u32))>,
    pub zooms: Vec<crate::timeline::Zoom>,
    pub drawings: Vec<crate::video_project::drawings::Drawing>,
    // Over the sound of the take, where the source has them.
    pub sounds: Vec<crate::video_project::sounds::Clip>,
    pub dips: Vec<crate::video_project::sounds::Dip>,
    // Over all the above. The zooms stay inside.
    pub reframe: crate::video_project::reframe::Reframe,
    // Around it.
    pub backdrop: Option<crate::video_project::backdrop::Backdrop>,
    // Only for a movie that is exported: the size and the rate it is written at.
    pub movie: crate::video_project::delivery::Movie,
    // The care given to its pictures, in place of its rate.
    pub steady: Option<u32>,
    // The pointer to draw again, and the size of the film its journal counts in.
    pub pointer: Option<(crate::video_project::pointer::Pointer, (u32, u32))>,
    // Ticks of the edited film already composed, for the caller's display.
    pub progress: std::sync::atomic::AtomicI64,
    #[cfg(test)]
    pub trace: Option<std::path::PathBuf>,
    // Clip on the edited clock, independently of the source file's origin.
    pub portion: Option<std::ops::Range<i64>>,
    pub preview: bool,
    pub preview_width: Option<u32>,
    pub prime_audio: bool,
}

/// Half of a picture's size, with the even sides H.264 needs.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn halved((w, h): (u32, u32)) -> (u32, u32) {
    (((w / 2) & !1).max(2), ((h / 2) & !1).max(2))
}

/// A picture's size once `width` limits it, never enlarged. 0 keeps it.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn fitted_width((w, h): (u32, u32), width: u32) -> (u32, u32) {
    if width == 0 || width >= w {
        return (w, h);
    }
    let height = u64::from(h) * u64::from(width) / u64::from(w);
    (width, (height as u32).max(1))
}

/// Two of the four channels of a pixel, to count them at once in one integer.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
const PAIR: u32 = 0x00ff_00ff;

/// `share` of 256 of the pixel `b`, and the rest of `a`.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn mixed(a: u32, b: u32, share: u32) -> u32 {
    let low = ((a & PAIR) * (256 - share) + (b & PAIR) * share) >> 8;
    let high = ((a >> 8) & PAIR) * (256 - share) + ((b >> 8) & PAIR) * share;
    (low & PAIR) | (high & !PAIR)
}

/// Calls `paint` with each row of a picture, on several threads.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn each_row(
    pixels: &mut [u8],
    width: u32,
    paint: impl Fn(usize, &mut [[u8; 4]]) + Sync,
) {
    let row = width as usize * 4;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let band = (pixels.len() / row).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (n, rows) in pixels.chunks_mut(band * row).enumerate() {
            let paint = &paint;
            scope.spawn(move || {
                for (i, line) in rows.chunks_exact_mut(row).enumerate() {
                    paint(n * band + i, line.as_chunks_mut::<4>().0);
                }
            });
        }
    });
}

/// Another size for a fractional part of an already protected picture. `area` is what can be read of it, in whole
/// pixels: nothing the film leaves out is blended in. A blend of two equal colours is that exact colour, so a black mask
/// stays black. The result is the way up of the film. `fine` is for a picture that shrinks: it averages all it covers, so
/// that a thin line never goes away.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn resample(
    pixels: &[u8],
    (w, h): (u32, u32),
    area: [f64; 4],
    [x, y, width, height]: [f64; 4],
    (ow, oh): (u32, u32),
    reframe: &crate::video_project::reframe::Reframe,
    fine: bool,
) -> Result<Vec<u8>, String> {
    let source = pixels.as_chunks::<4>().0;
    if source.len() < w as usize * h as usize {
        return Err("truncated source".into());
    }
    // Where the two neighbours of each output pixel's centre are, and their share.
    let taps = |start: f64, length: f64, count: u32, first: f64, side: f64, step: u32| {
        let step = step as usize;
        let last = (first + side) as usize - 1;
        (0..count)
            .map(|i| {
                let at = start + (f64::from(i) + 0.5) * length / f64::from(count) - 0.5;
                let at = at.clamp(first, last as f64);
                let near = at as usize;
                let next = (near + 1).min(last);
                (near * step, next * step, (at.fract() * 256.) as u32)
            })
            .collect::<Vec<(usize, usize, u32)>>()
    };
    let (across, down) = reframe.turned((ow, oh));
    // Written the right way up at once: a pass of its own over each picture took longer than the zoom.
    let flips = (
        reframe.mirror != (reframe.turns >= 2),
        matches!(reframe.turns, 1 | 2),
    );
    let sideways = reframe.turns % 2 == 1;
    if fine && (width > f64::from(across) || height > f64::from(down)) {
        let mut columns = shares(x, width, across, area[0], area[2], 1);
        let mut rows = shares(y, height, down, area[1], area[3], w);
        if flips.0 {
            columns.reverse();
        }
        if flips.1 {
            rows.reverse();
        }
        let (lines, dots) = if sideways {
            (columns, rows)
        } else {
            (rows, columns)
        };
        return Ok(averaged(source, &lines, &dots, ow));
    }
    let mut columns = taps(x, width, across, area[0], area[2], 1);
    let mut rows = taps(y, height, down, area[1], area[3], w);
    if flips.0 {
        columns.reverse();
    }
    if flips.1 {
        rows.reverse();
    }
    let (lines, dots) = if sideways {
        (columns, rows)
    } else {
        (rows, columns)
    };
    let mut out = vec![0; ow as usize * oh as usize * 4];
    each_row(&mut out, ow, |line, pixels| {
        let (near, far, between) = lines[line];
        for (pixel, &(first, second, share)) in pixels.iter_mut().zip(&dots) {
            let read = |line: usize| {
                let (a, b) = (source[line + first], source[line + second]);
                mixed(u32::from_le_bytes(a), u32::from_le_bytes(b), share)
            };
            *pixel = mixed(read(near), read(far), between).to_le_bytes();
        }
    });
    Ok(out)
}

/// The pixels each output pixel covers along one side, and the share of each, of 256 in all.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn shares(
    start: f64,
    length: f64,
    count: u32,
    first: f64,
    side: f64,
    step: u32,
) -> Vec<Vec<(usize, u32)>> {
    let each = length / f64::from(count);
    // Enlarged, two neighbours are blended, as around the centre of a pixel one wide.
    let wide = each.max(1.);
    (0..count)
        .map(|i| {
            let middle = start + (f64::from(i) + 0.5) * each;
            let (from, to) = (middle - wide / 2., middle + wide / 2.);
            let mut left = 256_u32;
            let mut taps = Vec::new();
            for at in from.floor() as i64..to.ceil() as i64 {
                let at = at as f64;
                // What is left goes to the last one: a plain colour stays that very colour.
                let done = ((to - at - 1.).max(0.) / wide * 256.).round() as u32;
                let share = left.saturating_sub(done);
                left -= share;
                if share > 0 {
                    let at = at.clamp(first, first + side - 1.) as usize;
                    taps.push((at * step as usize, share));
                }
            }
            taps
        })
        .collect()
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn averaged(
    source: &[[u8; 4]],
    lines: &[Vec<(usize, u32)>],
    dots: &[Vec<(usize, u32)>],
    width: u32,
) -> Vec<u8> {
    let mut out = vec![0; lines.len() * width as usize * 4];
    each_row(&mut out, width, |line, pixels| {
        for (pixel, across) in pixels.iter_mut().zip(dots) {
            let (mut low, mut high) = (0, 0);
            for &(line, tall) in &lines[line] {
                let (mut even, mut odd) = (0, 0);
                for &(dot, wide) in across {
                    let pixel = u32::from_le_bytes(source[line + dot]);
                    even += (pixel & PAIR) * wide;
                    odd += ((pixel >> 8) & PAIR) * wide;
                }
                low += ((even >> 8) & PAIR) * tall;
                high += ((odd >> 8) & PAIR) * tall;
            }
            *pixel = (((low >> 8) & PAIR) | (high & !PAIR)).to_le_bytes();
        }
    });
    out
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn valid_mask([x, y, right, bottom]: [f64; 4], (w, h): (u32, u32)) -> bool {
    0. <= x && x < right && right <= f64::from(w) && 0. <= y && y < bottom && bottom <= f64::from(h)
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn mask_picture(
    masks: &[(std::ops::Range<i64>, [f64; 4])],
    pixels: &mut [u8],
    size: (u32, u32),
    shown: std::ops::Range<i64>,
) -> Result<(), String> {
    let (w, _) = size;
    for (span, rect) in masks {
        if span.start >= shown.end || span.end <= shown.start {
            continue;
        }
        let [x, y, right, bottom] = *rect;
        if !valid_mask(*rect, size) {
            return Err("invalid source mask".into());
        }
        let left = x.floor() as usize;
        let end = right.ceil() as usize;
        for row in y.floor() as usize..bottom.ceil() as usize {
            let base = row * w as usize;
            pixels
                .as_chunks_mut::<4>()
                .0
                .get_mut(base + left..base + end)
                .ok_or("truncated source")?
                .fill([0, 0, 0, 255]);
        }
    }
    Ok(())
}

/// A newer request made this rendering useless.
pub(crate) const SUPERSEDED: &str = "preview superseded";

/// What the opened drawings of a rendering may take: thirty of a whole 1920 × 1080 film.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
const OPENED: usize = 256 * 1024 * 1024;

/// The drawings a rendering shows, from the back. Those that show together make one picture, made again when one leaves:
/// however many there are, a rendering holds one picture of the film and at most `OPENED` of drawings.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
struct Drawn<'a> {
    folder: &'a Path,
    all: Vec<&'a crate::video_project::drawings::Drawing>,
    film: (u32, u32),
    masks: &'a [(std::ops::Range<i64>, [f64; 4])],
    /// Those in `layer`, by their place in `all`, and how much of each shows.
    now: Vec<(usize, u8)>,
    /// RGBA, each colour already multiplied by its opacity.
    layer: Vec<u8>,
    /// The columns and the rows it covers.
    area: [std::ops::Range<usize>; 2],
    /// Those it may need again, by their record. The first to come stay: the last ones would push out those needed next.
    opened: std::collections::HashMap<&'a str, crate::video_project::drawings::Flat>,
    /// What those read so far do to the picture under them.
    effects: std::collections::HashMap<&'a str, Option<Effect>>,
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn blend(over: u8, under: u8, share: u8) -> u8 {
    let under = (u32::from(under) * u32::from(255 - share) + 127) / 255;
    (u32::from(over) + under).min(255) as u8
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
impl<'a> Drawn<'a> {
    fn open(
        source: &'a Path,
        trial: &'a ProjectTrial,
        film: (u32, u32),
        shown: &std::ops::Range<i64>,
    ) -> Result<Self, String> {
        let within = |d: &&_| {
            let crate::video_project::drawings::Drawing { span, .. } = d;
            span.start < shown.end && shown.start < span.end
        };
        Ok(Self {
            folder: source.parent().ok_or("missing project")?,
            all: trial.drawings.iter().filter(within).collect(),
            film,
            masks: &trial.masks,
            now: Vec::new(),
            layer: Vec::new(),
            area: [0..0, 0..0],
            opened: Default::default(),
            effects: Default::default(),
        })
    }

    /// One comes or goes while a lasting picture is on screen.
    fn change(&self, shown: &std::ops::Range<i64>) -> bool {
        let inside = |at: i64| shown.start < at && at < shown.end;
        self.all
            .iter()
            .any(|one| inside(one.span.start) || inside(one.span.end))
    }

    fn fades(&self, shown: &std::ops::Range<i64>) -> bool {
        self.all.iter().any(|one| one.fades(shown))
    }

    fn show(&self, shown: &std::ops::Range<i64>) -> bool {
        self.all
            .iter()
            .any(|one| one.span.start < shown.end && shown.start < one.span.end)
    }

    fn lay(
        &mut self,
        now: Vec<(usize, u8)>,
        at: i64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), String> {
        let width = self.film.0 as usize;
        let mut kept = self.now.len();
        // ponytail: a fade lays all that shows again at each picture. Keep those under it apart if that ever lags.
        if !now.starts_with(&self.now) {
            self.layer.clear();
            self.area = [0..0, 0..0];
            kept = 0;
        }
        self.layer.resize(width * self.film.1 as usize * 4, 0);
        let coming = self.all.iter().filter(|one| one.span.end > at);
        let coming: std::collections::HashSet<_> = coming.map(|one| one.picture.as_str()).collect();
        self.opened.retain(|name, _| coming.contains(name));
        let mut held: usize = self.opened.values().map(|(_, one, _)| one.len()).sum();
        let new = now.iter().skip(kept).filter_map(|&(n, _)| self.all.get(n));
        let mut shares = now.iter().skip(kept).map(|&(_, share)| share);
        let (layer, area, opened) = (&mut self.layer, &mut self.area, &mut self.opened);
        let effects = &mut self.effects;
        // Only a loupe has something to lay too: its ring.
        let bare = |effect: &Option<Effect>| effect.is_some_and(|one| one.kind != Kind::Loupe);
        crate::video_project::drawings::each(
            self.folder,
            new.map(|one| one.picture.as_str()),
            self.film,
            |name, open| {
                if cancelled() {
                    return Err(SUPERSEDED.into());
                }
                let shown = shares.next().unwrap_or(255);
                if effects.get(name).is_some_and(bare) {
                    return Ok(());
                }
                let alone;
                let (at, picture, _) = match opened.get(name) {
                    Some(one) => one,
                    None => {
                        let one = open()?;
                        effects.insert(name, one.2);
                        if bare(&one.2) {
                            return Ok(());
                        }
                        if held + one.1.len() <= OPENED {
                            held += one.1.len();
                            opened.entry(name).or_insert(one)
                        } else {
                            alone = one;
                            &alone
                        }
                    }
                };
                let [x, y, w, h] = at.map(|n| n as usize);
                let under = layer.get_mut(y * width * 4..(y + h) * width * 4);
                let under = under.ok_or("invalid drawing")?;
                // Bands of rows, together: a large project has many of these to lay.
                let threads = std::thread::available_parallelism().map_or(1, usize::from);
                let band = h.div_ceil(if w * h < 1 << 16 { 1 } else { threads });
                let paint = |under: &mut [u8], over: &[u8]| {
                    let rows = under.chunks_exact_mut(width * 4);
                    for (under, over) in rows.zip(over.chunks_exact(w * 4)) {
                        let under = under.as_chunks_mut::<4>().0.iter_mut().skip(x);
                        for (under, over) in under.zip(over.as_chunks::<4>().0) {
                            let share = blend(0, over[3], 255 - shown);
                            for (under, over) in
                                under.iter_mut().zip([over[0], over[1], over[2], 255])
                            {
                                let over = (u32::from(over) * u32::from(share) + 127) / 255;
                                *under = blend(over as u8, *under, share);
                            }
                        }
                    }
                };
                std::thread::scope(|scope| {
                    let bands = under
                        .chunks_mut(band * width * 4)
                        .zip(picture.as_raw().chunks(band * w * 4));
                    if band == h {
                        bands.for_each(|(under, over)| paint(under, over));
                    } else {
                        for (under, over) in bands {
                            scope.spawn(move || paint(under, over));
                        }
                    }
                });
                for (side, new) in area.iter_mut().zip([x..x + w, y..y + h]) {
                    *side = if side.start >= side.end {
                        new
                    } else {
                        side.start.min(new.start)..side.end.max(new.end)
                    };
                }
                Ok(())
            },
        )?;
        self.now = now;
        Ok(())
    }

    /// Over the picture `pixels` of the source, in BGRA, which lasts as long as `shown`. The masks still go over it all.
    fn over(
        &mut self,
        pixels: &mut [u8],
        at: i64,
        shown: std::ops::Range<i64>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), String> {
        let on = |(n, one): (usize, &&crate::video_project::drawings::Drawing)| {
            one.span.contains(&at).then(|| (n, one.share(at)))
        };
        let now: Vec<_> = self.all.iter().enumerate().filter_map(on).collect();
        if now.is_empty() {
            return Ok(());
        }
        if now != self.now {
            self.lay(now, at, cancelled)?;
        }
        let acting = self.now.iter().filter_map(|&(n, share)| {
            let effect = *self.effects.get(self.all.get(n)?.picture.as_str())?;
            (share > 0).then_some((effect?, share))
        });
        let acting: Vec<_> = acting.collect();
        if !acting.is_empty() {
            // First: a loupe or a mosaic would carry what a mask hides out of it.
            mask_picture(self.masks, pixels, self.film, shown)?;
            crate::video_project::effects::apply(&acting, pixels, self.film, cancelled)?;
        }
        let [columns, rows] = &self.area;
        for row in rows.clone() {
            let start = row * self.film.0 as usize;
            let line = start + columns.start..start + columns.end;
            let under = pixels.as_chunks_mut::<4>().0.get_mut(line.clone());
            let over = self.layer.as_chunks::<4>().0.get(line);
            for (under, [r, g, b, share]) in under
                .ok_or("truncated source")?
                .iter_mut()
                .zip(over.ok_or("truncated drawing")?)
            {
                if *share > 0 {
                    for (under, over) in under.iter_mut().zip([b, g, r]) {
                        *under = blend(*over, *under, *share);
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
impl ProjectTrial {
    /// The clicks are heard, even in a film without any other sound.
    fn clicks(&self) -> bool {
        self.pointer
            .as_ref()
            .is_some_and(|(pointer, _)| pointer.look.click)
    }

    /// Whether a movie of it has a sound track.
    pub fn voiced(&self, levels: &[TrackLevel]) -> bool {
        !levels.is_empty() || self.clicks() || !self.sounds.is_empty()
    }

    /// Where the film is silent, for its privacy.
    fn silent_output(
        &self,
        timeline: &crate::timeline::Timeline,
        range: &std::ops::Range<i64>,
    ) -> Vec<std::ops::Range<usize>> {
        let first = sample_at(range.start);
        let last = sample_at(range.end);
        let near = |segment: &&crate::timeline::Segment| {
            // A fractional join may share the first sample with this window.
            sample_at(segment.output.end) >= first && segment.output.start < range.end
        };
        let mut silent: Vec<_> = timeline
            .segments()
            .iter()
            .filter(near)
            .flat_map(|segment| {
                let muted = |span| segment.muted_samples(span, RATE);
                self.silence.iter().filter_map(muted)
            })
            .filter(|span| span.end > first && span.start < last)
            .collect();
        merge_spans(&mut silent);
        silent
    }

    /// Where nothing of the take is heard: there, and in the faster passages without sound.
    fn muted_output(
        &self,
        timeline: &crate::timeline::Timeline,
        range: &std::ops::Range<i64>,
    ) -> Vec<std::ops::Range<usize>> {
        let mut muted = self.silent_output(timeline, range);
        let without = timeline.segments().iter().filter(|segment| segment.muted);
        muted.extend(without.filter_map(|segment| segment.muted_samples(&segment.source, RATE)));
        merge_spans(&mut muted);
        muted
    }

    // At most 512 peaks and 100 ms of mixed samples at a time. Use the same
    // track delay, gain, join rounding and final privacy gate as playback.
    pub fn peaks(
        &self,
        path: &Path,
        timeline: &crate::timeline::Timeline,
        levels: &[TrackLevel],
        range: std::ops::Range<i64>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        let mut peaks = vec![0_u8; 512];
        let base = sample_at(range.start);
        let count = (sample_at(range.end) - base).max(1);
        let muted = self.muted_output(timeline, &range);
        for segment in timeline.segments() {
            let a = segment.output.start.max(range.start);
            let b = segment.output.end.min(range.end);
            if a >= b || segment.muted {
                continue;
            }
            if cancelled() {
                return Err("expired waveform".into());
            }
            let (start, end) = (segment.source_of(a), segment.source_of(b));
            let shown = sample_at(b) - sample_at(a);
            if shown == 0 {
                continue;
            }
            let (from, length) = if segment.steady() {
                (sample_at(a) - sample_at(segment.output.start), shown)
            } else {
                let from = sample_at(start - segment.source.start);
                (from, sample_at(end - start))
            };
            let mut mix = self
                .tracks(path, levels, segment, start..end, (from, length), 0)?
                .ok_or("missing track")?;
            // A peak needs no stretched sound, only its place.
            let mut step = (0, 0);
            while mix.taken < mix.length {
                let pcm = mix.take_until(mix.taken + RATE as usize / 10, &cancelled)?;
                let from = step;
                step = if mix.taken < mix.length {
                    let at = segment.output_of(start + boundary(mix.taken as i64, RATE));
                    (mix.taken, sample_at(at.clamp(a, b)) - sample_at(a))
                } else {
                    (mix.length, shown)
                };
                for (i, pair) in pcm.as_chunks::<2>().0.iter().enumerate() {
                    let share = i * (step.1 - from.1) / (step.0 - from.0).max(1);
                    let at = sample_at(a) + from.1 + share;
                    if muted
                        .get(muted.partition_point(|s| s.end <= at))
                        .is_some_and(|s| s.contains(&at))
                    {
                        continue;
                    }
                    let peak = pair[0].abs().max(pair[1].abs());
                    let slot = (at - base) * peaks.len() / count;
                    peaks[slot] = peaks[slot].max((peak / 128.) as u8);
                }
            }
        }
        Ok(peaks)
    }

    /// Listens to the only track `levels` leave, as it was recorded, for what would make its voice cleaner.
    pub fn measure(
        &self,
        path: &Path,
        levels: &[TrackLevel],
        duration: i64,
        cancelled: impl Fn() -> bool,
    ) -> Result<Option<Clean>, String> {
        let mut mix = self
            .mix(path, levels, 0, duration, 0)?
            .ok_or("missing track")?;
        let mut meter = Meter::new();
        while mix.taken < mix.length {
            meter.hear(&mix.take_until(mix.taken + RATE as usize / 10, &cancelled)?);
            if cancelled() {
                return Err("cancelled".into());
            }
        }
        Ok(meter.finish())
    }

    fn picture(
        &self,
        mut pixels: Vec<u8>,
        size: (u32, u32),
        shown: std::ops::Range<i64>,
    ) -> Result<Vec<u8>, String> {
        mask_picture(&self.masks, &mut pixels, size, shown)?;
        #[cfg(test)]
        if let Some(([x, y, width, height], (ow, oh))) = self.zoom {
            // The channel order stays BGRA. Do not premultiply by the unused
            // fourth byte from RGB32 when filtering neighbouring pixels.
            use image::imageops::{crop_imm, resize, FilterType};
            let mut frame =
                RgbaImage::from_raw(size.0, size.1, pixels).ok_or("truncated source")?;
            for p in frame.pixels_mut() {
                p[3] = 255;
            }
            let crop = crop_imm(&frame, x, y, width, height);
            pixels = resize(&*crop, ow, oh, FilterType::Triangle).into_raw();
        }
        Ok(pixels)
    }

    /// The tracks of `span`, in a segment: `length` samples from its sample `from` on.
    fn tracks(
        &self,
        path: &Path,
        levels: &[TrackLevel],
        segment: &crate::timeline::Segment,
        span: std::ops::Range<i64>,
        (from, length): (usize, usize),
        origin: i64,
    ) -> Result<Option<Tracks>, String> {
        if levels.is_empty() {
            return Ok(None);
        }
        let heard = |id: u32| levels.iter().find(|l| l.stream == id && l.percent > 0);
        let cleans = self
            .cleans
            .iter()
            .filter_map(|(id, clean)| Some((heard(*id)?, clean.gain(), Reducer::new(clean)?)));
        let cleans: Vec<_> = cleans.collect();
        // Each voice loses its noise alone: the others are read together.
        let only = |kept: &dyn Fn(u32) -> Option<u16>| -> Vec<_> {
            let level = |level: &TrackLevel| TrackLevel {
                stream: level.stream,
                percent: kept(level.stream).unwrap_or(0),
            };
            levels.iter().map(level).collect()
        };
        let others = only(&|id| {
            let apart = cleans.iter().any(|(level, ..)| level.stream == id);
            heard(id).filter(|_| !apart).map(|level| level.percent)
        });
        let mut plain = None;
        if cleans.is_empty() || others.iter().any(|level| level.percent > 0) {
            plain = self.mix(path, &others, span.start, span.end, origin)?;
        }
        if let Some(mix) = &mut plain {
            for (id, clean) in &self.cleans {
                if let Some(at) = mix.streams.iter().position(|stream| stream == id) {
                    // Silent already for a voice that is apart.
                    let gain = &mut mix.formats[at].2;
                    *gain = gain.map(|gain| gain * f64::from(clean.gain()));
                }
            }
            // Subtract rounded endpoints, not separately rounded lengths.
            mix.length = length;
        }
        let kept = segment.source.start - origin..segment.source.end - origin;
        let whole = if segment.steady() {
            sample_at(segment.output.end) - sample_at(segment.output.start)
        } else {
            sample_at(segment.source.end - segment.source.start)
        };
        let mut cleaned = Vec::new();
        for (level, gain, reducer) in cleans {
            // What is around counts too, up to the ends of the segment: what follows can be cut. All count from its start,
            // for a portion to have the samples of the whole film.
            let before = from.min(MARGIN);
            let after = whole.saturating_sub(from + length).min(MARGIN);
            let tick = |sample: usize| kept.start + boundary(sample as i64, RATE);
            let start = tick(from - before);
            let end = tick(from + length + after + 1).min(kept.end);
            let alone = only(&|id| (id == level.stream).then_some(100));
            let Some(mut mix) = self.mix(path, &alone, start, end, origin)? else {
                continue;
            };
            mix.length = before + length + after;
            cleaned.push(Cleaned {
                mix,
                reducer,
                gain: f32::from(level.percent) / 100. * gain,
                held: Vec::new(),
                base: from - before,
                next: from,
            });
        }
        Ok(Some(Tracks {
            plain,
            cleaned,
            length,
            taken: 0,
        }))
    }

    /// The size `picture` gives when a test crops the source.
    fn cropped(&self) -> Option<(u32, u32)> {
        #[cfg(test)]
        {
            self.zoom.map(|(_, size)| size)
        }
        #[cfg(not(test))]
        {
            None
        }
    }

    fn mix(
        &self,
        path: &Path,
        levels: &[TrackLevel],
        start: i64,
        end: i64,
        origin: i64,
    ) -> Result<Option<Mix>, String> {
        if levels.is_empty() {
            return Ok(None);
        }
        let mut mix = Mix::project(path, start, end, levels)?.ok_or("missing audio")?;
        // A track left out of the mix is not decoded at all.
        for index in 0..mix.streams.len() {
            if mix.formats[index].2 == Some(0.) {
                mix.ended[index] = true;
                // SAFETY: the stream comes from this live reader.
                unsafe { mix.reader.SetStreamSelection(mix.streams[index], false) }
                    .map_err(text)?;
            }
        }
        for &(id, ms) in &self.shifts {
            let index = mix
                .streams
                .iter()
                .position(|&s| s == id)
                .ok_or("unknown audio stream")?;
            mix.shifts[index] = i64::from(ms) * (SECOND / 1000);
        }
        let shifted = |&(index, shift): &(usize, &i64)| *shift != 0 && !mix.ended[index];
        let shifted: Vec<_> = mix.shifts.iter().enumerate().filter(shifted).collect();
        for (index, &shift) in shifted {
            let stream = mix.streams[index];
            // A single interleaved reader cannot seek to different dates
            // for two tracks. Only shifted tracks need their own reader.
            // SAFETY: Mix holds COM on this thread. The stream and its PCM
            // type come from this same checked source, and seek uses VT_I8.
            unsafe {
                let kind = mix.reader.GetCurrentMediaType(stream).map_err(text)?;
                mix.reader.SetStreamSelection(stream, false).map_err(text)?;
                let duration = mix
                    .reader
                    .GetPresentationAttribute(
                        MF_SOURCE_READER_MEDIASOURCE.0 as u32,
                        &MF_PD_DURATION,
                    )
                    .and_then(|v| PropVariantToUInt64(&v))
                    .ok()
                    .and_then(|v| i64::try_from(v).ok())
                    .filter(|&v| v > 0)
                    .unwrap_or(i64::MAX);
                let first = start.saturating_sub(shift).max(0);
                if first >= end.saturating_sub(shift).min(duration) {
                    mix.ended[index] = true;
                    continue;
                }
                let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)
                    .map_err(text)?;
                reader
                    .SetStreamSelection(ALL_STREAMS, false)
                    .map_err(text)?;
                reader.SetStreamSelection(stream, true).map_err(text)?;
                reader
                    .SetCurrentMediaType(stream, None, &kind)
                    .map_err(text)?;
                let seek = first - SECOND / 10;
                if seek > 0 {
                    reader
                        .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(seek))
                        .map_err(text)?;
                }
                mix.shifted[index] = Some(reader);
            }
        }
        // A final interpolation tap can extend beyond the end of the cut.
        let tap = mix
            .formats
            .iter()
            .map(|&(rate, _, _)| (SECOND + i64::from(rate) - 1) / i64::from(rate))
            .max()
            .unwrap_or(0);
        mix.silence = self
            .silence
            .iter()
            .map(|span| span.start - origin..span.end - origin)
            .filter(|s| s.end > start && s.start < end.saturating_add(tap))
            .collect();
        merge_spans(&mut mix.silence);
        Ok(Some(mix))
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
/// One voice made cleaner, on the samples of its segment.
struct Cleaned {
    mix: Mix,
    reducer: Reducer,
    gain: f32,
    /// Its own sound from `base` on, interleaved.
    held: Vec<f32>,
    base: usize,
    /// The next one to give.
    next: usize,
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
impl Cleaned {
    fn add(&mut self, pcm: &mut [f32], cancelled: &impl Fn() -> bool) -> Result<(), String> {
        let want = self.next..self.next + pcm.len() / 2;
        let taken = self.mix.taken;
        let ahead = want.end + MARGIN - (self.base + self.held.len() / 2);
        self.held
            .extend(self.mix.take_until(taken + ahead, cancelled)?);
        self.next = want.end;
        let made = self.reducer.reduce(&self.held, self.base, want);
        for (sum, sample) in pcm.iter_mut().zip(made) {
            *sum += sample * self.gain;
        }
        let old = self.next.saturating_sub(MARGIN).saturating_sub(self.base);
        let old = old.min(self.held.len() / 2);
        self.held.drain(..2 * old);
        self.base += old;
        Ok(())
    }
}

/// The sound of a part of a segment, at the speed of the source.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
struct Tracks {
    plain: Option<Mix>,
    cleaned: Vec<Cleaned>,
    length: usize,
    taken: usize,
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
impl Tracks {
    fn take_until(
        &mut self,
        until: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<f32>, String> {
        let until = until.min(self.length).max(self.taken);
        let mut pcm = match &mut self.plain {
            Some(mix) => mix.take_until(until, cancelled)?,
            None => vec![0.; 2 * (until - self.taken)],
        };
        for voice in &mut self.cleaned {
            voice.add(&mut pcm, cancelled)?;
        }
        self.taken = until;
        Ok(pcm)
    }
}

/// The sound of one segment, at its speed.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
struct Voice {
    mix: Tracks,
    /// And the sample of the source `mix` starts at.
    stretch: Option<(Stretch, usize)>,
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
impl Voice {
    /// What `segment` plays from `first` to `last`, on the clock of the film.
    fn open(
        trial: &ProjectTrial,
        path: &Path,
        levels: &[TrackLevel],
        segment: &crate::timeline::Segment,
        (first, last): (i64, i64),
        origin: i64,
    ) -> Result<Option<Self>, String> {
        if segment.muted {
            return Ok(None);
        }
        let kept = segment.source.start - origin;
        let length = sample_at(last) - sample_at(first);
        if segment.steady() {
            let start = segment.source_of(first) - origin;
            let place = (sample_at(first) - sample_at(segment.output.start), length);
            let span = start..start + (last - first);
            let mix = trial.tracks(path, levels, segment, span, place, origin)?;
            return Ok(mix.map(|mix| Self { mix, stretch: None }));
        }
        let begin = sample_at(segment.output.start);
        let ends = segment.steps().map(|(source, output)| {
            let read = sample_at(source.end - segment.source.start);
            [read, sample_at(output.end) - begin]
        });
        let stretch = Stretch::new(ends.collect(), sample_at(first) - begin);
        // Never past the segment: what follows can be cut.
        let from = stretch.first();
        let start = kept + boundary(from as i64, RATE);
        let span = start..segment.source.end - origin;
        let place = (from, sample_at(span.end - span.start));
        let mix = trial.tracks(path, levels, segment, span, place, origin)?;
        Ok(mix.map(|mix| Self {
            mix,
            stretch: Some((stretch, from)),
        }))
    }

    fn take(&mut self, count: usize, cancelled: &impl Fn() -> bool) -> Result<Vec<f32>, String> {
        let mix = &mut self.mix;
        match &mut self.stretch {
            Some((stretch, from)) => stretch.take(count, |until| {
                mix.take_until(until.saturating_sub(*from), cancelled)
            }),
            None => mix.take_until(mix.taken + count, cancelled),
        }
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn merge_spans<T: Ord + Copy>(spans: &mut Vec<std::ops::Range<T>>) {
    spans.sort_unstable_by_key(|s| s.start);
    spans.dedup_by(|next, current| {
        if next.start > current.end {
            return false;
        }
        current.end = current.end.max(next.end);
        true
    });
}

/// Render a project into a fresh work file. Only the local prototype calls
/// this until the editor is connected. Keep one writer across all joins.
#[cfg(test)]
pub fn render_project(
    from: &Path,
    to: &Path,
    timeline: &crate::timeline::Timeline,
    levels: &[TrackLevel],
) -> Result<(), String> {
    render_project_from(from, to, timeline, levels, 0)
}

/// The simulated source may contain just the tail of a long recording.
/// Only file timestamps are local. Round on the full output timeline.
#[cfg(test)]
fn render_project_from(
    from: &Path,
    to: &Path,
    timeline: &crate::timeline::Timeline,
    levels: &[TrackLevel],
    origin: i64,
) -> Result<(), String> {
    render_trial(from, to, timeline, levels, origin, &ProjectTrial::default())
}

#[cfg(test)]
pub(crate) fn render_trial(
    from: &Path,
    to: &Path,
    timeline: &crate::timeline::Timeline,
    levels: &[TrackLevel],
    origin: i64,
    trial: &ProjectTrial,
) -> Result<(), String> {
    render_portion(from, to, timeline, levels, origin, trial, || false)
}

#[cfg(test)]
pub(crate) fn render_portion(
    from: &Path,
    to: &Path,
    timeline: &crate::timeline::Timeline,
    levels: &[TrackLevel],
    origin: i64,
    trial: &ProjectTrial,
    cancelled: impl Fn() -> bool,
) -> Result<(), String> {
    render_to(
        from,
        Output::Movie(Destination::File(to)),
        timeline,
        levels,
        origin,
        trial,
        cancelled,
    )
    .map(|_| ())
}

/// The composed picture shown at `at`, protected like the film, and the
/// film's frame rate. Used for posters and to aim a zoom or a mask.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn project_still(
    from: &Path,
    timeline: &crate::timeline::Timeline,
    trial: ProjectTrial,
    at: i64,
    cancelled: impl Fn() -> bool,
) -> Result<(RgbaImage, u32), String> {
    let mut image = None;
    let trial = ProjectTrial {
        portion: Some(at..at + 1),
        ..trial
    };
    let to = Output::Still(&mut image);
    let fps = render_to(from, to, timeline, &[], 0, &trial, cancelled)?;
    Ok((image.ok_or("no picture")?, fps))
}

/// The whole film in a new file, a silent GIF when it has `gif` options.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn export_project(
    from: &Path,
    to: &Path,
    timeline: &crate::timeline::Timeline,
    levels: &[TrackLevel],
    trial: &ProjectTrial,
    gif: Option<GifOptions>,
    cancelled: impl Fn() -> bool,
) -> Result<(), String> {
    let to = match gif {
        Some(options) => Output::Gif(to, options),
        None => Output::Movie(Destination::File(to)),
    };
    render_to(from, to, timeline, levels, 0, trial, cancelled).map(|_| ())
}

// Keep playback bytes out of the filesystem, including on abrupt exit.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn preview_bytes(
    from: &Path,
    timeline: &crate::timeline::Timeline,
    levels: &[TrackLevel],
    origin: i64,
    trial: &ProjectTrial,
    limit: usize,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<u8>, String> {
    use windows::Win32::System::Com::{STREAM_SEEK_END, STREAM_SEEK_SET};
    use windows::Win32::UI::Shell::SHCreateMemStream;
    let _com = init_thread()?;
    // SAFETY: COM is initialized. The memory stream outlives the writer.
    // Read only after finalization into a checked, fully allocated buffer.
    unsafe {
        let memory = SHCreateMemStream(None).ok_or("no preview stream")?;
        let stream = MFCreateMFByteStreamOnStream(&memory).map_err(text)?;
        render_to(
            from,
            Output::Movie(Destination::Memory(&stream)),
            timeline,
            levels,
            origin,
            trial,
            cancelled,
        )?;
        let mut size = 0;
        memory
            .Seek(0, STREAM_SEEK_END, Some(&mut size))
            .map_err(text)?;
        if size == 0 || size > limit as u64 || size > u64::from(u32::MAX) {
            return Err("oversized portion".into());
        }
        memory.Seek(0, STREAM_SEEK_SET, None).map_err(text)?;
        let mut bytes = vec![0; size as usize];
        let mut read = 0;
        memory
            .Read(bytes.as_mut_ptr().cast(), size as u32, Some(&mut read))
            .ok()
            .map_err(text)?;
        if u64::from(read) != size {
            return Err("truncated portion".into());
        }
        Ok(bytes)
    }
}

/// Where the passages of `spent` are, in fifths of the film: the first ones tell the most when there is no time for all.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
const PASSAGES: [i64; 5] = [2, 0, 4, 1, 3];

/// After this long, no other passage is made.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
const SPENT: std::time::Duration = std::time::Duration::from_secs(4);

/// Bits per second that the pictures of the exported movie, written at `fps`, take with the care of `trial`: from at most
/// five passages of a second, made like the export and kept in memory.
// ponytail: a movie has a whole picture every `fps` ones, so every second at the regular pace of a take. A film of pictures
// that last longer weighs less than said; count the first picture of a passage apart if such films come.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn spent(
    from: &Path,
    timeline: &crate::timeline::Timeline,
    mut trial: ProjectTrial,
    fps: u32,
    cancelled: impl Fn() -> bool,
) -> Result<u32, String> {
    let begun = std::time::Instant::now();
    // Of the picture alone.
    trial.sounds.clear();
    if let Some((pointer, _)) = &mut trial.pointer {
        pointer.look.click = false;
    }
    let film = timeline.duration();
    // One picture less than a second: one that starts in the middle of a picture would show one more, a whole one again.
    let shown = SECOND - boundary(1, fps);
    let count = ((film + SECOND - 1) / SECOND).clamp(1, PASSAGES.len() as i64);
    let (mut bytes, mut length) = (0, 0);
    for part in PASSAGES.into_iter().filter(|part| *part < count) {
        if length > 0 && begun.elapsed() > SPENT {
            break;
        }
        let (start, end) = (part * film / count, (part + 1) * film / count);
        let aside = (end - start - SECOND).max(0) / 2;
        trial.portion = Some(start + aside..end.min(start + aside + shown.max(1)));
        length += (end - start).min(SECOND);
        let most = u32::MAX as usize;
        bytes += preview_bytes(from, timeline, &[], 0, &trial, most, &cancelled)?.len() as i128;
    }
    Ok((bytes * 8 * i128::from(SECOND) / i128::from(length.max(1))).min(u32::MAX.into()) as u32)
}

/// Whether this PC writes a movie of `size` at `fps`. An encoder can open, then refuse its first picture.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn writes(size: (u32, u32), fps: u32) -> bool {
    let tried = || -> Result<(), String> {
        let _com = init_thread()?;
        // SAFETY: COM and Media Foundation are started on this thread. The stream outlives the writer.
        let stream = unsafe {
            let memory = windows::Win32::UI::Shell::SHCreateMemStream(None).ok_or("no stream")?;
            MFCreateMFByteStreamOnStream(&memory).map_err(text)?
        };
        let encoding = Encoding {
            rate: bitrate(size, fps, SCREEN_BPP),
            steady: None,
            preserve_timing: true,
            hardware: true,
            low_latency: false,
        };
        let to = Destination::Memory(&stream);
        let mut writer = Writer::encode(to, size, size, fps, &[], encoding)?;
        writer.video(&vec![0; size.0 as usize * size.1 as usize * 4], 0)?;
        writer.finish()
    };
    tried()
        .inspect_err(|error| eprintln!("{size:?} at {fps}: {error}"))
        .is_ok()
}

/// What one pass over the edited film produces.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
enum Output<'a> {
    Movie(Destination<'a>),
    Gif(&'a Path, GifOptions),
    Still(&'a mut Option<RgbaImage>),
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
enum Sink<'a> {
    /// With the grid of a movie at a lower rate than the film.
    Movie(Writer, Option<Grid>),
    Gif(FilmGif),
    Still(&'a mut Option<RgbaImage>),
}

/// The regular instants of an output that shows fewer pictures than the film.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
struct Grid {
    fps: u32,
    next: i64,
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
impl Grid {
    /// When the picture that the film shows until `end` does: from the first of these instants it covers to the one of
    /// the next picture. Nothing when it falls between two.
    fn take(&mut self, end: i64) -> Option<std::ops::Range<i64>> {
        let start = boundary(self.next, self.fps);
        if start >= end {
            return None;
        }
        while boundary(self.next, self.fps) < end {
            self.next += 1;
        }
        Some(start..boundary(self.next, self.fps))
    }
}

/// Samples the composed film on the GIF's own regular grid.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
struct FilmGif {
    gif: GifWriter,
    grid: Grid,
    shown: u64,
    pending: Option<RgbaImage>,
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
impl FilmGif {
    fn replace(&mut self, image: Option<RgbaImage>, at: i64) -> Result<(), String> {
        // Centiseconds, rounded on the whole film rather than per image.
        let at = ((at + 50_000) / 100_000) as u64;
        if let Some(before) = std::mem::replace(&mut self.pending, image) {
            self.gif.write(before, at.saturating_sub(self.shown))?;
        }
        self.shown = at;
        Ok(())
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn film_picture(mut pixels: Vec<u8>, (w, h): (u32, u32)) -> Result<RgbaImage, String> {
    crate::capture::opaque_rgba(&mut pixels);
    RgbaImage::from_raw(w, h, pixels).ok_or_else(|| "truncated picture".into())
}

/// The rate, at least, of a film with zooms, drawings or a pointer drawn again: one of lasting pictures announces a rate too low to move at.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) const MOVING: u32 = 30;

/// The instant of the film whose picture shows at `at`: a passage played faster keeps one at each step of `fps`.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn paced(segment: &crate::timeline::Segment, at: i64, fps: u32) -> i64 {
    if !segment.fast() {
        return at;
    }
    let since = at - segment.output.start;
    let step = |index| boundary(index, fps);
    // Rounding can put a boundary one step back.
    let index = (i128::from(since) * i128::from(fps) / i128::from(SECOND)) as i64;
    segment.output.start
        + if step(index + 1) <= since {
            step(index + 1)
        } else {
            step(index)
        }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn render_to(
    from: &Path,
    to: Output<'_>,
    timeline: &crate::timeline::Timeline,
    levels: &[TrackLevel],
    origin: i64,
    trial: &ProjectTrial,
    cancelled: impl Fn() -> bool,
) -> Result<u32, String> {
    // A GIF and a still are silent.
    let (levels, still) = match to {
        Output::Movie(_) => (levels, false),
        Output::Gif(..) => (&[][..], false),
        Output::Still(_) => (&[][..], true),
    };
    let faster = timeline.faster();
    // Let the converter shrink unprotected previews before allocating RGB
    // frames. Masks and crops always operate on full-size source pixels.
    let width = trial
        .preview_width
        .filter(|_| trial.preview && trial.masks.is_empty() && trial.cropped().is_none())
        .filter(|_| trial.zooms.is_empty() && trial.drawings.is_empty() && trial.reframe.none())
        .filter(|_| trial.backdrop.is_none());
    // Full-size protected seeks need the same ordered frames as exports.
    // MF_LOW_LATENCY can return timestamps out of order after a seek.
    let mut frames = Frames::decode(from, width, true)?;
    let heavy = timeline.segments().iter().any(|segment| {
        let portion = trial.portion.as_ref();
        segment.fast()
            && portion.is_none_or(|p| segment.output.start < p.end && p.start < segment.output.end)
    });
    // A faster passage decodes many pictures for each one it shows: it takes all the threads.
    if trial.preview && trial.preview_width.is_some() && !heavy {
        preview_workers(&frames.reader).map_err(text)?;
    }
    let source = (frames.width, frames.height);
    if !trial.reframe.inside(source) {
        return Err("invalid framing".into());
    }
    let area = crate::video_project::backdrop::kept(&trial.reframe, &trial.backdrop, source);
    let film = trial.reframe.film(source);
    let film = trial.backdrop.as_ref().map_or(film, |b| b.whole(film));
    let mut input = trial.cropped().unwrap_or(film);
    // Let the writer scale only after the source masks are applied.
    let size = if trial.preview && width.is_none() {
        halved(input)
    } else {
        trial.movie.size(input)
    };
    let whole = ((input.0 & !1).max(2), (input.1 & !1).max(2));
    let smaller = !trial.preview && size != whole;
    // Compose an enlarged or cropped preview, or a smaller movie, directly at the size it is written.
    let plain = trial.zooms.is_empty() && trial.reframe.none() && trial.backdrop.is_none();
    if smaller || trial.preview && !plain {
        input = size;
    }
    let folder = from.parent().ok_or("missing project")?;
    let scene = trial.backdrop.as_ref();
    let scene = scene
        .map(|b| Scene::open(folder, b, &trial.reframe, source, input))
        .transpose()?;
    let mut fps = (frames.fps.round() as u32).clamp(1, 120);
    if !(trial.zooms.is_empty() && trial.drawings.is_empty() && trial.pointer.is_none()) || faster {
        fps = fps.max(MOVING);
    }
    let movie = matches!(to, Output::Movie(_));
    let (clicks, voiced) = (trial.clicks() && movie, trial.voiced(levels) && movie);
    let tracks: &[u32] = if voiced { &[2] } else { &[] };
    let base = if origin == 0 {
        0
    } else {
        timeline.output_at(origin).ok_or("excluded start")?
    };
    let portion = trial.portion.clone().unwrap_or(base..timeline.duration());
    if portion.is_empty() || portion.start < base || portion.end > timeline.duration() {
        return Err("invalid preview range".into());
    }
    let offset = portion.start;
    // From the first picture of the portion to its last one, on the source clock.
    let of = |at| timeline.at(at).ok_or("invalid preview range");
    let last = of(portion.end - 1)?.source_of(portion.end - 1);
    let pictures = of(portion.start).map(|s| s.source_of(paced(s, portion.start, fps)))?
        ..last.saturating_add(1);
    let mut drawn = Drawn::open(from, trial, source, &pictures)?;
    let mut cameras = Vec::new();
    for zoom in &trial.zooms {
        // The first picture can be the one its source shows from just before.
        let first = pictures.start - SECOND / i64::from(fps);
        let near = zoom.span.start < pictures.end && zoom.span.end > first;
        let camera = near
            .then(|| Camera::open(from, zoom, &trial.masks, area, timeline))
            .transpose()?;
        cameras.push(camera.flatten());
    }
    let mut pointer = trial
        .pointer
        .as_ref()
        .map(|(pointer, film)| {
            let seen = match &to {
                Output::Gif(_, options) => options.fps.clamp(1, fps),
                _ => trial.movie.fps(fps),
            };
            let masks = &trial.masks;
            crate::video_project::pointer::Shown::open(from, pointer, masks, *film, source, seen)
        })
        .transpose()?;
    let mut sink = match to {
        Output::Movie(to) => {
            let written = trial.movie.fps(fps);
            let encoding = Encoding {
                rate: trial.movie.rate(size, written),
                steady: trial.steady,
                preserve_timing: true,
                hardware: !trial.preview && input == size,
                low_latency: trial.preview && trial.preview_width.is_some(),
            };
            let grid = (written < fps).then_some(Grid {
                fps: written,
                next: 0,
            });
            let writer = Writer::encode(to, input, size, written, tracks, encoding)?;
            Sink::Movie(writer, grid)
        }
        Output::Gif(path, options) => {
            let fitted = fitted_width(input, options.width);
            Sink::Gif(FilmGif {
                gif: GifWriter::create(path, fitted, options)?,
                grid: Grid {
                    fps: options.fps.max(1),
                    next: 0,
                },
                shown: 0,
                pending: None,
            })
        }
        Output::Still(image) => Sink::Still(image),
    };
    let mut sound = ProjectSound::new(offset);
    // The Windows AAC encoder loses the attack at the head of a fresh
    // stream. The player skips one silent AAC frame in the decoded mix,
    // so the video must still begin and advance on the unpadded clock.
    if trial.preview && trial.prime_audio && voiced {
        if let Sink::Movie(writer, _) = &mut sink {
            sound.lead = boundary(1024, RATE);
            writer.audio_for(0, &[0; 2048], 0, sound.lead)?;
        }
    }
    #[cfg(test)]
    let mut video_trace = None;
    #[cfg(test)]
    if let Some(dir) = &trial.trace {
        video_trace = Some(File::create_new(dir.join("frames.bgra")).map_err(text)?);
        sound.trace = Some(BufWriter::new(
            File::create_new(dir.join("mix.pcm")).map_err(text)?,
        ));
    }
    sound.muted = trial.muted_output(timeline, &portion);
    if movie && !trial.sounds.is_empty() {
        let folder = from.parent().ok_or("missing project")?;
        let (clips, dips) = (&trial.sounds, &trial.dips);
        sound.added = crate::video_project::sounds::Added::open(folder, clips, dips, timeline)?;
        sound.silence = trial.silent_output(timeline, &portion);
        if let Some(added) = &mut sound.added {
            let margin = boundary(MARGIN as i64 + 1, RATE);
            let around = (portion.start - margin).max(0)..portion.end + margin;
            added.silence = trial.silent_output(timeline, &around);
        }
    }
    if clicks {
        // One that starts just before the portion is still heard in it.
        let heard = (portion.start - CLICK).max(0)..portion.end;
        let dates = crate::video_project::pointer::clicks(
            from,
            timeline,
            &trial.silence,
            &trial.masks,
            heard,
        )?;
        sound.clicks = dates.into_iter().map(sample_at).collect();
        sound.click = click();
    }
    for segment in timeline.segments() {
        let first = segment.output.start.max(offset);
        let last = segment.output.end.min(portion.end);
        if first >= last {
            continue;
        }
        let fast = segment.fast();
        let run = timeline.run(segment);
        let start = segment.source_of(paced(segment, first, fps)) - origin;
        // After its last instant: slowed down, the next one can show the same picture.
        let end = segment.source_of(last - 1) + 1 - origin;
        if let Some(pointer) = &mut pointer {
            pointer.enter(origin + start, &run)?;
        }
        let mut voice = Voice::open(trial, from, levels, segment, (first, last), origin)?;
        // A portion can start inside a retained frame, even a tick before
        // the next cut. Never extend a frame from outside this passage. One
        // goes on through the limit of a speed, which cuts nothing.
        let kept = run.start - origin;
        let mut lower = start;
        if (trial.preview || still) && start > kept {
            lower = kept.max(start - 2 * SECOND / i64::from(fps));
        }
        // A seek at the fragment boundary or last tick can return EOF.
        // Decode from before the search window, keeping the strict cutoff.
        if start > 0 {
            frames.seek((lower - 1).max(0))?;
        }
        let mut candidate = frames.next_sample(lower)?;
        if lower > kept && candidate.as_ref().is_none_or(|(t, _)| *t > start) {
            // Sparse source: recover the preceding picture at its actual timestamp.
            frames.seek((lower - 1).max(0))?;
            candidate = frames.next_sample(kept)?;
        }
        // Copied out once it shows: a faster passage leaves most of them.
        let Some((mut time, mut read)) = candidate.filter(|(time, _)| *time < run.end - origin)
        else {
            return Err("no frame in a kept interval".into());
        };
        let candidate_time = time;
        // The first retained picture fills the gap from the cut to its
        // timestamp. Probe the cut only for ambiguous sparse seeks where
        // no predecessor was seen and an earlier mask could matter.
        let is_first = |time| -> Result<bool, String> {
            if time != candidate_time {
                return Ok(false);
            }
            if lower == kept {
                return Ok(true);
            }
            if !trial
                .masks
                .iter()
                .any(|(span, _)| span.start < origin + time && span.end > run.start)
            {
                return Ok(false);
            }
            let mut head = Frames::decode(from, width, true)?;
            head.seek((kept - 1).max(0))?;
            // Both picture slots may be occupied. Read only the timestamp
            // without copying a third frame into an application buffer.
            let (first_time, _) = head.next_sample(kept)?.ok_or("missing first frame")?;
            if first_time > time {
                return Err("inconsistent first frame".into());
            }
            Ok(first_time == time)
        };
        // When the film shows the picture of `next`. Faster, it has no room for them all: each of its instants takes the
        // one shown there.
        let due = |next: i64| {
            let until = segment.output_of(next);
            if !fast {
                return until;
            }
            let here = paced(segment, until, fps);
            if segment.source_of(here) < next {
                paced(segment, here + 2 * SECOND / i64::from(fps) - 1, fps)
            } else {
                here
            }
        };
        // Where a picture stops in the source, for the masks: all that passes while it shows, or one placed over what is
        // seen would start after it.
        let covers = |next: i64| {
            let until = due(next).min(segment.output.end);
            next.max(segment.source_of(until))
        };
        let mut at = first;
        let mut emit = |pixels, time: i64, at, until, source_end| -> Result<(), String> {
            if cancelled() {
                return Err(SUPERSEDED.into());
            }
            let source_start = origin + if is_first(time)? { kept } else { time };
            // Redraw a lasting picture at a regular pace while a zoom
            // moves, from where the film shows it first: a portion that
            // starts in the middle frames it like the export.
            let grid = if fast {
                paced(segment, at, fps)
            } else {
                segment.output_of(source_start).min(at)
            };
            let shown = segment.source_of(at)..segment.source_of(until);
            // The drawings are part of what a mask hides, whatever was pasted in them.
            let layered = pointer.is_some() || drawn.show(&shown);
            let mut pixels: Vec<u8> = pixels;
            if !layered {
                pixels = trial.picture(pixels, source, source_start..source_end)?;
            }
            let mut moving =
                drawn.change(&shown) || trial.zooms.iter().any(|zoom| zoom.moves(&shown));
            // From one picture before: a portion that starts in the middle of a move ends it like the export.
            let since = segment.source_of(at - SECOND / i64::from(fps))..shown.end;
            moving |= drawn.fades(&since);
            if let Some(pointer) = &mut pointer {
                moving |= pointer.moves(&since)?;
            }
            for camera in cameras.iter_mut().flatten() {
                moving |= camera.moves(&since, &cancelled)?;
            }
            let mut index = if moving {
                i128::from(at - grid) * i128::from(fps) / i128::from(SECOND)
            } else {
                0
            } as i64;
            // Rounding can put a boundary one picture back.
            while moving && grid + boundary(index + 1, fps) <= at {
                index += 1;
            }
            let mut at = at;
            while at < until {
                let instant = if moving {
                    segment.source_of(grid + boundary(index, fps))
                } else {
                    shown.start
                }
                .max(segment.source.start);
                index += 1;
                let mut end = until;
                let next = grid + boundary(index, fps);
                if moving && until - next >= SECOND / i64::from(fps) / 2 {
                    end = next;
                }
                let (mut crop, mut whole) = (None, false);
                for (zoom, camera) in trial.zooms.iter().zip(&mut cameras) {
                    crop = match camera {
                        Some(camera) => camera.crop(instant, &cancelled)?,
                        None => zoom.within(instant, area),
                    };
                    if crop.is_some() {
                        whole = zoom.whole;
                        break;
                    }
                }
                // One that falls between two of a slower export is not painted.
                let given = match &mut sink {
                    Sink::Movie(_, Some(grid)) | Sink::Gif(FilmGif { grid, .. }) => {
                        grid.take(end - offset)
                    }
                    _ => Some(at - offset..end - offset),
                };
                let mut painted = None;
                if layered && given.is_some() {
                    let mut copy = match end == until {
                        true => std::mem::take(&mut pixels),
                        false => pixels.clone(),
                    };
                    // Under the drawings, like a pointer that was filmed.
                    if let Some(pointer) = &mut pointer {
                        pointer.over(&mut copy, instant, &(source_start..source_end))?;
                    }
                    drawn.over(&mut copy, instant, source_start..source_end, &cancelled)?;
                    painted = Some(trial.picture(copy, source, source_start..source_end)?);
                }
                let pixels = painted.as_ref().unwrap_or(&pixels);
                let compose = || -> Result<std::borrow::Cow<'_, Vec<u8>>, String> {
                    if let Some(scene) = &scene {
                        return Ok(std::borrow::Cow::Owned(scene.compose(pixels, crop, whole)?));
                    }
                    // Unzoomed pictures keep the reader's pixels as they are.
                    let plain = crop.is_none() && trial.reframe.none() && input == source;
                    if trial.cropped().is_some() || plain {
                        return Ok(std::borrow::Cow::Borrowed(pixels));
                    }
                    let (part, reframe) = (crop.unwrap_or(area), &trial.reframe);
                    let all = reframe.area(source);
                    let shown = resample(pixels, source, all, part, input, reframe, smaller)?;
                    Ok(std::borrow::Cow::Owned(shown))
                };
                match &mut sink {
                    Sink::Movie(writer, _) => {
                        if let Some(shown) = given {
                            let pixels = compose()?;
                            #[cfg(test)]
                            if let Some(trace) = &mut video_trace {
                                use std::io::Write;
                                trace.write_all(&pixels).map_err(text)?;
                            }
                            let until = shown.end.min(portion.end - offset);
                            writer.video_for(&pixels, shown.start, until - shown.start)?;
                        }
                        if voiced {
                            sound.feed(writer, voice.as_mut(), end, &cancelled)?;
                        }
                    }
                    Sink::Gif(film) => {
                        if let Some(shown) = given {
                            // Shrink without copying the whole picture. Each
                            // channel stays apart, whatever its order.
                            let pixels = compose()?;
                            let whole = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
                                input.0,
                                input.1,
                                pixels.as_slice(),
                            )
                            .ok_or("truncated picture")?;
                            let size = (film.gif.size.0.into(), film.gif.size.1.into());
                            let small = image::imageops::thumbnail(&whole, size.0, size.1);
                            let small = film_picture(small.into_raw(), size)?;
                            film.replace(Some(small), shown.start)?;
                        }
                    }
                    Sink::Still(image) => {
                        **image = Some(film_picture(compose()?.into_owned(), input)?);
                    }
                }
                at = end;
                trial
                    .progress
                    .store(at - offset, std::sync::atomic::Ordering::Relaxed);
                if cancelled() {
                    return Err(SUPERSEDED.into());
                }
            }
            Ok(())
        };
        // Clip playback at the join, but protect the entire source frame.
        // With no successor, include any remaining masks through EOF.
        let mut source_end = i64::MAX;
        while let Some((next, image)) = frames.next_sample(i64::MIN)? {
            if next >= end {
                source_end = covers(origin + next);
                break;
            }
            if next <= time {
                return Err("video timestamps are out of order".into());
            }
            if next <= start {
                (time, read) = (next, image);
                continue;
            }
            let until = due(origin + next);
            if fast && until <= at {
                (time, read) = (next, image);
                continue;
            }
            if until >= last {
                source_end = covers(origin + next);
                break;
            }
            emit(frames.bgra(&read)?, time, at, until, covers(origin + next))?;
            (time, read, at) = (next, image, until);
        }
        emit(frames.bgra(&read)?, time, at, last, source_end)?;
    }
    #[cfg(test)]
    if let Some(trace) = &mut sound.trace {
        use std::io::Write;
        trace.flush().map_err(text)?;
    }
    match sink {
        Sink::Movie(writer, _) => writer.finish()?,
        Sink::Gif(mut film) => {
            film.replace(None, portion.end - offset)?;
            film.gif.finish()?;
        }
        Sink::Still(_) => {}
    }
    Ok(fps)
}

/// Writes the sound from frame `written` up to the moment `until`, in packets of 100 ms made `channels` at
/// `volume`; returns the frames written.
fn feed(
    writer: &mut Writer,
    mix: &mut Mix,
    (channels, volume): (u32, f32),
    mut written: usize,
    until: i64,
) -> Result<usize, String> {
    let until = ((until.max(0) as i128 * RATE as i128 / SECOND as i128) as usize).min(mix.length);
    while written < until {
        let next = (written + RATE as usize / 10).min(until);
        let pcm = shape(mix.take(next)?, channels, volume);
        writer.audio(0, &pcm, written as i64 * SECOND / RATE as i64)?;
        written = next;
    }
    Ok(written)
}

/// Stereo samples made `channels` (1 averages the two sides) at `volume` (1 keeps it).
fn shape(stereo: Vec<i16>, channels: u32, volume: f32) -> Vec<i16> {
    let level = |value: f32| {
        (value * volume)
            .round()
            .clamp(i16::MIN as f32, i16::MAX as f32) as i16
    };
    match channels {
        1 => stereo
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[left, right]| level((*left as f32 + *right as f32) / 2.0))
            .collect(),
        _ => stereo
            .into_iter()
            .map(|value| level(value as f32))
            .collect(),
    }
}

/// How a GIF is made from a video.
#[derive(Clone, Copy, Debug)]
pub struct GifOptions {
    pub fps: u32,
    /// Width in pixels, the height following; 0 keeps the video's. Never enlarges.
    pub width: u32,
    /// Pixels that did not change since the previous frame become transparent, which weighs less.
    pub optimize: bool,
    /// 1 to 100: the care given to the colors of each frame.
    pub quality: u8,
}

/// A looping GIF under construction, one whole picture at a time.
struct GifWriter {
    encoder: gif::Encoder<BufWriter<File>>,
    size: (u16, u16),
    options: GifOptions,
    /// What the GIF shows so far, when optimized: a pixel is compared to it, not to the previous frame, or a
    /// slow fade would stay transparent frame after frame and never be painted.
    drawn: Vec<u8>,
}

impl GifWriter {
    fn create(to: &Path, (width, height): (u32, u32), options: GifOptions) -> Result<Self, String> {
        let size = (
            width.min(u16::MAX as u32) as u16,
            height.min(u16::MAX as u32) as u16,
        );
        let file = BufWriter::new(File::create(to).map_err(text)?);
        let mut encoder = gif::Encoder::new(file, size.0, size.1, &[]).map_err(text)?;
        encoder.set_repeat(gif::Repeat::Infinite).map_err(text)?;
        Ok(Self {
            encoder,
            size,
            options,
            drawn: Vec::new(),
        })
    }

    /// `delay` in centiseconds, the GIF's unit.
    fn write(&mut self, image: RgbaImage, delay: u64) -> Result<(), String> {
        let mut pixels = image.into_raw();
        if self.options.optimize && self.drawn.is_empty() {
            self.drawn.clone_from(&pixels);
        } else if self.options.optimize {
            for (pixel, old) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(self.drawn.as_chunks_mut::<4>().0)
            {
                // Pure black covers private pixels: never leave the shade it replaces on screen.
                let black = pixel[..3] == [0; 3] && old[..3] != [0; 3];
                match !black
                    && pixel
                        .iter()
                        .zip(old.iter())
                        .take(3)
                        .all(|(a, b)| a.abs_diff(*b) <= 2)
                {
                    true => pixel[3] = 0,
                    false => *old = *pixel,
                }
            }
        }
        let quality = self.options.quality.clamp(1, 100) as i32;
        let speed = (30 - (quality - 1) * 29 / 99).clamp(1, 30);
        let (w, h) = self.size;
        let mut frame = gif::Frame::from_rgba_speed(w, h, &mut pixels, speed);
        let mut left = delay.max(2);
        frame.dispose = gif::DisposalMethod::Keep;
        // A longer pause than one frame can hold goes on under empty frames.
        loop {
            frame.delay = left.min(u16::MAX as u64) as u16;
            self.encoder.write_frame(&frame).map_err(text)?;
            left -= u64::from(frame.delay);
            if left == 0 {
                return Ok(());
            }
            frame = gif::Frame::from_rgba_speed(1, 1, &mut [0; 4], 30);
            frame.dispose = gif::DisposalMethod::Keep;
        }
    }

    fn finish(self) -> Result<(), String> {
        finish_gif(self.encoder)
    }
}

/// Makes a looping GIF of the video at `from`, silent.
pub fn gif(from: &Path, to: &Path, options: GifOptions) -> Result<(), String> {
    let mut frames = Frames::open(from, Some(options.width))?;
    let (width, height) = (frames.width, frames.height);
    let mut writer = GifWriter::create(to, (width, height), options)?;
    // Centiseconds, the GIF's unit; each frame's delay is rounded so that the total stays on time.
    let step = 100.0 / options.fps.max(1) as f64;
    let (mut due, mut shown) = (0.0f64, 0u64);
    let mut pending: Option<RgbaImage> = None;
    // A frame counts for the time it is due when it shows less than half a centisecond before.
    while let Some((time, image)) = frames.next_from(((due - 0.5) * 100_000.0) as i64)? {
        // A frame shows at its own time: after a gap the recorder left, or in a video slower than the GIF, the one
        // before stays on screen until then instead of the next ones playing slowed down.
        let at = due.max(time as f64 / 100_000.0);
        match pending.replace(image) {
            Some(before) => {
                let delay = (at.round() as u64).saturating_sub(shown);
                shown += delay;
                writer.write(before, delay)?;
            }
            None => shown = at.round() as u64,
        }
        due = at + step;
    }
    if let Some(last) = pending {
        writer.write(last, step.round() as u64)?;
    }
    writer.finish()
}

fn finish_gif<W: std::io::Write>(encoder: gif::Encoder<W>) -> Result<(), String> {
    encoder.into_inner().map_err(text)?.flush().map_err(text)
}

#[cfg(test)]
pub(crate) fn assert_com_released() {
    // SAFETY: probe the current test thread and release only a successful probe.
    let result = unsafe {
        let status = windows::Win32::System::Com::CoInitializeEx(None, COINIT_MULTITHREADED);
        if status.is_ok() {
            windows::Win32::System::Com::CoUninitialize();
        }
        status
    };
    assert_eq!(result, windows::Win32::Foundation::S_OK);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::timeline::Timeline;

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_audio_excludes_the_first_cut_sample_after_a_rounded_packet_timestamp() {
        let dir = crate::video_project::tests::scratch("audio-cut-edge");
        let path = dir.join("source.mp4");
        video_trial_clip(&path, 30, 1);
        let levels = crate::retouch::project_levels(&path).unwrap();
        // After a seek, sample 2 starts the packet at tick 416 (rounded
        // down). Sample 3 starts exactly at tick 625, the cut itself.
        let last = |end, removed| {
            let mut mix = Mix::project(&path, 0, end, &levels).unwrap().unwrap();
            mix.add(0, boundary(2, RATE), &[1000, removed]);
            mix.add(1, 0, &[0; 4]);
            mix.take(4).unwrap().pop().unwrap()
        };
        let edge = boundary(3, RATE);
        let kept = last(edge, 11000);
        let control = last(edge, 0);
        let extended = last(edge + SECOND / i64::from(RATE) + 1, 11000);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(extended, 11000);
        assert_eq!(kept, 1000);
        assert_eq!(control, kept);
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_shift_changes_the_mix_but_not_the_other_track_in_solo() {
        let dir = crate::video_project::tests::scratch("muted-shift");
        let path = dir.join("source.mp4");
        video_trial_clip(&path, 30, 1);
        let mut levels = crate::retouch::project_levels(&path).unwrap();
        let stream = levels[0].stream;
        let trial = ProjectTrial {
            shifts: vec![(stream, 40)],
            ..Default::default()
        };
        let open = |levels: &[TrackLevel]| {
            trial
                .mix(&path, levels, SECOND, SECOND + SECOND / 5, 0)
                .unwrap()
                .unwrap()
        };
        let mut audible = open(&levels);
        let both = audible.take(9600).unwrap();
        drop(audible);
        let unshifted = Mix::project(&path, SECOND, SECOND + SECOND / 5, &levels)
            .unwrap()
            .unwrap()
            .take(9600)
            .unwrap();
        assert!(both != unshifted);

        levels[0].percent = 0;
        let reference = Mix::project(&path, SECOND, SECOND + SECOND / 5, &levels)
            .unwrap()
            .unwrap()
            .take(9600)
            .unwrap();
        let mut solo = open(&levels);
        let signal = solo.take(9600).unwrap();
        drop(solo);
        std::fs::remove_dir_all(dir).unwrap();
        assert!(signal.iter().any(|s| s.unsigned_abs() > 1000));
        assert!(signal != both);
        assert!(signal == reference);
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_empty_ranges_are_silent_and_each_track_seeks_independently() {
        let dir = crate::video_project::tests::scratch("audio-range");
        let path = dir.join("source.mp4");
        video_trial_clip(&path, 30, 1);
        let levels = crate::retouch::project_levels(&path).unwrap();
        let mut trial = ProjectTrial {
            shifts: vec![
                (levels[0].stream, -7_200_000),
                (levels[1].stream, 7_200_000),
            ],
            ..Default::default()
        };
        let mut empty = trial
            .mix(&path, &levels, 0, SECOND / 5, 0)
            .unwrap()
            .unwrap();
        // An empty interval must not start decoding either track.
        let silent = empty
            .take_until(9600, || panic!("unexpected audio read"))
            .unwrap();
        drop(empty);
        trial.shifts[1].1 = -1000;
        let mut mixed = trial
            .mix(&path, &levels, 0, SECOND / 5, 0)
            .unwrap()
            .unwrap();
        let signal = mixed.take(9600).unwrap();
        drop(mixed);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(silent.len(), 19200);
        assert!(silent.iter().all(|&s| s == 0.));
        assert!(signal.iter().any(|s| s.unsigned_abs() > 1000));
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_review_cancel_during_one_frame_of_audio() {
        let dir = crate::video_project::tests::scratch("cancel-audio");
        let path = dir.join("source.mp4");
        video_trial_clip(&path, 30, 1);
        let levels = crate::retouch::project_levels(&path).unwrap();
        let timeline = Timeline::from_cuts(2 * SECOND, &[]).unwrap();
        let trial = ProjectTrial {
            portion: Some(0..SECOND / 40),
            trace: Some(dir.clone()),
            ..Default::default()
        };
        let frames = dir.join("frames.bgra");
        let result = render_portion(
            &path,
            &dir.join("out.mp4"),
            &timeline,
            &levels,
            0,
            &trial,
            || frames.metadata().is_ok_and(|f| f.len() > 0),
        );
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(result, Err("preview superseded".into()));
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_review_mute_only_nearby_samples_including_edge_taps() {
        let dir = crate::video_project::tests::scratch("mute-range");
        let path = dir.join("source.mp4");
        video_trial_clip(&path, 30, 1);
        let levels = crate::retouch::project_levels(&path).unwrap();
        let mut trial = ProjectTrial::default();
        trial
            .silence
            .extend((1..4094).map(|i| SECOND + i..SECOND + i + 1));
        trial.silence.extend([1041..1042, 0..210, 209..220]);
        let mut mix = trial.mix(&path, &levels, 104, 1000, 0).unwrap().unwrap();
        // The last kept sample starts before 1000 and touches [1041,1042).
        mix.length = 5;
        mix.add(0, 0, &[0, 100, 100, 100, 100, 0]);
        mix.add(1, 0, &[0; 6]);
        let pcm = mix.take(5).unwrap();
        drop(mix);
        // The last tick before a cut and the first tick of this window
        // share one output sample, even though their source times differ.
        let join = SECOND / 2 + 100;
        let cut = join..SECOND + 52_300;
        let edit = Timeline::from_cuts(2 * SECOND, &[cut]).unwrap();
        let peaks = |trial: &ProjectTrial| {
            trial
                .peaks(&path, &edit, &levels, join + 1..join + 100_000, || false)
                .unwrap()
        };
        let clear = peaks(&ProjectTrial::default());
        assert!(clear[0] > 0 && clear[1] > 0);
        trial.silence.clear();
        trial.silence.push(join - 1..join);
        let protected = peaks(&trial);
        assert_eq!(protected[0], 0);
        assert_eq!(protected[1..], clear[1..]);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(pcm, [0, 0, 50, 50, 100, 100, 50, 50, 0, 0]);
    }

    #[test]
    fn privacy_masks_cover_fractional_edges_and_only_intersecting_frames() {
        let trial = ProjectTrial {
            masks: vec![(99..100, [1.9, 0.9, 2.1, 1.1])],
            ..Default::default()
        };
        let white = vec![255; 32];
        for span in [0..99, 100..150] {
            assert_eq!(trial.picture(white.clone(), (4, 2), span).unwrap(), white);
        }
        let image = trial.picture(white, (4, 2), 50..100).unwrap();
        for &row in image.as_chunks::<16>().0 {
            assert_eq!(
                row,
                [255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255]
            );
        }
    }

    #[test]
    #[ignore = "requires a local privacy fixture and a new output directory"]
    fn project_privacy_trial() {
        let path = std::path::PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_REFERENCE").unwrap());
        let dir = std::path::PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_OUTPUT").unwrap());
        let mut levels = crate::retouch::project_levels(&path).unwrap();
        assert_eq!(levels.len(), 2);
        std::fs::create_dir(&dir).unwrap();
        let (edit, trial) = if let Ok(spans) = std::env::var("KEENSHOT_VIDEO_PROTECT") {
            let spans: Vec<[i64; 2]> = serde_json::from_str(&spans).unwrap();
            let masks = spans
                .into_iter()
                .map(|[a, b]| (a..b, [0., 0., 1920., 1080.]))
                .collect();
            (
                trial_edit(),
                ProjectTrial {
                    masks,
                    ..Default::default()
                },
            )
        } else {
            let edit =
                Timeline::from_cuts(6 * SECOND, &[SECOND..2 * SECOND, 4 * SECOND..5 * SECOND])
                    .unwrap();
            let gains: [u16; 2] =
                serde_json::from_str(&std::env::var("KEENSHOT_VIDEO_LEVELS").unwrap()).unwrap();
            for (track, gain) in levels.iter_mut().zip(gains) {
                track.percent = gain;
            }
            let trial = ProjectTrial {
                masks: vec![(
                    3 * SECOND + 100..3 * SECOND + 101,
                    [400.9, 224.7, 640., 360.],
                )],
                silence: std::iter::once(5 * SECOND / 2..7 * SECOND / 2).collect(),
                shifts: vec![(levels[0].stream, 40), (levels[1].stream, -40)],
                zoom: Some(([256, 136, 384, 224], (192, 112))),
                trace: Some(dir.clone()),
                ..Default::default()
            };
            (edit, trial)
        };
        println!("tracks {levels:?}");
        render_trial(&path, &dir.join("joined.mp4"), &edit, &levels, 0, &trial).unwrap();
    }

    fn trial_edit() -> Timeline {
        Timeline::from_cuts(
            30 * SECOND,
            &[5 * SECOND..7 * SECOND, 16 * SECOND..19 * SECOND],
        )
        .unwrap()
    }

    // Each image has its own binary number and a separate private stripe.
    // At variable rate the final picture before each cut lasts just 10 ms,
    // and a private picture spans the join until 20 ms after the boundary.
    fn numbered_clip(path: &Path, fps: i64, variable: bool) {
        let size = (192, 96);
        let mut writer = Writer::open(path, size, size, fps as u32, &[], SCREEN_BPP, true).unwrap();
        let stamp = |n: i64| {
            let mut at = n * SECOND / fps;
            if variable {
                if [5 * fps - 1, 16 * fps - 1].contains(&n) {
                    at = (n + 1) * SECOND / fps - 100_000;
                }
                if [7 * fps, 19 * fps].contains(&n) {
                    at += 200_000;
                }
            }
            at
        };
        let mut bgra = vec![0; (size.0 * size.1 * 4) as usize];
        for n in 0..30 * fps {
            let private = matches!(n / fps, 5..7 | 16..19);
            let code = n | (i64::from(private) << 11);
            write_number(&mut bgra, code);
            writer
                .video_for(&bgra, stamp(n), stamp(n + 1) - stamp(n))
                .unwrap();
        }
        writer.finish().unwrap();
    }

    fn write_number(bgra: &mut [u8], code: i64) {
        for (i, stripe) in bgra.as_chunks_mut::<64>().0.iter_mut().enumerate() {
            stripe.fill(if code & (1 << (i % 12)) == 0 { 16 } else { 240 });
        }
    }

    fn number(pixels: &[u8]) -> i64 {
        (0..12).fold(0, |code, bit| {
            let level = pixels[4 * (192 * 48 + bit * 16 + 8)];
            code | (i64::from(level > 128) << bit)
        })
    }

    fn speed(span: std::ops::Range<i64>, percent: u16) -> crate::timeline::Speed {
        crate::timeline::Speed {
            span,
            percent,
            muted: false,
            enter: 0,
            exit: 0,
        }
    }

    /// Reached and left little by little.
    fn eased(span: std::ops::Range<i64>, percent: u16, ramp: i64) -> crate::timeline::Speed {
        crate::timeline::Speed {
            enter: ramp,
            exit: ramp,
            ..speed(span, percent)
        }
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_each_speed_shows_the_picture_due_and_nothing_a_cut_removed() {
        let dir = crate::video_project::tests::scratch("speeds");
        let cuts = [5 * SECOND..7 * SECOND, 16 * SECOND..19 * SECOND];
        // The film of 23 s, then one of every speed, whose limits fall inside a picture.
        let odd = SECOND + SECOND / 77;
        let twice = vec![speed(8 * SECOND..12 * SECOND, 200)];
        let many = vec![
            speed(odd..odd + SECOND, 25),
            speed(4 * SECOND..8 * SECOND + 7, 1600),
            speed(8 * SECOND + 7..9 * SECOND, 133),
            speed(20 * SECOND..20 * SECOND + 40_000, 50),
            speed(21 * SECOND + 3..27 * SECOND, 1600),
        ];
        // One reached from the first picture, one a cut goes through, and a slower one.
        let ramps = vec![
            eased(0..4 * SECOND, 1600, 2 * SECOND),
            eased(odd + 5 * SECOND..14 * SECOND, 400, 3 * SECOND),
            eased(20 * SECOND..21 * SECOND, 25, SECOND / 3),
        ];
        for (fps, variable) in [(30, true), (60, false)] {
            let input = dir.join(format!("input-{fps}.mp4"));
            numbered_clip(&input, fps, variable);
            let mut dates = Vec::new();
            let mut source = Frames::decode(&input, Some(64), true).unwrap();
            while let Some((at, _)) = source.next_sample(i64::MIN).unwrap() {
                dates.push(at);
            }
            // The picture of the source that shows at each instant: the first one kept, before it.
            let due = |edit: &Timeline, at: i64| {
                let segment = edit.at(at).unwrap();
                let run = edit.run(segment);
                let source = segment.source_of(at);
                let first = dates.partition_point(|date| *date < run.start);
                (dates.partition_point(|date| *date <= source) - 1).max(first) as i64
            };
            for speeds in [&twice, &many, &ramps] {
                let edit = Timeline::new(30 * SECOND, &cuts, speeds).unwrap();
                let output = dir.join(format!("output-{fps}.mp4"));
                render_project(&input, &output, &edit, &[]).unwrap();
                let mut film = Frames::decode(&output, None, true).unwrap();
                let length = film.length(&output).unwrap();
                assert!(
                    (length - edit.duration()).abs() < 1000,
                    "{length} {}",
                    edit.duration()
                );
                let mut shown = Vec::new();
                while let Some((at, pixels)) = film.next_bgra(i64::MIN).unwrap() {
                    // The container rounds dates to its own units.
                    let at = (0..2000)
                        .map(|n| at - 1000 + n)
                        .find(|at| {
                            *at >= 0 && *at < edit.duration() && due(&edit, *at) == number(&pixels)
                        })
                        .unwrap_or_else(|| panic!("{} shows at {at}", number(&pixels)));
                    shown.push((at, number(&pixels)));
                }
                // None is missing: where the film is no faster, each one starts when it is due.
                for pair in shown.windows(2) {
                    let [(at, _), (next, _)] = pair else { panic!() };
                    let faster = edit.at(*at).unwrap().fast();
                    let most = if faster {
                        SECOND / fps + 2000
                    } else {
                        i64::MAX
                    };
                    assert!(next - at <= most, "{fps} {at} {next}");
                    // Never more of them than its rate.
                    let same = edit.at(*at).unwrap() == edit.at(*next).unwrap();
                    assert!(!faster || !same || next - at >= SECOND / fps - 2000);
                }
                let steady = |n: &&i64| {
                    let at = edit.output_at(**n);
                    // The first one of a passage already fills what comes before it.
                    at.is_some_and(|at| at > 0 && !edit.at(at).unwrap().fast())
                        && due(&edit, at.unwrap() - 1) != due(&edit, at.unwrap())
                };
                for date in dates.iter().filter(steady) {
                    let at = edit.output_at(*date).unwrap();
                    assert!(
                        shown.iter().any(|(start, _)| (start - at).abs() < 2000),
                        "{at}"
                    );
                }
                // A copied picture, and portions that start anywhere, show what the export does.
                let at = |time: i64| shown[shown.partition_point(|(at, _)| *at <= time) - 1].1;
                let still = |time| {
                    let trial = ProjectTrial::default();
                    let image = project_still(&input, &edit, trial, time, || false)
                        .unwrap()
                        .0;
                    let bgra: Vec<_> = image.into_raw();
                    number(&bgra)
                };
                // Slowed down, where a picture starts and just before.
                let slow = |date: &&i64| {
                    edit.output_at(**date)
                        .is_some_and(|at| !edit.at(at).unwrap().fast())
                };
                for date in dates
                    .iter()
                    .filter(|date| **date > odd)
                    .filter(slow)
                    .take(2)
                {
                    let start = edit.output_at(*date).unwrap();
                    for at in [start - 1, start] {
                        assert_eq!(still(at), due(&edit, at), "{fps} {at}");
                    }
                }
                let portion = dir.join("portion.mp4");
                let mut seed = 7;
                for _ in 0..4 {
                    seed = seed * 48_271 % 2_147_483_647;
                    let start = seed * 1000 % (edit.duration() - SECOND / 2);
                    assert_eq!(still(start), at(start + 10), "{fps} {start}");
                    let part = ProjectTrial {
                        portion: Some(start..start + SECOND / 5),
                        ..Default::default()
                    };
                    render_trial(&input, &portion, &edit, &[], 0, &part).unwrap();
                    let mut frames = Frames::decode(&portion, None, true).unwrap();
                    while let Some((time, pixels)) = frames.next_bgra(i64::MIN).unwrap() {
                        let (time, shown) = (start + time, number(&pixels));
                        assert!(
                            [at(time), at(time + 1000)].contains(&shown),
                            "{time} {shown}"
                        );
                    }
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_masked_secret_stays_out_of_a_faster_or_slower_passage() {
        let dir = crate::video_project::tests::scratch("speed-secret");
        let (path, film) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let size = (320, 180);
        let mut writer = Writer::open(&path, size, size, 30, &[], SCREEN_BPP * 8., true).unwrap();
        for n in 0..90 {
            let mut bgra = vec![200; 320 * 180 * 4];
            if (41..46).contains(&n) {
                for (i, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    if (80..240).contains(&(i % 320)) {
                        *pixel = [0, 0, 255, 255];
                    }
                }
            }
            let (at, until) = (boundary(n, 30), boundary(n + 1, 30));
            writer.video_for(&bgra, at, until - at).unwrap();
        }
        writer.finish().unwrap();
        // Just these five pictures: the ones beside them are left as they are.
        let secret = (
            boundary(41, 30) + 1..boundary(46, 30) - 1,
            [78., 0., 242., 180.],
        );
        let trial = |masked: bool| ProjectTrial {
            masks: Vec::from_iter(masked.then_some(secret.clone())),
            ..Default::default()
        };
        let red = |rgba: &[u8], [r, b]: [usize; 2]| {
            let pixels = rgba.as_chunks::<4>().0.iter();
            pixels
                .filter(|p| p[3] > 0 && p[r] > p[b].saturating_add(60))
                .count()
        };
        // A mask placed from the picture seen starts late in what it shows: it hides it whole all the same.
        let edit = Timeline::new(3 * SECOND, &[], &[speed(0..3 * SECOND, 400)]).unwrap();
        let mut hidden = 0;
        for step in 8..15 {
            let seen = boundary(step, 30) + SECOND / 40;
            let still = |trial| {
                project_still(&path, &edit, trial, seen, || false)
                    .unwrap()
                    .0
            };
            if red(still(trial(false)).as_raw(), [0, 2]) == 0 {
                continue;
            }
            hidden += 1;
            let span = edit.covered(&(seen..seen + SECOND / 5)).unwrap();
            let placed = || ProjectTrial {
                masks: vec![(span.clone(), secret.1)],
                ..Default::default()
            };
            assert_eq!(red(still(placed()).as_raw(), [0, 2]), 0);
            render_trial(&path, &film, &edit, &[], 0, &placed()).unwrap();
            let mut frames = Frames::decode(&film, None, true).unwrap();
            while let Some((at, pixels)) = frames.next_bgra(i64::MIN).unwrap() {
                let shows = (at - boundary(step, 30)).abs() < 2000;
                let pixels: Vec<_> = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2], 255])
                    .collect();
                assert!(!shows || red(&pixels, [2, 0]) == 0);
            }
        }
        assert!(hidden > 0);
        // The secret is also in the ramps.
        for (percent, ramp) in [(40, 0), (200, 0), (400, 0), (40, SECOND), (1600, SECOND)] {
            let speeds = [eased(SECOND / 2..SECOND * 5 / 2, percent, ramp)];
            let edit = Timeline::new(3 * SECOND, &[], &speeds).unwrap();
            let shown = edit.shown(&secret.0).unwrap();
            for masked in [false, true] {
                let mut found = 0;
                let count = |path: &Path| {
                    let mut red_ones = 0;
                    let mut frames = Frames::decode(path, None, true).unwrap();
                    while let Some((_, pixels)) = frames.next_bgra(i64::MIN).unwrap() {
                        let opaque: Vec<_> = pixels
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .flat_map(|p| [p[0], p[1], p[2], 255])
                            .collect();
                        red_ones += red(&opaque, [2, 0]);
                    }
                    red_ones
                };
                render_trial(&path, &film, &edit, &[], 0, &trial(masked)).unwrap();
                found += count(&film);
                for start in [
                    shown.start - SECOND / 90,
                    shown.start + 40_000,
                    shown.end - 5,
                ] {
                    let part = ProjectTrial {
                        preview: true,
                        preview_width: Some(160),
                        portion: Some(start..start + SECOND / 5),
                        ..trial(masked)
                    };
                    render_trial(&path, &film, &edit, &[], 0, &part).unwrap();
                    found += count(&film);
                    let still = project_still(&path, &edit, trial(masked), start, || false);
                    found += red(still.unwrap().0.as_raw(), [0, 2]);
                }
                let gif = dir.join("film.gif");
                let options = GifOptions {
                    fps: 30,
                    width: 160,
                    optimize: true,
                    quality: 90,
                };
                export_project(
                    &path,
                    &gif,
                    &edit,
                    &[],
                    &trial(masked),
                    Some(options),
                    || false,
                )
                .unwrap();
                let mut decoder = gif::DecodeOptions::new();
                decoder.set_color_output(gif::ColorOutput::RGBA);
                let mut decoder = decoder.read_info(File::open(&gif).unwrap()).unwrap();
                while let Some(frame) = decoder.read_next_frame().unwrap() {
                    found += red(&frame.buffer, [0, 2]);
                }
                assert_eq!(found > 1000, !masked, "{percent} {found}");
                assert!(!masked || found == 0, "{percent} {found}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_faster_passage_keeps_its_pitch_and_neither_a_silence_nor_a_cut_comes_back() {
        let dir = crate::video_project::tests::scratch("speed-sound");
        let (path, film) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let size = (320, 180);
        let mut writer = Writer::open(&path, size, size, 30, &[2], SCREEN_BPP, true).unwrap();
        // A voice, then in tenths of a second: a secret, and what the cut takes.
        let sound = |n: usize| {
            let hertz = match n / 4800 {
                26..30 => 3000.,
                36..44 => 2000.,
                _ => 440.,
            };
            let at = n as f64 / f64::from(RATE);
            (9000. * (at * hertz * std::f64::consts::TAU).sin()) as i16
        };
        // The writer waits for the track that is late: both go forward together.
        for n in 0..60 {
            for picture in 3 * n..3 * n + 3 {
                let (at, until) = (boundary(picture, 30), boundary(picture + 1, 30));
                writer
                    .video_for(&vec![90; 320 * 180 * 4], at, until - at)
                    .unwrap();
            }
            let samples = n as usize * 4800..(n as usize + 1) * 4800;
            let pcm: Vec<_> = samples.flat_map(|n| [sound(n); 2]).collect();
            writer.audio(0, &pcm, n * SECOND / 10).unwrap();
        }
        writer.finish().unwrap();
        let tenth = SECOND / 10;
        let trial = ProjectTrial {
            silence: Vec::from_iter(Some(26 * tenth..30 * tenth)),
            ..Default::default()
        };
        let levels = crate::retouch::project_levels(&path).unwrap();
        for (percent, muted, ramp) in [
            (50, false, 0),
            (150, false, 0),
            (200, false, 0),
            (1600, false, 0),
            (200, true, 0),
            // The secret and the cut are in the ramps.
            (50, false, 18 * tenth),
            (200, false, 18 * tenth),
        ] {
            let speeds = [crate::timeline::Speed {
                muted,
                ..eased(10 * tenth..50 * tenth, percent, ramp)
            }];
            let cut = 36 * tenth..44 * tenth;
            let edit = Timeline::new(6 * SECOND, std::slice::from_ref(&cut), &speeds).unwrap();
            render_trial(&path, &film, &edit, &levels, 0, &trial).unwrap();
            let mut mix = Mix::open(&film, 0, edit.duration()).unwrap().unwrap();
            let pcm = mix.take(usize::MAX).unwrap();
            let part = |from: i64, to: i64| {
                let at = |time| 2 * sample_at(edit.reached(time));
                &pcm[at(from)..at(to)]
            };
            let said = format!("{percent} {muted} {ramp}");
            assert!(tone_strength(part(0, 9 * tenth), 440.) > 1e7, "{said}");
            assert!(
                tone_strength(part(51 * tenth, 59 * tenth), 440.) > 1e7,
                "{said}"
            );
            for hertz in [3000., 2000.] {
                let strength = tone_strength(&pcm, hertz);
                assert!(strength < 1e5, "{said} {strength}");
            }
            let hushed = part(27 * tenth, 29 * tenth);
            // Shorter than a packet of AAC at the highest speed, it takes some of the noise of its neighbours.
            let quiet = hushed.iter().all(|n| n.unsigned_abs() < 40);
            assert!(quiet || percent > 200, "{said}");
            let voice = part(11 * tenth, 25 * tenth);
            if muted {
                assert!(voice.iter().all(|n| n.unsigned_abs() < 40), "{said}");
            } else {
                assert!(tone_strength(voice, 440.) > 1e7, "{said}");
            }
            // The wave under the ruler shows the same.
            let all = 0..edit.duration();
            let peaks = trial.peaks(&path, &edit, &levels, all, || false).unwrap();
            let slot = |time| (edit.reached(time) * 512 / edit.duration()) as usize;
            assert!(peaks[slot(5 * tenth)] > 50 && peaks[slot(55 * tenth)] > 50);
            assert_eq!(peaks[slot(20 * tenth)] > 50, !muted, "{said}");
            assert!(percent > 200 || peaks[slot(28 * tenth)] == 0, "{said}");
        }
        // One that lasts less than a sample leaves nothing to draw.
        let speeds = [speed(6 * SECOND - 1600..6 * SECOND, 1600)];
        let edit = Timeline::new(6 * SECOND, &[], &speeds).unwrap();
        trial
            .peaks(&path, &edit, &levels, 0..edit.duration(), || false)
            .unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The noise of one track goes down in the film, the other track stays, and what a silence or a cut takes away is
    /// not heard around it.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_voice_made_cleaner_keeps_its_words_and_gives_no_secret_back() {
        let dir = crate::video_project::tests::scratch("clean-film");
        let path = dir.join("source.mp4");
        let size = (320, 180);
        let mut writer = Writer::open(&path, size, size, 30, &[2, 2], SCREEN_BPP, true).unwrap();
        let mut seed = 1_u32;
        for n in 0..60_usize {
            for picture in 3 * n as i64..3 * n as i64 + 3 {
                let (at, until) = (boundary(picture, 30), boundary(picture + 1, 30));
                writer
                    .video_for(&vec![90; 320 * 180 * 4], at, until - at)
                    .unwrap();
            }
            // In tenths of a second: words, a secret, and what the cut takes, over a breath.
            let (hertz, loud) = match n {
                26..30 => (3000., 9000.),
                36..44 => (2000., 9000.),
                0..10 | 20..26 | 50.. => (440., 9000.),
                _ => (440., 0.),
            };
            let wave = |at: usize, hertz: f64| {
                let at = (n * 4800 + at) as f64 / f64::from(RATE);
                (at * hertz * std::f64::consts::TAU).sin()
            };
            let voice: Vec<_> = (0..4800)
                .flat_map(|at| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    let breath = (f64::from(seed >> 16) / 65_536. - 0.5) * 800.;
                    [(breath + loud * wave(at, hertz)) as i16; 2]
                })
                .collect();
            let other: Vec<_> = (0..4800)
                .flat_map(|at| [(300. * wave(at, 700.)) as i16; 2])
                .collect();
            let time = n as i64 * SECOND / 10;
            writer.audio(0, &voice, time).unwrap();
            writer.audio(1, &other, time).unwrap();
        }
        writer.finish().unwrap();
        let before = std::fs::read(&path).unwrap();
        // The file lists the last track written first.
        let streams = project_streams(&path).unwrap();
        let levels = |voice, other| {
            [(streams[1], voice), (streams[0], other)]
                .map(|(stream, percent)| TrackLevel { stream, percent })
        };
        let tenth = SECOND / 10;
        let trial = |cleans, portion| ProjectTrial {
            silence: Vec::from_iter(Some(26 * tenth..30 * tenth)),
            cleans,
            portion,
            ..Default::default()
        };
        let heard = trial(vec![], None);
        let measure = |levels: &[TrackLevel]| heard.measure(&path, levels, 6 * SECOND, || false);
        let clean = measure(&levels(100, 0)).unwrap().unwrap();
        assert!(clean.reduce && clean.valid(), "{clean:?}");
        assert!(!measure(&levels(0, 100)).unwrap().unwrap().reduce);
        assert!(heard
            .measure(&path, &levels(100, 0), 6 * SECOND, || true)
            .is_err());
        let clean = Clean {
            percent: 150,
            level: true,
            ..clean
        };
        let cleans = vec![(streams[1], clean.clone())];

        let cut = 36 * tenth..44 * tenth;
        let play = |edit: &Timeline, levels: &[TrackLevel], options: ProjectTrial| {
            let trace = dir.join("trace");
            std::fs::create_dir(&trace).unwrap();
            let film = trace.join("film.mp4");
            let options = ProjectTrial {
                trace: Some(trace.clone()),
                ..options
            };
            render_trial(&path, &film, edit, levels, 0, &options).unwrap();
            let bytes = std::fs::read(trace.join("mix.pcm")).unwrap();
            std::fs::remove_dir_all(trace).unwrap();
            let pcm = bytes.as_chunks::<2>().0.iter();
            pcm.map(|b| i16::from_le_bytes(*b)).collect::<Vec<_>>()
        };
        // With its noise, the voice only gets louder.
        let louder = Clean {
            reduce: false,
            ..clean.clone()
        };
        let plain = Timeline::new(6 * SECOND, &[], &[]).unwrap();
        let [old, new] = [vec![], vec![(streams[1], louder)]]
            .map(|cleans| play(&plain, &levels(100, 0), trial(cleans, None)));
        let mut pairs = old.iter().zip(&new);
        assert!(pairs.all(|(a, b)| (f64::from(*a) * 1.5 - f64::from(*b)).abs() <= 2.));
        for percent in [100, 200] {
            let speeds = [speed(46 * tenth..58 * tenth, percent)];
            let edit = Timeline::new(6 * SECOND, std::slice::from_ref(&cut), &speeds).unwrap();
            let part = |pcm: &[i16], from: i64, to: i64| {
                let at = |time| 2 * sample_at(edit.reached(time * tenth));
                pcm[at(from)..at(to)].to_vec()
            };
            let strength = |pcm: Vec<i16>| {
                let sum: f64 = pcm.iter().map(|n| f64::from(*n).powi(2)).sum();
                (sum / pcm.len() as f64).sqrt()
            };
            let old = play(&edit, &levels(100, 0), trial(vec![], None));
            let new = play(&edit, &levels(100, 0), trial(cleans.clone(), None));
            assert_eq!(old.len(), new.len());
            // Beside a word, in its pause, then beside the cut.
            for (from, to) in [(12, 19), (31, 35), (44, 46)] {
                let left = strength(part(&new, from, to)) / strength(part(&old, from, to));
                assert!(left < 0.3, "{percent} {from}: {left}");
            }
            // The words come out at the level asked.
            for (from, to) in [(1, 9), (21, 25), (52, 57)] {
                let tone = |pcm| tone_strength(&part(pcm, from, to), 440.);
                let gain = tone(&new) / tone(&old);
                assert!((1.4..1.6).contains(&gain), "{percent} {from}: {gain}");
            }
            for hertz in [3000., 2000.] {
                let strength = tone_strength(&new, hertz);
                assert!(strength < 1e5, "{percent} {hertz}: {strength}");
            }
            assert!(part(&new, 26, 30).iter().all(|n| *n == 0));
            // A portion can start anywhere: its sound is the one of the film, but for the decoder after a jump.
            for from in [7 * tenth, 2 * SECOND + 4321, 33 * tenth, 4 * SECOND] {
                let portion = Some(from..from + 5 * tenth);
                let part = play(&edit, &levels(100, 0), trial(cleans.clone(), portion));
                let first = 2 * sample_at(from);
                let far = part.iter().zip(&new[first..]);
                let far = far.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                assert!(
                    far <= 3 || percent > 100 && far <= 200,
                    "{percent} {from}: {far}"
                );
            }
            // The other track keeps what it had, and the wave under the ruler shows the noise gone.
            let both = play(&edit, &levels(100, 100), trial(cleans.clone(), None));
            let alone = play(&edit, &levels(0, 100), trial(cleans.clone(), None));
            let whole = both.iter().zip(&new).zip(&alone);
            let far = whole.map(|((both, a), b)| both.abs_diff(a + b)).max();
            // Played faster, the pieces chosen in the sum are others.
            assert!(percent > 100 || far <= Some(2), "{percent}: {far:?}");
            let peaks = |options: ProjectTrial| {
                let all = 0..edit.duration();
                let peaks = options.peaks(&path, &edit, &levels(100, 0), all, || false);
                let slot = |time| (edit.reached(time * tenth) * 512 / edit.duration()) as usize;
                let peaks = peaks.unwrap();
                [5, 15, 28].map(|time| peaks[slot(time)])
            };
            let ([_, breath, _], [word, quiet, secret]) = (
                peaks(trial(vec![], None)),
                peaks(trial(cleans.clone(), None)),
            );
            assert!(word > 80 && breath >= 2 && quiet < breath && secret == 0);
        }
        assert!(before == std::fs::read(&path).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_video_decodes_only_kept_frames_across_both_joins() {
        let dir = std::env::temp_dir().join(format!("video-joins-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for (fps, variable) in [(30, true), (30, false), (60, false)] {
            let input = dir.join(format!("input-{fps}-{variable}.mp4"));
            let output = dir.join(format!("output-{fps}-{variable}.mp4"));
            numbered_clip(&input, fps, variable);
            let mut source = Frames::decode(&input, None, true).unwrap();
            for join in [7, 19] {
                source.seek(join * SECOND).unwrap();
                let (at, _) = source.next_bgra(0).unwrap().unwrap();
                println!("{fps} fps, variable {variable}: seek {join}s landed at {at}");
                assert!(at < join * SECOND);
                let (at, pixels) = source.next_bgra(join * SECOND).unwrap().unwrap();
                assert_eq!(number(&pixels), join * fps);
                if variable {
                    assert!((at - join * SECOND - 200_000).abs() < 1000, "{at}");
                }
            }
            render_project(&input, &output, &trial_edit(), &[]).unwrap();
            let mut frames = Frames::decode(&output, None, true).unwrap();
            assert!(!has_sound(&output));
            let mut count = 0;
            for n in (0..5 * fps)
                .chain(7 * fps..16 * fps)
                .chain(19 * fps..30 * fps)
            {
                let (at, pixels) = frames.next_bgra(0).unwrap().unwrap();
                // A leaked private stripe sets bit 11 and fails this comparison.
                assert_eq!(number(&pixels), n, "{fps} fps at {at}");
                let expected = if variable && [5 * fps - 1, 14 * fps - 1].contains(&count) {
                    (count + 1) * SECOND / fps - 100_000
                } else {
                    count * SECOND / fps
                };
                assert!((at - expected).abs() < 1000, "{n} at {at} vs {expected}");
                count += 1;
            }
            assert!(frames.next().unwrap().is_none());
            let duration = frames.length(&output).unwrap();
            assert!((duration - 25 * SECOND).abs() <= SECOND / fps, "{duration}");
            println!("{count} frames, {duration} ticks");
            let gap = Timeline::from_cuts(
                30 * SECOND,
                &[
                    5 * SECOND..7 * SECOND + 210_000,
                    7 * SECOND + 220_000..19 * SECOND,
                ],
            )
            .unwrap();
            let empty = dir.join(format!("empty-{fps}-{variable}.mp4"));
            assert_eq!(
                render_project(&input, &empty, &gap, &[]).unwrap_err(),
                "no frame in a kept interval"
            );
            if variable {
                // Frame 149 spans 4.990 to 5.000 s. Keeping only its first
                // half must not expose pixels masked in its second half.
                let clip = Timeline::from_cuts(
                    30 * SECOND,
                    &[0..4 * SECOND, 5 * SECOND - 50_000..30 * SECOND],
                )
                .unwrap();
                let trial = ProjectTrial {
                    masks: vec![(5 * SECOND - 1..5 * SECOND, [0., 0., 192., 96.])],
                    ..Default::default()
                };
                let tail = dir.join("masked.mp4");
                render_trial(&input, &tail, &clip, &[], 0, &trial).unwrap();
                let mut masked = Frames::decode(&tail, None, true).unwrap();
                for n in 120..150 {
                    let (_, pixels) = masked.next_bgra(0).unwrap().unwrap();
                    assert_eq!(number(&pixels), if n == 149 { 0 } else { n });
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The file a recording leaves, in fragments and with a sound: Windows reads its pictures a little early, and the first
    /// one after a seek with the date of another.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_take_with_sound_shows_the_right_pictures_at_every_edge() {
        let dir = crate::video_project::tests::scratch("take-edges");
        for fps in [30, 60] {
            let slot = |n| boundary(n, fps);
            let (take, out) = (
                dir.join(format!("{fps}.mp4")),
                dir.join(format!("{fps}-out.mp4")),
            );
            let size = (192, 96);
            let mut writer = Writer::recording(&take, size, size, fps, &[1]).unwrap();
            let mut bgra = vec![0; 192 * 96 * 4];
            let total = 8 * i64::from(fps);
            for n in 0..total {
                write_number(&mut bgra, n);
                writer
                    .video_for(&bgra, slot(n), slot(n + 1) - slot(n))
                    .unwrap();
                writer
                    .audio(0, &vec![0; (RATE / fps) as usize], slot(n))
                    .unwrap();
            }
            writer.finish().unwrap();
            let levels = crate::retouch::project_levels(&take).unwrap();

            // One ends on the whole picture of the third second, one between two of them, and one with the film.
            let half = SECOND / 2;
            let cuts = [3 * half..6 * half, 8 * half..9 * half, 15 * half..16 * half];
            let edit = Timeline::from_cuts(8 * SECOND, &cuts).unwrap();
            let mask = 11 * half..12 * half;
            let film = |portion| ProjectTrial {
                masks: vec![(mask.clone(), [0., 0., 192., 96.])],
                portion,
                ..Default::default()
            };
            let kept: Vec<_> = (0..total)
                .filter(|n| !cuts.iter().any(|cut| cut.contains(&slot(*n))))
                .collect();
            let seen = |n: i64| if mask.contains(&slot(n)) { 0 } else { n };
            let whole: Vec<_> = kept.iter().map(|n| seen(*n)).collect();
            let shown = |portion| {
                let _ = std::fs::remove_file(&out);
                render_trial(&take, &out, &edit, &levels, 0, &film(portion)).unwrap();
                let mut frames = Frames::decode(&out, None, true).unwrap();
                let mut shown = Vec::new();
                while let Some((_, pixels)) = frames.next_bgra(i64::MIN).unwrap() {
                    shown.push(number(&pixels));
                }
                shown
            };
            assert_eq!(shown(None), whole, "{fps}");
            // A passage alone, as a note takes it, on each side of the first join.
            let step = fps as usize / 2;
            for part in [1..3, 3..4] {
                let film = part.start * half..part.end * half;
                let due = &whole[part.start as usize * step..part.end as usize * step];
                assert_eq!(shown(Some(film)), due, "{fps}");
            }
            // A picture copied just before a join, then on it: like a preview, it looks a little before its instant.
            for join in [3 * half, 5 * half] {
                let next = kept.partition_point(|n| edit.output_at(slot(*n)).unwrap() < join);
                for (at, due) in [(join - 1, kept[next - 1]), (join, kept[next])] {
                    let still = project_still(&take, &edit, film(None), at, || false);
                    assert_eq!(number(still.unwrap().0.as_raw()), due, "{fps} {at}");
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// One second of a red secret in the bottom right corner, masked with a
    /// margin, under a zoom on that corner that also crosses a cut.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_masked_secret_stays_out_of_every_zoomed_output() {
        let dir = crate::video_project::tests::scratch("zoomed-mask");
        let (path, movie) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let (size, fps) = ((320, 180), 30);
        let mut writer =
            Writer::open(&path, size, size, fps as u32, &[], SCREEN_BPP * 8., true).unwrap();
        for n in 0..4 * fps {
            let mut bgra = vec![200; 320 * 180 * 4];
            for (i, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (i % 320, i / 320);
                if (fps..2 * fps).contains(&n) && x >= 240 && y >= 120 {
                    *pixel = [0, 0, 255, 255];
                } else if x < 40 && y < 40 {
                    *pixel = [255, 0, 0, 255];
                }
            }
            let (at, until) = (n * SECOND / fps, (n + 1) * SECOND / fps);
            writer.video_for(&bgra, at, until - at).unwrap();
        }
        writer.finish().unwrap();
        // The film keeps 1.0 to 1.4 s and 1.6 to 2.0 s of the secret.
        let edit = Timeline::from_cuts(
            4 * SECOND,
            std::slice::from_ref(&(SECOND * 7 / 5..SECOND * 8 / 5)),
        )
        .unwrap();
        let trial = |masked: bool| ProjectTrial {
            masks: Vec::from_iter(masked.then_some((SECOND..2 * SECOND, [224., 104., 320., 180.]))),
            zooms: vec![crate::timeline::Zoom {
                span: SECOND / 2..5 * SECOND / 2,
                center: [320., 180.],
                factor: 2.,
                enter: SECOND,
                exit: SECOND / 2,
                smooth: true,
                follow: None,
                whole: false,
            }],
            ..Default::default()
        };
        // Any reddish pixel counts, even blended at the edge of the mask.
        let red = |pixels: &[u8], rgb: bool| {
            let count = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| {
                    let (r, b) = if rgb { (p[0], p[2]) } else { (p[2], p[0]) };
                    r > p[1].saturating_add(40) && r > b.saturating_add(40)
                })
                .count();
            count
        };
        let frames = |path: &Path, rgb: bool| -> Vec<(i64, usize, [u8; 3])> {
            if rgb {
                let mut options = gif::DecodeOptions::new();
                options.set_color_output(gif::ColorOutput::RGBA);
                let mut gif = options.read_info(File::open(path).unwrap()).unwrap();
                let (w, h) = (usize::from(gif.width()), usize::from(gif.height()));
                let mut screen = vec![0; w * h * 4];
                let (mut at, mut all) = (0, Vec::new());
                while let Some(frame) = gif.read_next_frame().unwrap() {
                    // Every frame stays, under the opaque pixels of the next.
                    assert_eq!(frame.dispose, gif::DisposalMethod::Keep);
                    assert_eq!(frame.buffer.len(), screen.len());
                    let pixels = screen.as_chunks_mut::<4>().0.iter_mut();
                    for (old, new) in pixels.zip(frame.buffer.as_chunks::<4>().0) {
                        if new[3] > 0 {
                            *old = *new;
                        }
                    }
                    let last = screen.as_chunks::<4>().0[(h - 2) * w + w - 2];
                    all.push((at, red(&screen, true), [last[0], last[1], last[2]]));
                    at += i64::from(frame.delay) * (SECOND / 100);
                }
                // The end of the animation, as a last entry.
                all.push((at, 0, [0; 3]));
                return all;
            }
            let mut reader = Frames::decode(path, None, true).unwrap();
            let mut all = Vec::new();
            while let Some((at, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
                let (w, h) = (reader.width as usize, reader.height as usize);
                let last = pixels.as_chunks::<4>().0[(h - 2) * w + w - 2];
                all.push((at, red(&pixels, false), [last[2], last[1], last[0]]));
            }
            all
        };
        let options = |optimize| GifOptions {
            fps: 15,
            width: 200,
            optimize,
            quality: 90,
        };
        let secret = SECOND..SECOND * 9 / 5;
        for (name, gif) in [
            ("film.mp4", None),
            ("plain.gif", Some(options(false))),
            ("light.gif", Some(options(true))),
        ] {
            let out = dir.join(name);
            for masked in [false, true] {
                export_project(&path, &out, &edit, &[], &trial(masked), gif, || false).unwrap();
                let mut shown = frames(&out, gif.is_some());
                if gif.is_some() {
                    let (end, ..) = shown.pop().unwrap();
                    assert_eq!(end, SECOND * 19 / 5, "{name}");
                }
                let hidden: Vec<_> = shown.iter().filter(|f| secret.contains(&f.0)).collect();
                assert!(hidden.len() >= 11, "{name} {}", hidden.len());
                // Without the mask the same check does see the secret.
                assert_eq!(hidden.iter().all(|f| f.1 > 100), !masked, "{name}");
                if masked {
                    assert!(shown.iter().all(|f| f.1 == 0), "{name} {shown:?}");
                    for (at, _, last) in &shown {
                        let black = last.iter().all(|&c| c < 24);
                        assert_eq!(black, secret.contains(at), "{name} at {at}: {last:?}");
                    }
                }
                std::fs::remove_file(&out).unwrap();
            }
        }
        // The magnified corner fills the frame: the blue one has left it.
        for zoomed in [true, false] {
            let mut options = trial(true);
            if !zoomed {
                options.zooms.clear();
            }
            let at = SECOND * 8 / 5;
            let (still, _) = project_still(&path, &edit, options, at, || false).unwrap();
            assert_eq!(still.dimensions(), size);
            assert_eq!(still.get_pixel(5, 5)[2] > 230, !zoomed);
            assert_eq!(still.get_pixel(318, 178).0, [0, 0, 0, 255]);
            assert_eq!(red(&still, true), 0);
        }
        // Portions of the preview, cut inside the ramp and at the mask's edge.
        for range in [
            SECOND * 9 / 10..SECOND * 11 / 10,
            SECOND..SECOND * 3 / 2,
            SECOND * 3 / 2..SECOND * 2,
        ] {
            let options = ProjectTrial {
                preview: true,
                preview_width: Some(160),
                portion: Some(range.clone()),
                ..trial(true)
            };
            render_trial(&path, &movie, &edit, &[], 0, &options).unwrap();
            let shown = frames(&movie, false);
            for (at, reds, last) in &shown {
                let at = at + range.start;
                assert_eq!(*reds, 0, "{at}");
                // Rounded stamps of a portion are at most one tick early.
                let black = secret.contains(&(at + 10));
                assert_eq!(last.iter().all(|&c| c < 24), black, "{at} {last:?}");
            }
            std::fs::remove_file(&movie).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Cropped across the mask, mirrored and turned: what is hidden or left out stays out, and each output is the
    /// picture shown at that instant.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_reframed_film_shows_neither_its_secret_nor_what_was_cropped() {
        use crate::video_project::reframe::Reframe;
        let dir = crate::video_project::tests::scratch("reframed");
        let (path, movie) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let (size, fps) = ((320, 180), 30);
        let mut writer =
            Writer::open(&path, size, size, fps as u32, &[], SCREEN_BPP * 8., true).unwrap();
        for n in 0..3 * fps {
            let mut bgra = vec![200; 320 * 180 * 4];
            for (i, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (i % 320, i / 320);
                if (fps..2 * fps).contains(&n) && (140..240).contains(&x) && (70..110).contains(&y)
                {
                    *pixel = [0, 0, 255, 255]; // Red, the secret, on both sides of the right edge.
                } else if !(96..226).contains(&x) || !(32..144).contains(&y) {
                    *pixel = [0, 255, 0, 255]; // Green, left out by the crop. Two pixels share a colour: not right against 224.
                } else if x < 130 && y < 60 {
                    *pixel = [255, 0, 0, 255]; // Blue, its top left corner.
                }
            }
            let (at, until) = (boundary(n, 30), boundary(n + 1, 30));
            writer.video_for(&bgra, at, until - at).unwrap();
        }
        writer.finish().unwrap();
        // The film keeps the first and the last tenths of the secret.
        let cut = SECOND * 11 / 10..SECOND * 19 / 10;
        let edit = Timeline::from_cuts(3 * SECOND, std::slice::from_ref(&cut)).unwrap();
        let reframe = |crop, turns| Reframe {
            crop: Some(crop),
            mirror: true,
            turns,
        };
        let trial = |masked: bool, zoomed: bool| ProjectTrial {
            masks: Vec::from_iter(masked.then_some((SECOND..2 * SECOND, [130., 64., 250., 120.]))),
            // Its target is outside: the frame stays against the edges of the crop.
            zooms: Vec::from_iter(zoomed.then_some(crate::timeline::Zoom {
                span: 0..3 * SECOND,
                center: [0., 0.],
                factor: 8.,
                enter: 0,
                exit: 0,
                smooth: false,
                follow: None,
                whole: false,
            })),
            reframe: reframe([96, 32, 224, 144], 1),
            ..Default::default()
        };
        // Pixels where one channel stands out, from red, green and blue.
        let strong = |rgb: &[[u8; 3]], n: usize| {
            let over = |p: &&[u8; 3]| {
                p[n] > p[(n + 1) % 3].saturating_add(60) && p[n] > p[(n + 2) % 3].saturating_add(60)
            };
            rgb.iter().filter(over).count()
        };
        type Picture = (i64, (u32, u32), Vec<[u8; 3]>);
        let film = |path: &Path| -> Vec<Picture> {
            let mut reader = Frames::decode(path, None, true).unwrap();
            let mut all = Vec::new();
            while let Some((at, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
                let rgb = pixels.as_chunks::<4>().0.iter().map(|p| [p[2], p[1], p[0]]);
                all.push((at, (reader.width, reader.height), rgb.collect()));
            }
            all
        };
        let still = |options: ProjectTrial, at| {
            let image = project_still(&path, &edit, options, at, || false)
                .unwrap()
                .0;
            let rgb: Vec<_> = image.pixels().map(|p| [p[0], p[1], p[2]]).collect();
            (image.dimensions(), rgb)
        };
        let secret = SECOND..SECOND * 12 / 10;
        for masked in [false, true] {
            export_project(
                &path,
                &movie,
                &edit,
                &[],
                &trial(masked, false),
                None,
                || false,
            )
            .unwrap();
            let shown = film(&movie);
            std::fs::remove_file(&movie).unwrap();
            assert_eq!(shown.len(), 66);
            for (at, size, rgb) in &shown {
                assert_eq!(*size, (112, 128));
                assert_eq!(strong(rgb, 1), 0, "{at}");
                let hidden = secret.contains(&(at + 10));
                assert_eq!(strong(rgb, 0) > 100, hidden && !masked, "{masked} {at}");
                // Mirrored, then turned clockwise: the top left corner is at the bottom right.
                let pixel = |x: usize, y: usize| rgb[y * 112 + x];
                assert!(pixel(106, 120)[2] > pixel(106, 120)[0].saturating_add(100));
                assert!(pixel(5, 5)[0] > 150 && pixel(106, 5)[0] > 150 && pixel(5, 120)[0] > 150);
                assert_eq!(
                    pixel(50, 5)[0] < 60 && pixel(50, 5)[1] < 60,
                    hidden && masked
                );
                // The picture shown at that instant, but for the compression.
                let (_, same) = still(trial(masked, false), at + 10);
                let gap = |(a, b): (&[u8; 3], &[u8; 3])| -> u64 {
                    (0..3).map(|n| u64::from(a[n].abs_diff(b[n]))).sum()
                };
                let gap: u64 = rgb.iter().zip(&same).map(gap).sum();
                assert!(gap / (3 * 112 * 128) < 8, "{at}: {gap}");
            }
        }
        // In the corner of the crop, enlarged: all blue, without a line of what is just outside.
        let (_, corner) = still(trial(true, true), 0);
        assert_eq!(strong(&corner, 2), corner.len());
        // The GIF, and portions of the preview that start inside a picture or at the mask's edge.
        let gif = dir.join("film.gif");
        let options = GifOptions {
            fps: 15,
            width: 80,
            optimize: true,
            quality: 90,
        };
        export_project(
            &path,
            &gif,
            &edit,
            &[],
            &trial(true, false),
            Some(options),
            || false,
        )
        .unwrap();
        let mut decoder = gif::DecodeOptions::new();
        decoder.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = decoder.read_info(File::open(&gif).unwrap()).unwrap();
        assert_eq!((decoder.width(), decoder.height()), (80, 91));
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            let pixels = frame.buffer.as_chunks::<4>().0.iter();
            let rgb: Vec<_> = pixels
                .filter(|p| p[3] > 0)
                .map(|p| [p[0], p[1], p[2]])
                .collect();
            assert_eq!([strong(&rgb, 0), strong(&rgb, 1)], [0, 0]);
        }
        for start in [SECOND, SECOND + SECOND / 45, SECOND * 11 / 10] {
            let options = ProjectTrial {
                preview: true,
                preview_width: Some(50),
                portion: Some(start..start + SECOND / 5),
                ..trial(true, false)
            };
            render_trial(&path, &movie, &edit, &[], 0, &options).unwrap();
            for (at, size, rgb) in film(&movie) {
                assert_eq!(size, (56, 64));
                assert_eq!([strong(&rgb, 0), strong(&rgb, 1)], [0, 0], "{start} {at}");
            }
            std::fs::remove_file(&movie).unwrap();
        }
        // The smallest part, odd sides, a long strip: files that open, at the size announced.
        for (crop, turns) in [
            ([0, 0, 96, 96], 0),
            ([1, 1, 98, 124], 1),
            ([0, 3, 320, 99], 3),
        ] {
            let framing = reframe(crop, turns);
            let whole = framing.film(size);
            for preview in [false, true] {
                let options = ProjectTrial {
                    preview,
                    preview_width: preview.then_some(1),
                    portion: Some(0..SECOND / 5),
                    reframe: framing.clone(),
                    ..Default::default()
                };
                render_trial(&path, &movie, &edit, &[], 0, &options).unwrap();
                let expected = if preview {
                    halved(whole)
                } else {
                    (whole.0 & !1, whole.1 & !1)
                };
                let shown = film(&movie);
                assert!(shown.len() == 6 && shown.iter().all(|f| f.1 == expected));
                std::fs::remove_file(&movie).unwrap();
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_smaller_and_slower_movie_keeps_its_clock_its_lines_and_its_mask() {
        use crate::retouch::Quality;
        use crate::video_project::delivery::{Movie, Rate, Size};
        let dir = crate::video_project::tests::scratch("smaller");
        let (path, out) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let size = (640, 360);
        let mut writer = Writer::open(&path, size, size, 30, &[2], SCREEN_BPP * 8., true).unwrap();
        for n in 0..90 {
            let mut bgra = vec![40; 640 * 360 * 4];
            for (i, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (i % 640, i / 640);
                *pixel = match (x, y) {
                    // The secret, for one second, up to the edge of the picture.
                    (400.., 201..) if (30..60).contains(&n) => [0, 0, 255, 255],
                    // A line of one pixel.
                    (100, _) => [255; 4],
                    // Only before the cut, then only after it.
                    (200..300, 40..140) if n < 66 => [255, 0, 0, 255],
                    (200..300, 40..140) if n >= 75 => [0, 255, 0, 255],
                    _ => continue,
                };
            }
            let (at, until) = (boundary(n, 30), boundary(n + 1, 30));
            writer.video_for(&bgra, at, until - at).unwrap();
            let beep: Vec<i16> = (0..3200)
                .map(|i| {
                    if (45..48).contains(&n) && i / 48 % 2 == 0 {
                        12_000
                    } else {
                        0
                    }
                })
                .collect();
            writer.audio_for(0, &beep, at, until - at).unwrap();
        }
        writer.finish().unwrap();
        let stream = project_streams(&path).unwrap()[0];
        let levels = [TrackLevel {
            stream,
            percent: 100,
        }];
        let cut = boundary(66, 30)..boundary(75, 30);
        let edit = Timeline::from_cuts(3 * SECOND, std::slice::from_ref(&cut)).unwrap();
        let film = |movie: Movie, steady: Option<u32>, masked: bool| {
            let trial = ProjectTrial {
                steady,
                masks: Vec::from_iter(
                    masked.then_some((SECOND..2 * SECOND, [399.5, 200.5, 640., 360.])),
                ),
                movie,
                ..Default::default()
            };
            export_project(&path, &out, &edit, &levels, &trial, None, || false).unwrap();
            let mut reader = Frames::decode(&out, None, true).unwrap();
            let mut all = Vec::new();
            while let Some((at, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
                all.push((at, pixels.as_chunks::<4>().0.to_vec()));
            }
            let length = reader.length(&out).unwrap();
            let mut mix = Mix::project(&out, 0, length, &[levels[0]])
                .unwrap()
                .unwrap();
            let sound = mix.take(usize::MAX).unwrap();
            let bytes = std::fs::metadata(&out).unwrap().len();
            std::fs::remove_file(&out).unwrap();
            ((reader.width, reader.height), all, length, sound, bytes)
        };
        let set = |size, fps| Movie {
            size,
            fps,
            ..Default::default()
        };
        // Pixels where one channel of BGR stands out.
        let strong = |bgr: &[[u8; 4]], n: usize| {
            let over = |p: &&[u8; 4]| {
                p[n] > p[(n + 1) % 3].saturating_add(60) && p[n] > p[(n + 2) % 3].saturating_add(60)
            };
            bgr.iter().filter(over).count()
        };
        let joined = boundary(66, 30);
        let low = Movie {
            rate: Rate::Quality(Quality::Low),
            ..set(Size::Percent(75), Some(15))
        };
        for (movie, steady, wanted, fps) in [
            (Movie::default(), None, (640, 360), 30),
            (set(Size::Percent(75), Some(12)), Some(80), (480, 270), 12),
            (low, Some(40), (480, 270), 15),
            (set(Size::Percent(25), Some(24)), None, (160, 90), 24),
            (set(Size::Source, Some(60)), Some(80), (640, 360), 30),
        ] {
            for masked in [false, true] {
                let (made, all, length, sound, _) = film(movie, steady, masked);
                assert_eq!(made, wanted, "{movie:?}");
                assert!((length - edit.duration()).abs() < SECOND / 100, "{length}");
                let count = edit.duration() * fps / SECOND + 1;
                assert!(
                    (count - 1..=count).contains(&(all.len() as i64)),
                    "{}",
                    all.len()
                );
                let mut red = 0;
                for (n, (at, pixels)) in all.iter().enumerate() {
                    assert!(
                        (at - boundary(n as i64, fps as u32)).abs() <= 10_000,
                        "{n} {at}"
                    );
                    red += strong(pixels, 2);
                    // The picture due then, and never one the cut removed.
                    let shown = [strong(pixels, 0) > 0, strong(pixels, 1) > 0];
                    assert_eq!(shown, [*at < joined, *at >= joined], "{at} {movie:?}");
                    let row = &pixels[..made.0 as usize];
                    let line = 100 * made.0 as usize / 640;
                    let bright = row[line - 1..=line + 1].iter().map(|p| p[1]).max();
                    assert!(bright > Some(70), "{bright:?} {movie:?}");
                    // A low quality leaves traces of its own around a line.
                    assert!(movie == low || row[line + 6][1].abs_diff(40) < 5);
                }
                assert_eq!(red > 0, !masked, "{movie:?}");
                let heard = |from: i64, to: i64| {
                    let span = sample_at(boundary(from, 30)) * 2..sample_at(boundary(to, 30)) * 2;
                    sound[span].iter().map(|s| i64::from(s.abs())).sum::<i64>()
                };
                assert!(heard(45, 48) > 100 * heard(20, 40).max(1), "{movie:?}");
            }
        }
        // A rate set by hand is the one written.
        let at = |kbps| {
            let rate = Rate::Kbps(kbps);
            let movie = Movie {
                rate,
                ..Default::default()
            };
            film(movie, None, true).4
        };
        assert!(at(100) < at(20_000));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Seven seconds that stand still, that scroll, or that do one then the other.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_the_weight_told_before_an_export_is_the_one_it_makes() {
        use crate::retouch::Quality;
        use crate::video_project::delivery::{Movie, Rate, Size};
        let dir = crate::video_project::tests::scratch("weight");
        let (path, out) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let size = (320, 180);
        // Lines of signs, of one shade each, on a page longer than the picture.
        let sign = |x: usize, y: usize| {
            let (column, line) = (x / 7, y / 14);
            let shade = ((column * 7919 + line * 104_729) * 2_654_435_761) >> 7;
            let ink = (shade >> (x % 7 + y % 14 / 2)) & 1 == 1 && y % 14 < 10;
            if ink {
                110 + (shade % 120) as u8
            } else {
                30
            }
        };
        let page: Vec<u8> = (0..320 * (180 + 210 * 3))
            .flat_map(|i| [sign(i % 320, i / 320); 4])
            .collect();
        let half = Movie {
            size: Size::Percent(50),
            rate: Rate::Quality(Quality::Low),
            fps: Some(15),
        };
        let mut told = Vec::new();
        // The pictures between which it scrolls.
        for (from, until) in [(210, 210), (105, 210), (0, 210)] {
            let mut writer = Writer::open(&path, size, size, 30, &[], 1., true).unwrap();
            for n in 0..210 {
                let top = (n.clamp(from, until) - from) as usize * 3 * 320 * 4;
                let (at, until) = (boundary(n, 30), boundary(n + 1, 30));
                let shown = &page[top..top + 320 * 180 * 4];
                writer.video_for(shown, at, until - at).unwrap();
            }
            writer.finish().unwrap();
            let edit = Timeline::from_cuts(7 * SECOND, &[]).unwrap();
            for movie in [Movie::default(), half] {
                let trial = || ProjectTrial {
                    movie,
                    steady: Some(movie.care()),
                    ..Default::default()
                };
                let said = spent(&path, &edit, trial(), movie.fps(30), || false).unwrap();
                export_project(&path, &out, &edit, &[], &trial(), None, || false).unwrap();
                let made = std::fs::metadata(&out).unwrap().len() * 8 / 7;
                std::fs::remove_file(&out).unwrap();
                println!("{from} {movie:?}: {said} b/s told, {made} made");
                let share = f64::from(said) / made as f64;
                assert!((0.75..1.3).contains(&share), "{share} {from} {movie:?}");
                told.push(said);
                let stopped = spent(&path, &edit, trial(), 30, || true);
                assert_eq!(stopped, Err(SUPERSEDED.into()));
            }
            std::fs::remove_file(&path).unwrap();
        }
        // What moves costs more, and a smaller, slower and rougher copy less.
        assert!(told[0] < told[2] && told[2] < told[4], "{told:?}");
        assert!(told.chunks(2).all(|pair| pair[1] < pair[0]), "{told:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// In each format, with each zoom, over the film itself blurred: neither what a mask hides nor what was cropped or
    /// cut shows, in the film or behind it.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_blurred_background_and_a_format_bring_no_secret_back() {
        use crate::video_project::backdrop::{Backdrop, Format};
        use crate::video_project::reframe::Reframe;
        let dir = crate::video_project::tests::scratch("surrounded");
        let (path, movie) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let (size, fps) = ((320, 180), 30);
        let cut = SECOND * 6 / 5..SECOND * 9 / 5;
        let mut writer =
            Writer::open(&path, size, size, fps as u32, &[], SCREEN_BPP * 8., true).unwrap();
        for n in 0..3 * fps {
            let (at, until) = (boundary(n, 30), boundary(n + 1, 30));
            let mut bgra = vec![200; 320 * 180 * 4];
            for (i, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (i % 320, i / 320);
                // Green: what was cropped, and all that is cut.
                if cut.contains(&at) || !(28..292).contains(&x) || !(14..166).contains(&y) {
                    *pixel = [0, 255, 0, 255];
                } else if (fps..2 * fps).contains(&n)
                    && (120..200).contains(&x)
                    && (50..130).contains(&y)
                {
                    *pixel = [0, 0, 255, 255]; // Red, the secret.
                }
            }
            writer.video_for(&bgra, at, until - at).unwrap();
        }
        writer.finish().unwrap();
        let edit = Timeline::from_cuts(3 * SECOND, std::slice::from_ref(&cut)).unwrap();
        let trial = |format, cover, whole, masked: bool| ProjectTrial {
            masks: Vec::from_iter(masked.then_some((SECOND..2 * SECOND, [110., 40., 210., 140.]))),
            zooms: vec![crate::timeline::Zoom {
                span: SECOND * 11 / 10..SECOND * 5 / 2,
                center: [120., 60.],
                factor: 1.6,
                enter: SECOND / 5,
                exit: SECOND / 5,
                smooth: true,
                follow: None,
                whole,
            }],
            reframe: Reframe {
                crop: Some([32, 18, 288, 162]),
                mirror: true,
                turns: 0,
            },
            backdrop: Some(Backdrop {
                format,
                cover,
                align: 4,
                padding: 90,
                radius: 30,
                opacity: 40,
                blur: 3,
                ..Default::default()
            }),
            ..Default::default()
        };
        // Pixels where red, then green, stands out, even faintly: a blur spreads it.
        let strong = |pixels: &[[u8; 3]]| {
            [0, 1].map(|n| {
                let over = |p: &&[u8; 3]| {
                    let others = p[(n + 1) % 3].max(p[(n + 2) % 3]);
                    p[n] > others.saturating_add(24)
                };
                pixels.iter().filter(over).count()
            })
        };
        let film = |path: &Path| {
            let mut reader = Frames::decode(path, None, true).unwrap();
            let mut all = Vec::new();
            while let Some((at, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
                let rgb = pixels.as_chunks::<4>().0.iter().map(|p| [p[2], p[1], p[0]]);
                all.push((at, (reader.width, reader.height), rgb.collect::<Vec<_>>()));
            }
            all
        };
        let secret = SECOND..SECOND * 7 / 5;
        for (format, cover, whole, expected) in [
            (Format::Tall, false, true, (144, 256)),
            (Format::Square, true, false, (144, 144)),
            (Format::Wide, false, false, (256, 144)),
            (Format::Tall, true, true, (144, 256)),
        ] {
            let name = format!("{format:?} {cover} {whole}");
            for masked in [false, true] {
                let options = trial(format, cover, whole, masked);
                export_project(&path, &movie, &edit, &[], &options, None, || false).unwrap();
                let shown = film(&movie);
                std::fs::remove_file(&movie).unwrap();
                assert_eq!(shown.len(), 72, "{name}");
                for (at, size, rgb) in &shown {
                    assert_eq!(*size, expected);
                    let [red, green] = strong(rgb);
                    assert_eq!(green, 0, "{name} {at}");
                    let hidden = secret.contains(&(at + 10));
                    assert_eq!(red > 60, hidden && !masked, "{name} {masked} {at}: {red}");
                    assert!(!masked || red == 0, "{name} {at}: {red}");
                }
            }
            // The picture shown while the ruler moves, the GIF, and portions that start inside a picture.
            for at in [SECOND, SECOND * 6 / 5 - 1, SECOND * 6 / 5, SECOND * 7 / 5] {
                let options = trial(format, cover, whole, true);
                let (still, _) = project_still(&path, &edit, options, at, || false).unwrap();
                assert_eq!(still.dimensions(), expected);
                let rgb: Vec<_> = still.pixels().map(|p| [p[0], p[1], p[2]]).collect();
                assert_eq!(strong(&rgb), [0, 0], "{name} {at}");
            }
            for start in [SECOND, SECOND + SECOND / 45, SECOND * 6 / 5] {
                let options = ProjectTrial {
                    preview: true,
                    preview_width: Some(50),
                    portion: Some(start..start + SECOND / 5),
                    ..trial(format, cover, whole, true)
                };
                render_trial(&path, &movie, &edit, &[], 0, &options).unwrap();
                for (at, size, rgb) in film(&movie) {
                    assert_eq!(size, halved(expected));
                    assert_eq!(strong(&rgb), [0, 0], "{name} {start} {at}");
                }
                std::fs::remove_file(&movie).unwrap();
            }
            let gif = dir.join("film.gif");
            let kind = GifOptions {
                fps: 15,
                width: 100,
                optimize: true,
                quality: 90,
            };
            let options = trial(format, cover, whole, true);
            export_project(&path, &gif, &edit, &[], &options, Some(kind), || false).unwrap();
            let mut decoder = gif::DecodeOptions::new();
            decoder.set_color_output(gif::ColorOutput::RGBA);
            let mut decoder = decoder.read_info(File::open(&gif).unwrap()).unwrap();
            let (w, h) = fitted_width(expected, 100);
            assert_eq!((decoder.width(), decoder.height()), (w as u16, h as u16));
            while let Some(frame) = decoder.read_next_frame().unwrap() {
                let pixels = frame.buffer.as_chunks::<4>().0.iter();
                let rgb = pixels.filter(|p| p[3] > 0).map(|p| [p[0], p[1], p[2]]);
                assert_eq!(strong(&rgb.collect::<Vec<_>>()), [0, 0], "{name}");
            }
            std::fs::remove_file(&gif).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A still picture lasting a second keeps a smooth zoom, on time.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_zoom_moves_over_a_picture_that_stays() {
        let dir = crate::video_project::tests::scratch("still-zoom");
        let (path, film) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let size = (320, 180);
        let mut writer = Writer::open(&path, size, size, 30, &[], SCREEN_BPP * 8., true).unwrap();
        let bgra: Vec<u8> = (0..180 * 320)
            .flat_map(|i| [if i % 320 < 160 { 220 } else { 30 }; 4])
            .collect();
        for n in 0..2 {
            writer.video_for(&bgra, n * SECOND, SECOND).unwrap();
        }
        writer.finish().unwrap();
        let edit = Timeline::from_cuts(2 * SECOND, &[]).unwrap();
        let trial = ProjectTrial {
            zooms: vec![crate::timeline::Zoom {
                span: 0..2 * SECOND,
                center: [0., 0.],
                factor: 2.,
                enter: SECOND / 2,
                exit: SECOND / 2,
                smooth: false,
                follow: None,
                whole: false,
            }],
            ..Default::default()
        };
        render_trial(&path, &film, &edit, &[], 0, &trial).unwrap();
        let mut reader = Frames::decode(&film, None, true).unwrap();
        let mut edges = Vec::new();
        while let Some((at, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
            let row = &pixels.as_chunks::<4>().0[320 * 90..320 * 91];
            edges.push((at, row.iter().filter(|p| p[0] > 125).count()));
        }
        assert_eq!(edges.len(), 60);
        for (n, (at, edge)) in (0..).zip(edges) {
            assert!((at - boundary(n, 30)).abs() <= 10, "{at}");
            // The bright half doubles in half a second, holds, then returns.
            let ramp = (at as f64 / 5e6).min((2e7 - at as f64) / 5e6).min(1.);
            let expected = 160. * 2_f64.powf(ramp);
            assert!((edge as f64 - expected).abs() <= 2., "{at}: {edge}");
        }
        drop(reader);

        // The same pictures under a frame that goes with the pointer, in the film and in one picture alone.
        use crate::video_project::gestures::{Event, Motion::Move, Shape::Arrow, NAME};
        let mut journal = File::create_new(dir.join(NAME)).unwrap();
        for (at, x) in [(0, 10), (SECOND, 310), (SECOND * 3 / 2, 309)] {
            let event = Event(at, Some((x, 90, Arrow, Move)));
            event.append(&mut journal).unwrap();
        }
        drop(journal);
        let trial = |portion| ProjectTrial {
            zooms: vec![crate::timeline::Zoom {
                span: 0..2 * SECOND,
                center: [80., 90.],
                factor: 2.,
                enter: 0,
                exit: 0,
                smooth: false,
                follow: Some(crate::timeline::Follow {
                    sensitivity: 0,
                    softness: 50,
                }),
                whole: false,
            }],
            portion,
            ..Default::default()
        };
        let film = dir.join("followed.mp4");
        render_trial(&path, &film, &edit, &[], 0, &trial(None)).unwrap();
        let bright = |row: &mut dyn Iterator<Item = u8>| row.filter(|p| *p > 125).count() as i64;
        let mut reader = Frames::decode(&film, None, true).unwrap();
        let mut edges = Vec::new();
        while let Some((_, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
            let row = &pixels.as_chunks::<4>().0[320 * 90..320 * 91];
            edges.push(bright(&mut row.iter().map(|p| p[0])));
        }
        assert_eq!(edges.len(), 60);
        assert!(edges[..15].iter().all(|edge| *edge >= 318), "{edges:?}");
        assert!(edges[46..].iter().all(|edge| *edge <= 2), "{edges:?}");
        assert!(edges[20..40].windows(2).any(|e| e[0] - e[1] > 5));
        assert!(
            edges
                .windows(2)
                .all(|e| (0..80).contains(&(e[0] - e[1] + 2))),
            "{edges:?}"
        );
        for n in [3, 25, 29, 33, 50] {
            let (image, _) =
                project_still(&path, &edit, trial(None), boundary(n, 30), || false).unwrap();
            let edge = bright(&mut (0..320).map(|x| image.get_pixel(x, 90)[0]));
            assert!(
                (edge - edges[n as usize]).abs() <= 2,
                "{n}: {edge} {edges:?}"
            );
        }
        drop(reader);
        // A picture that starts under the zoom and is asked for just after its end.
        let mut ended = trial(None);
        ended.zooms[0].span.end = SECOND * 151 / 100;
        ended.pointer = Some((crate::video_project::pointer::Pointer::new(1.), size));
        let at = SECOND * 152 / 100;
        let (image, _) = project_still(&path, &edit, ended, at, || false).unwrap();
        let edge = bright(&mut (0..320).map(|x| image.get_pixel(x, 10)[0]));
        assert!(edge <= 2, "{edge}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The pointer follows its journal over pictures that have none: where it was, under the masks, never in what is
    /// cut, and the same in a portion, a smaller preview and the whole film.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_pointer_is_drawn_again_from_its_journal() {
        use crate::video_project::gestures::{Button::Left, Event, Motion::*, Shape::Arrow, NAME};
        use crate::video_project::pointer::Pointer;
        let dir = crate::video_project::tests::scratch("pointer-film");
        let (path, film) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let size = (640, 360);
        let mut writer = Writer::open(&path, size, size, 30, &[], SCREEN_BPP * 8., true).unwrap();
        for n in 0..60 {
            let (from, to) = (boundary(n, 30), boundary(n + 1, 30));
            let grey = vec![120; 640 * 360 * 4];
            writer.video_for(&grey, from, to - from).unwrap();
        }
        writer.finish().unwrap();
        let mut journal = File::create_new(dir.join(NAME)).unwrap();
        let tenth = SECOND / 10;
        for event in [
            Event(0, Some((100, 100, Arrow, Move))),
            // In the passage that is cut.
            Event(3 * tenth, Some((300, 300, Arrow, Move))),
            Event(5 * tenth, Some((400, 100, Arrow, Move))),
            Event(10 * tenth, Some((400, 100, Arrow, Down(Left)))),
            Event(12 * tenth, Some((400, 100, Arrow, Up(Left)))),
            // Once its picture is on screen.
            Event(15 * tenth + SECOND / 100, None),
            Event(17 * tenth, Some((200, 250, Arrow, Move))),
        ] {
            event.append(&mut journal).unwrap();
        }
        drop(journal);
        let cut = 2 * tenth..4 * tenth;
        let edit = Timeline::from_cuts(2 * SECOND, std::slice::from_ref(&cut)).unwrap();
        let masked = 13 * tenth..14 * tenth;
        let traced = dir.join("traced");
        let trial = |portion, preview: bool| ProjectTrial {
            masks: Vec::from_iter((!preview).then_some((masked.clone(), [380., 80., 460., 160.]))),
            pointer: Some((Pointer::new(2.), size)),
            portion,
            preview,
            preview_width: preview.then_some(320),
            trace: Some(traced.clone()),
            ..Default::default()
        };
        // The box of what is not grey any more, on the film's own pixels, how much of it there is, and the picture
        // before its encoding.
        let seen = |options: &ProjectTrial| {
            let start = options.portion.as_ref().map_or(0, |portion| portion.start);
            std::fs::create_dir(&traced).unwrap();
            render_trial(&path, &film, &edit, &[], 0, options).unwrap();
            let exact = std::fs::read(traced.join("frames.bgra")).unwrap();
            std::fs::remove_dir_all(&traced).unwrap();
            let mut reader = Frames::decode(&film, None, true).unwrap();
            let (w, k) = (reader.width as usize, 640 / reader.width as usize);
            let mut exact = exact.chunks(w * reader.height as usize * 4);
            let mut all = Vec::new();
            while let Some((at, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
                let drawn = pixels.as_chunks::<4>().0.iter().enumerate();
                let drawn = drawn.filter(|(_, p)| p[1].abs_diff(120) > 40);
                let places: Vec<_> = drawn.map(|(n, _)| (n % w * k, n / w * k)).collect();
                let left = places.iter().map(|p| p.0).min();
                let top = places.iter().map(|p| p.1).min();
                let picture = exact.next().unwrap().to_vec();
                all.push((
                    start + at + 10,
                    left.zip(top),
                    places.len() * k * k,
                    picture,
                ));
            }
            assert!(exact.next().is_none());
            drop(reader);
            std::fs::remove_file(&film).unwrap();
            all
        };
        let whole = seen(&trial(None, false));
        assert_eq!(whole.len(), 54);
        let near = |found: Option<(usize, usize)>, (x, y): (usize, usize)| {
            found.is_some_and(|(left, top)| left.abs_diff(x) <= 4 && top.abs_diff(y) <= 4)
        };
        let (mut rest, mut held) = (0, 0);
        for (at, place, count, _) in &whole {
            let source = edit.source_at(*at).unwrap() / tenth;
            let ok = match source {
                0..=1 => near(*place, (100, 100)),
                // It is still where the removed passage left it.
                4 => near(*place, (300, 300)),
                5..=12 | 14 => near(*place, (400, 100)),
                15 if at % tenth < SECOND / 30 - 1000 => near(*place, (400, 100)),
                13 => *place == Some((380, 80)) && *count == 80 * 80,
                15..=16 => place.is_none(),
                _ => near(*place, (200, 250)),
            };
            assert!(ok, "{at} {source}: {place:?} {count}");
            match source {
                9 => rest = *count,
                11 => held = *count,
                _ => {}
            }
        }
        // Smaller while the button is held.
        assert!(held > rest / 2 && held < rest * 9 / 10, "{held} {rest}");
        // The last one starts inside the picture the pointer leaves in.
        for (start, late, end) in [(3, 1234, 6), (8, 1234, 12), (13, SECOND / 50, 15)] {
            let range = start * tenth + late..end * tenth;
            for (at, .., picture) in seen(&trial(Some(range), false)) {
                // The clock of a film counts by less than 0.1 ms.
                let same = whole
                    .iter()
                    .rev()
                    .find(|(date, ..)| *date <= at + 1000)
                    .unwrap();
                assert!(picture == same.3, "{at}: not the picture of {}", same.0);
            }
        }
        for (at, place, ..) in seen(&trial(Some(0..SECOND), true)) {
            let same = whole
                .iter()
                .rev()
                .find(|(date, ..)| *date <= at + 20)
                .unwrap();
            assert!(near(place, same.1.unwrap()), "{at}: {place:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Music and voices play over the take, on through its faster and muted passages, and never in a silence. All is
    /// limited once, at the end, and a portion of the film gives what the export has there.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_added_sounds_play_over_the_take_and_never_in_a_silence() {
        use crate::timeline::Speed;
        use crate::video_project::sounds::{tests as sounds, Clip};
        let dir = crate::video_project::tests::scratch("sounds-film");
        let path = dir.join("source.mp4");
        let size = (320, 180);
        // Sixty times a second: a whole number of turns in each part.
        let wave = |loud: f64| -> Vec<i16> {
            let turn = 60. * std::f64::consts::TAU / f64::from(RATE);
            let wave = (0..4 * RATE).map(|n| ((f64::from(n) * turn).sin() * loud) as i16);
            wave.flat_map(|n| [n; 2]).collect()
        };
        let record = |tracks: &[u32]| {
            let mut writer = Writer::open(&path, size, size, 30, tracks, SCREEN_BPP, true).unwrap();
            // Side by side: Windows holds back a track that gets far ahead of the other.
            for (n, part) in (0..).zip(wave(20_000.).chunks(9600)) {
                if !tracks.is_empty() {
                    writer.audio(0, part, n * SECOND / 10).unwrap();
                }
                for n in 3 * n..3 * n + 3 {
                    let (from, to) = (boundary(n, 30), boundary(n + 1, 30));
                    let picture = vec![90; 320 * 180 * 4];
                    writer.video_for(&picture, from, to - from).unwrap();
                }
            }
            writer.finish().unwrap();
        };
        let edit = |speeds: &[Speed]| Timeline::new(4 * SECOND, &[], speeds).unwrap();
        // What the film is given to encode, and how many sounds it has.
        let play = |edit: &Timeline, levels: &[TrackLevel], options: ProjectTrial| {
            let trace = dir.join("trace");
            std::fs::create_dir(&trace).unwrap();
            let film = trace.join("film.mp4");
            let options = ProjectTrial {
                trace: Some(trace.clone()),
                ..options
            };
            render_trial(&path, &film, edit, levels, 0, &options).unwrap();
            let bytes = std::fs::read(trace.join("mix.pcm")).unwrap();
            let pcm = bytes.as_chunks::<2>().0.iter();
            let pcm: Vec<_> = pcm.map(|b| i16::from_le_bytes(*b)).collect();
            let sounds = project_streams(&film).unwrap().len();
            std::fs::remove_dir_all(trace).unwrap();
            (pcm, sounds)
        };
        let loudest = |pcm: &[i16], tenths: std::ops::Range<usize>| {
            let part = &pcm[tenths.start * 9600..tenths.end * 9600];
            part.iter().map(|n| n.unsigned_abs()).max().unwrap()
        };
        record(&[2]);
        let levels = |percent| {
            let stream = project_streams(&path).unwrap()[0];
            [TrackLevel { stream, percent }]
        };

        // Twice as loud, the take alone would be cut off at the top: with its opposite, it is itself again.
        let opposite: Vec<_> = wave(20_000.).iter().map(|n| -n).collect();
        let options = |clip: &Clip| ProjectTrial {
            sounds: vec![clip.clone()],
            ..Default::default()
        };
        let clip = sounds::lay(&dir, 0, &opposite);
        let (pcm, _) = play(&edit(&[]), &levels(200), options(&clip));
        assert!((19_000..21_000).contains(&loudest(&pcm, 5..35)));
        let (pcm, _) = play(&edit(&[]), &levels(200), ProjectTrial::default());
        assert!(loudest(&pcm, 5..35) >= 32_767);

        // From one to two seconds, four times as fast without its sound; then a silence.
        let fast = Speed {
            span: SECOND..2 * SECOND,
            percent: 400,
            muted: true,
            enter: 0,
            exit: 0,
        };
        let edit = edit(&[fast]);
        let music = sounds::lay(&dir, SECOND / 2, &sounds::flat(3 * SECOND, [3000; 2]));
        let options = |portion| ProjectTrial {
            sounds: vec![music.clone()],
            silence: Vec::from_iter(Some(25 * SECOND / 10..30 * SECOND / 10)),
            portion,
            ..Default::default()
        };
        let (whole, count) = play(&edit, &levels(0), options(None));
        assert_eq!(count, 1);
        let first = sample_at(SECOND / 2) * 2;
        assert!(whole[..first].iter().all(|n| *n == 0));
        assert!(whole[first..].starts_with(&[3000; 9]));
        // The silence shows from 1.75 to 2.25 s.
        let quiet = 175 * 960..225 * 960;
        let (before, after) = (&whole[first..quiet.start], &whole[quiet.end..]);
        assert!(before.iter().chain(after).all(|n| *n == 3000));
        assert!(whole[quiet].iter().all(|n| *n == 0));
        for from in [0, SECOND * 9 / 10, 2 * SECOND + 4321] {
            let (part, _) = play(&edit, &levels(0), options(Some(from..from + SECOND)));
            let first = 2 * sample_at(from);
            assert!(part == whole[first..first + part.len()], "{from}");
        }

        // A voice whose noise goes down is read around each instant. What a silence hides is heard nowhere, even in a
        // portion that starts just after it.
        let secret = |n: usize| (125 * 480..175 * 480).contains(&n);
        let hidden: Vec<_> = (0..3 * RATE as usize)
            .flat_map(|n| {
                [if secret(n) {
                    [9000, -9000][n / 8 % 2]
                } else {
                    0
                }; 2]
            })
            .collect();
        let clean = Clean {
            noise: vec![600; 93],
            reduce: true,
            percent: 100,
            level: false,
        };
        assert!(clean.valid());
        let hidden = Clip {
            clean: Some(clean),
            ..sounds::lay(&dir, SECOND / 2, &hidden)
        };
        for from in [0, SECOND * 9 / 4] {
            let options = ProjectTrial {
                sounds: vec![hidden.clone()],
                ..options(Some(from..from + SECOND))
            };
            let (pcm, _) = play(&edit, &levels(0), options);
            assert!(pcm.iter().all(|n| *n == 0), "{from}");
        }

        // It is the only sound of the film, and a film without its picture's sound can be a GIF or a still.
        record(&[]);
        let (alone, count) = play(&edit, &[], options(None));
        assert!(count == 1 && alone == whole);
        let gif = dir.join("film.gif");
        let shape = GifOptions {
            fps: 5,
            width: 64,
            optimize: false,
            quality: 50,
        };
        export_project(&path, &gif, &edit, &[], &options(None), Some(shape), || {
            false
        })
        .unwrap();
        project_still(&path, &edit, options(None), SECOND, || false).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Its sound is heard once for each click the film keeps, on time, over the other sounds or alone, and in a
    /// portion as in the whole. Never in a silence, nor when it is off.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_click_is_heard_where_it_was_made_and_never_in_a_silence() {
        use crate::video_project::gestures::{Button::Left, Event, Motion::*, Shape::Arrow, NAME};
        use crate::video_project::pointer::Pointer;
        let dir = crate::video_project::tests::scratch("pointer-clicks");
        let (path, film) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let size = (320, 180);
        let tenth = SECOND / 10;
        let record = |tracks: &[u32]| {
            let mut writer =
                Writer::open(&path, size, size, 30, tracks, SCREEN_BPP * 8., true).unwrap();
            for n in 0..90 {
                let (from, to) = (boundary(n, 30), boundary(n + 1, 30));
                writer
                    .video_for(&vec![90; 320 * 180 * 4], from, to - from)
                    .unwrap();
            }
            for n in 0..if tracks.is_empty() { 0 } else { 30 } {
                writer.audio(0, &vec![0; 9600], n * tenth).unwrap();
            }
            writer.finish().unwrap();
        };
        let mut journal = File::create_new(dir.join(NAME)).unwrap();
        // Heard, removed, silenced, heard, heard, masked.
        for at in [5, 11, 17, 22, 26, 28] {
            for (late, motion) in [(0, Down(Left)), (1, Up(Left)), (1, Click(Left))] {
                let event = Event(at * tenth + late * tenth / 2, Some((9, 9, Arrow, motion)));
                event.append(&mut journal).unwrap();
            }
        }
        drop(journal);
        let cut = 10 * tenth..12 * tenth;
        let edit = Timeline::from_cuts(3 * SECOND, std::slice::from_ref(&cut)).unwrap();
        let trial = |click: bool, portion| ProjectTrial {
            silence: Vec::from_iter(Some(16 * tenth..18 * tenth)),
            masks: vec![(28 * tenth..29 * tenth, [0., 0., 40., 40.])],
            pointer: Some((
                Pointer {
                    look: serde_json::from_value(serde_json::json!({ "click": click })).unwrap(),
                    ..Pointer::new(1.)
                },
                size,
            )),
            portion,
            ..Default::default()
        };
        // The tenths of a second at which a sound starts, on the clock of the whole film.
        let heard = |levels: &[TrackLevel], options: &ProjectTrial| {
            let start = options.portion.as_ref().map_or(0, |portion| portion.start);
            render_trial(&path, &film, &edit, levels, 0, options).unwrap();
            let streams = project_streams(&film).unwrap().len();
            let mut found = Vec::new();
            if streams > 0 {
                let mut mix = Mix::open(&film, 0, edit.duration()).unwrap().unwrap();
                let pcm = mix.take(usize::MAX).unwrap();
                let (mut last, pairs) = (None, pcm.as_chunks::<2>().0);
                for (n, pair) in pairs.iter().enumerate() {
                    if pair[0].unsigned_abs() > 1000 {
                        if last.is_none_or(|last| n - last > 4800) {
                            found.push((n as f64 / 4800. + start as f64 / tenth as f64) * 10.);
                        }
                        last = Some(n);
                    }
                }
            }
            std::fs::remove_file(&film).unwrap();
            (
                streams,
                found
                    .into_iter()
                    .map(|at| at.round() / 10.)
                    .collect::<Vec<_>>(),
            )
        };
        for tracks in [&[][..], &[2]] {
            record(tracks);
            let levels = crate::retouch::project_levels(&path).unwrap();
            assert_eq!(levels.len(), tracks.len());
            assert_eq!(heard(&levels, &trial(true, None)), (1, vec![5., 20., 24.]));
            assert_eq!(heard(&levels, &trial(false, None)), (tracks.len(), vec![]));
            let portion = 19 * tenth..23 * tenth;
            assert_eq!(heard(&levels, &trial(true, Some(portion))), (1, vec![20.]));
            // The film of a take whose pointer was filmed.
            let filmed = ProjectTrial {
                pointer: None,
                ..trial(true, None)
            };
            assert_eq!(heard(&levels, &filmed), (tracks.len(), vec![]));
            std::fs::remove_file(&path).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A drawing comes and goes while one picture stays: under the masks and the zoom, once, and on time.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_drawing_shows_on_time_under_the_masks_and_the_zoom() {
        use crate::video_project::drawings;
        let dir = crate::video_project::tests::scratch("drawn-film");
        let (path, film) = (dir.join("source.mp4"), dir.join("film.mp4"));
        let size = (320, 180);
        let mut writer = Writer::open(&path, size, size, 30, &[], SCREEN_BPP * 8., true).unwrap();
        for n in 0..2 {
            writer
                .video_for(&vec![200; 320 * 180 * 4], n * SECOND, SECOND)
                .unwrap();
        }
        writer.finish().unwrap();
        // Half transparent, over the edge of the mask.
        let picture = drawings::tests::lay(&dir, "image", [100, 40, 100, 60], [255, 0, 0, 128]);
        let span = SECOND / 5..SECOND * 4 / 5;
        let edit = Timeline::from_cuts(2 * SECOND, &[]).unwrap();
        for zoomed in [false, true] {
            let trial = || ProjectTrial {
                masks: vec![(0..2 * SECOND, [0., 0., 160., 180.])],
                zooms: Vec::from_iter(zoomed.then_some(crate::timeline::Zoom {
                    span: 0..2 * SECOND,
                    center: [160., 90.],
                    factor: 2.,
                    enter: 0,
                    exit: 0,
                    smooth: false,
                    follow: None,
                    whole: false,
                })),
                drawings: vec![drawings::Drawing {
                    span: span.clone(),
                    picture: picture.clone(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            render_trial(&path, &film, &edit, &[], 0, &trial()).unwrap();
            let mut reader = Frames::decode(&film, None, true).unwrap();
            // On the mask, on the picture, and beside the drawing once enlarged.
            let points = if zoomed {
                [(60, 60), (220, 60), (30, 60)]
            } else {
                [(120, 60), (180, 60), (90, 60)]
            };
            let mut count = 0;
            while let Some((at, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
                let [mask, picture, beside] = points.map(|(x, y)| {
                    let [b, _, r, _] = pixels.as_chunks::<4>().0[y * 320 + x];
                    (r, b)
                });
                let near = |(r, b): (u8, u8), red: u8, blue: u8| {
                    r.abs_diff(red) < 14 && b.abs_diff(blue) < 14
                };
                let drawn = span.contains(&(at + 10));
                let ok = if drawn {
                    near(mask, 0, 0) && near(picture, 228, 100)
                } else {
                    near(mask, 0, 0) && near(picture, 200, 200)
                };
                assert!(
                    ok && near(beside, 0, 0),
                    "{zoomed} {at}: {mask:?} {picture:?} {beside:?}"
                );
                count += 1;
            }
            assert!(count > 30, "{count}");
            std::fs::remove_file(&film).unwrap();
            // The ruler shows the same as the film.
            for at in [span.start - 1, span.start, span.end - 1, span.end] {
                let (still, _) = project_still(&path, &edit, trial(), at, || false).unwrap();
                let (x, y) = points[1];
                let red = still.get_pixel(x as u32, y as u32)[2] < 150;
                assert_eq!(red, span.contains(&at), "{at}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A loupe or a mosaic reaches a masked secret from outside its mask. Neither may carry it out, wherever it leaves.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_no_loupe_or_mosaic_brings_a_masked_secret_back() {
        use crate::video_project::drawings;
        let dir = crate::video_project::tests::scratch("acting-drawings");
        let path = dir.join("source.mp4");
        let size = (320, 180);
        let mut writer = Writer::open(&path, size, size, 30, &[], SCREEN_BPP * 8., true).unwrap();
        for n in 0..2 {
            let mut bgra = vec![200; 320 * 180 * 4];
            for (i, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if (100..140).contains(&(i % 320)) && (60..120).contains(&(i / 320)) {
                    *pixel = [0, 0, 255, 255];
                }
            }
            writer.video_for(&bgra, n * SECOND, SECOND).unwrap();
        }
        writer.finish().unwrap();
        let area = |kind: &str, value: u32, [x1, y1, x2, y2]: [i32; 4]| {
            let item = serde_json::json!({"kind": kind, "value": value, "x1": x1, "y1": y1, "x2": x2, "y2": y2});
            drawings::tests::act(&dir, item)
        };
        // The disc and the first blocks go past the left edge of the mask.
        let loupe = area("zoom", 2, [80, 20, 220, 160]);
        let mosaic = area("mask", 10, [80, 50, 180, 130]);
        let edit =
            Timeline::from_cuts(2 * SECOND, std::slice::from_ref(&(SECOND / 2..SECOND))).unwrap();
        // Just outside the mask, at its left.
        let red = |pixels: &[u8], width: usize, k: usize, rgb: bool| {
            let place = |(x, y): (usize, usize)| pixels.as_chunks::<4>().0[y / k * width + x / k];
            let all = (82..90)
                .step_by(2)
                .flat_map(|x| (70..110).step_by(2).map(move |y| (x, y)));
            all.map(place)
                .map(|p| p[if rgb { 0 } else { 2 }].saturating_sub(p[1]))
                .max()
                .unwrap()
        };
        for picture in [&loupe, &mosaic] {
            for masked in [false, true] {
                let trial = || ProjectTrial {
                    masks: Vec::from_iter(
                        masked.then_some((0..2 * SECOND, [90., 50., 150., 130.])),
                    ),
                    drawings: vec![drawings::Drawing {
                        span: 0..2 * SECOND,
                        picture: picture.clone(),
                        ..Default::default()
                    }],
                    ..Default::default()
                };
                let mut seen = Vec::new();
                for at in [0, SECOND / 2, SECOND] {
                    let (still, _) = project_still(&path, &edit, trial(), at, || false).unwrap();
                    seen.push(red(still.as_raw(), 320, 1, true));
                }
                for preview in [false, true] {
                    let film = dir.join("film.mp4");
                    let options = ProjectTrial {
                        preview,
                        portion: Some(SECOND / 5..SECOND * 4 / 5),
                        ..trial()
                    };
                    render_trial(&path, &film, &edit, &[], 0, &options).unwrap();
                    let mut reader = Frames::decode(&film, None, true).unwrap();
                    let k = if preview { 2 } else { 1 };
                    while let Some((_, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
                        seen.push(red(&pixels, 320 / k, k, false));
                    }
                    std::fs::remove_file(&film).unwrap();
                }
                let film = dir.join("film.gif");
                let options = GifOptions {
                    fps: 15,
                    width: 320,
                    optimize: true,
                    quality: 90,
                };
                export_project(&path, &film, &edit, &[], &trial(), Some(options), || false)
                    .unwrap();
                let mut options = gif::DecodeOptions::new();
                options.set_color_output(gif::ColorOutput::RGBA);
                let mut gif = options.read_info(File::open(&film).unwrap()).unwrap();
                let first = gif.read_next_frame().unwrap().unwrap();
                seen.push(red(&first.buffer, 320, 1, true));
                std::fs::remove_file(&film).unwrap();
                assert!(seen.len() > 6, "{seen:?}");
                // Without the mask, the same places do show it.
                assert!(
                    seen.iter().all(|&red| (red > 20) != masked),
                    "{masked} {seen:?}"
                );
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A veil comes little by little over a picture that stays, cut in its middle, and a portion shows what the film does.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_drawing_fades_over_a_picture_that_stays() {
        use crate::video_project::drawings;
        let dir = crate::video_project::tests::scratch("fading-drawings");
        let path = dir.join("source.mp4");
        let size = (320, 180);
        let mut writer = Writer::open(&path, size, size, 30, &[], SCREEN_BPP * 8., true).unwrap();
        for n in 0..4 {
            writer
                .video_for(&vec![200; 320 * 180 * 4], n * SECOND / 2, SECOND / 2)
                .unwrap();
        }
        writer.finish().unwrap();
        let item =
            serde_json::json!({"kind": "spot", "value": 100, "x1": 0, "y1": 0, "x2": 60, "y2": 60});
        let veil = drawings::Drawing {
            span: SECOND / 2..2 * SECOND,
            picture: drawings::tests::act(&dir, item),
            enter: SECOND,
            exit: SECOND / 4,
        };
        let solid = drawings::Drawing {
            picture: drawings::tests::lay(&dir, "rect", [100, 100, 60, 60], [255, 0, 0, 255]),
            ..veil.clone()
        };
        // The cut takes 0.9 to 1.1 s of the source away.
        let cut = SECOND * 9 / 10..SECOND * 11 / 10;
        let edit = Timeline::from_cuts(2 * SECOND, std::slice::from_ref(&cut)).unwrap();
        let film = |portion: Option<std::ops::Range<i64>>| {
            let from = portion.as_ref().map_or(0, |portion| portion.start);
            let trial = ProjectTrial {
                drawings: vec![veil.clone(), solid.clone()],
                portion,
                ..Default::default()
            };
            let out = dir.join("film.mp4");
            render_trial(&path, &out, &edit, &[], 0, &trial).unwrap();
            let mut reader = Frames::decode(&out, None, true).unwrap();
            let mut all = Vec::new();
            while let Some((at, pixels)) = reader.next_bgra(i64::MIN).unwrap() {
                let [lit, dark, solid] = [(30, 30), (250, 90), (130, 130)]
                    .map(|(x, y)| pixels.as_chunks::<4>().0[y * 320 + x]);
                all.push((from + at, [lit[1], dark[1], solid[1], solid[2]]));
            }
            std::fs::remove_file(&out).unwrap();
            all
        };
        let whole = film(None);
        assert!(whole.len() >= 40, "{}", whole.len());
        for (at, [lit, dark, green, red]) in &whole {
            // The file rounds its times.
            let source = edit.source_at(at + 1000).unwrap();
            let share = f64::from(veil.share(source)) / 255.;
            // One picture can lag its instant by a thirtieth of a second.
            let near = |value: u8, wanted: f64| (f64::from(value) - wanted).abs() < 20.;
            assert!(near(*lit, 200.), "{at}: {lit}");
            assert!(near(*dark, 200. * (1. - share)), "{at}: {dark} {share}");
            assert!(
                near(*green, 200. * (1. - share) * (1. - share)),
                "{at}: {green} {share}"
            );
            assert!(
                near(*red, 200. * (1. - share) * (1. - share) + 255. * share),
                "{at}: {red}"
            );
        }
        for (at, colours) in film(Some(SECOND * 7 / 10..SECOND * 13 / 10)) {
            let same = whole.iter().rfind(|(t, _)| *t <= at + 1000).unwrap();
            for (one, other) in colours.iter().zip(same.1) {
                assert!(one.abs_diff(other) < 14, "{at}: {colours:?} {same:?}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The Studio waits for a still: a new request must be able to stop it between two drawings.
    #[test]
    fn a_picture_with_many_drawings_stops_between_two_of_them() {
        use crate::video_project::drawings;
        let dir = crate::video_project::tests::scratch("many-drawings");
        let film = crate::video_project::tests::fixture(&dir);
        let picture = drawings::tests::lay(&dir, "rect", [0, 0, 9, 9], [255, 0, 0, 255]);
        let one = drawings::Drawing {
            span: 0..film.duration,
            picture,
            ..Default::default()
        };
        let trial = || ProjectTrial {
            drawings: vec![one.clone(); 9],
            ..Default::default()
        };
        let still = |most: u32| {
            let asked = std::cell::Cell::new(0);
            let stop = || asked.replace(asked.get() + 1) >= most;
            let path = dir.join(crate::video_project::SOURCE);
            project_still(&path, &film.timeline().unwrap(), trial(), 0, stop).map(|_| ())
        };
        let results = [still(5), still(100)];
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(results, [Err("preview superseded".into()), Ok(())]);
    }

    /// Leave the joined reference for independent decoding by the local trial.
    #[test]
    #[ignore = "requires a local 30-second reference recording and a new output directory"]
    fn video_trial_join_reference() {
        let source = std::env::var_os("KEENSHOT_VIDEO_REFERENCE").unwrap();
        let dir = std::path::PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_OUTPUT").unwrap());
        let cuts: [[i64; 2]; 2] =
            serde_json::from_str(&std::env::var("KEENSHOT_VIDEO_CUTS").unwrap()).unwrap();
        let edit = Timeline::from_cuts(30 * SECOND, &cuts.map(|[a, b]| a..b)).unwrap();
        std::fs::create_dir(&dir).unwrap();
        let output = dir.join("joined.mp4");
        let start = std::time::Instant::now();
        render_project(Path::new(&source), &output, &edit, &[]).unwrap();
        println!(
            "rendered {} ticks in {:?}",
            edit.duration(),
            start.elapsed()
        );
        assert!(!has_sound(&output));
    }

    /// Two seconds of a virtual recording. Only the timestamps span the full
    /// session. The middle image and both tones mark the same click.
    fn video_trial_clip(path: &Path, fps: u32, second: i64) {
        marker_clip(path, fps, second, 1);
    }

    fn marker_clip(path: &Path, fps: u32, second: i64, before: i64) {
        write_marker_clip(path, fps, second, before, before == 2);
    }

    fn write_marker_clip(path: &Path, fps: u32, second: i64, before: i64, project: bool) {
        let size = (320, 180);
        let mut writer = Writer::open(path, size, size, fps, &[1, 1], SCREEN_BPP, project).unwrap();
        let fps = i64::from(fps);
        let origin = (second - before) * SECOND;
        let mut pixels = vec![24; (size.0 * size.1 * 4) as usize];
        for frame in (second - before) * fps..(second + 1) * fps {
            let at = frame * SECOND / fps - origin;
            // Three different images on the boundary and either side of it.
            let level = match frame - second * fps {
                -1 => 96,
                0 => 240,
                1 => 160,
                _ => 24,
            };
            pixels.fill(level);
            if project {
                let until = (frame + 1) * SECOND / fps - origin;
                writer.video_for(&pixels, at, until - at).unwrap();
            } else {
                writer.video(&pixels, at).unwrap();
            }
            let samples = i64::from(RATE) / fps;
            for (track, hz) in [600., 1200.].into_iter().enumerate() {
                let pcm: Vec<_> = (0..samples)
                    .map(|index| {
                        let n = (frame - second * fps) * samples + index;
                        let removed = project && (-24000..-19200).contains(&n);
                        if removed || (0..4800).contains(&n) {
                            let tone = if removed { 1800. } else { hz };
                            let phase = n as f64 * tone * std::f64::consts::TAU / f64::from(RATE);
                            (5000. * phase.sin()) as i16
                        } else {
                            0
                        }
                    })
                    .collect();
                writer.audio(track, &pcm, at).unwrap();
            }
        }
        writer.finish().unwrap();
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_preview_portion_crosses_a_join_on_the_global_clock() {
        let dir = std::env::temp_dir().join(format!("preview-portion-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let input = dir.join("source.mp4");
        let output = dir.join("preview.mp4");
        marker_clip(&input, 30, 7201, 2);
        let origin = 7199 * SECOND;
        let join = 7200 * SECOND;
        let cut = join..join + SECOND;
        let edit = Timeline::from_cuts(join + 2 * SECOND, std::slice::from_ref(&cut)).unwrap();
        let trial = ProjectTrial {
            portion: Some(join - SECOND / 5..join + SECOND / 5),
            preview: true,
            ..Default::default()
        };
        let levels = crate::retouch::project_levels(&input).unwrap();
        render_trial(&input, &output, &edit, &levels, origin, &trial).unwrap();
        {
            let mut reader = Frames::decode(&output, None, true).unwrap();
            assert_eq!((reader.width, reader.height), (160, 90));
            let mut ids = Vec::new();
            while let Some((time, image)) = reader.next().unwrap() {
                if image.get_pixel(80, 45)[0] > 200 {
                    ids.push(time);
                }
            }
            assert_eq!(ids, [SECOND / 5]);
        }
        // Start inside the final retained frame. The bright frame directly
        // before the join in the source is excluded and must never be used.
        let edge = ProjectTrial {
            portion: Some(join - SECOND / 1000..join + SECOND / 5),
            prime_audio: true,
            ..trial
        };
        let tail = dir.join("tail.mp4");
        render_trial(&input, &tail, &edit, &levels, origin, &edge).unwrap();
        {
            let mut reader = Frames::decode(&tail, None, true).unwrap();
            let (_, before) = reader.next().unwrap().unwrap();
            let (time, after) = reader.next().unwrap().unwrap();
            assert_eq!(time, SECOND / 1000);
            assert!(before.get_pixel(80, 45)[0] < 50);
            assert!(after.get_pixel(80, 45)[0] > 200);
        }
        // The bright marker is held back to the cut, before its timestamp.
        // A seek inside it must retain the mask from that earlier interval.
        let kept = join + SECOND - 280_000;
        let cut = join..kept;
        let edit = Timeline::from_cuts(join + 2 * SECOND, &[cut]).unwrap();
        let masked = ProjectTrial {
            portion: Some(join + 350_000..join + SECOND / 5),
            masks: vec![(kept + 50_000..kept + 150_000, [0., 0., 160., 180.])],
            preview: true,
            ..Default::default()
        };
        let seek = dir.join("seek.mp4");
        render_trial(&input, &seek, &edit, &levels, origin, &masked).unwrap();
        {
            let mut reader = Frames::decode(&seek, None, true).unwrap();
            let (_, first) = reader.next().unwrap().unwrap();
            let (_, next) = reader.next().unwrap().unwrap();
            assert!(first.get_pixel(120, 45)[0] > 200);
            assert!(next.get_pixel(40, 45)[0] > 100);
            assert!(first.get_pixel(40, 45)[0] < 10);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires a new local reference directory"]
    fn preview_black_control() {
        let dir = std::path::PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_OUTPUT").unwrap());
        std::fs::create_dir(&dir).unwrap();
        for fps in [30, 60] {
            for (w, h, editor) in [(320, 180, false), (1920, 1080, false), (1920, 1080, true)] {
                // The low-latency encoder rounds differently. Retain the
                // original witnesses and generate an independent one for it.
                let name = if editor { "editor-" } else { "" };
                let path = dir.join(format!("{name}{w}-{fps}.mp4"));
                let mut writer = Writer::encode(
                    Destination::File(&path),
                    (w, h),
                    (w / 2, h / 2),
                    fps,
                    &[2],
                    Encoding {
                        rate: bitrate((w / 2, h / 2), fps, SCREEN_BPP),
                        steady: None,
                        preserve_timing: true,
                        hardware: false,
                        low_latency: editor,
                    },
                )
                .unwrap();
                // No input reader or masks. Compare with the decoded output
                // of a fully redacted seek, including codec rounding.
                let black = [0, 0, 0, 255].repeat((w * h) as usize);
                let rate = i64::from(fps);
                for n in 0..rate / 5 {
                    let at = n * SECOND / rate;
                    let until = (n + 1) * SECOND / rate;
                    writer.video_for(&black, at, until - at).unwrap();
                    writer
                        .audio(0, &vec![0; 2 * (sample_at(until) - sample_at(at))], at)
                        .unwrap();
                }
                writer.finish().unwrap();
            }
        }
    }

    /// The card opens a file, then fails: the processor takes over the same file, and says so.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_failed_graphics_card_leaves_the_processor_encoding() {
        let root = crate::video_project::tests::scratch("encoder");
        let path = root.join("take.mp4");
        let mut tried = Vec::new();
        let mut writer = card_or_processor(|hardware| {
            tried.push(hardware);
            let writer = Writer::encode(
                Destination::File(&path),
                (320, 180),
                (320, 180),
                30,
                &[],
                Encoding {
                    rate: bitrate((320, 180), 30, SCREEN_BPP),
                    steady: None,
                    preserve_timing: false,
                    hardware,
                    low_latency: false,
                },
            )?;
            println!("hardware allowed {hardware}: {:?}", writer.encoder());
            if hardware {
                return Err("simulated card failure".into());
            }
            Ok(writer)
        })
        .unwrap();
        assert_eq!(tried, [true, false]);
        assert_eq!(writer.encoder(), Some(Encoder::Processor));
        for n in 0..10 {
            writer
                .video(&[120; 320 * 180 * 4], n * SECOND / 30)
                .unwrap();
        }
        writer.finish().unwrap();
        let mut frames = Frames::open(&path, None).unwrap();
        let mut count = 0;
        while frames.next().unwrap().is_some() {
            count += 1;
        }
        assert_eq!(count, 10);
        drop(frames);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires a new local preview fixture directory"]
    fn preview_sources() {
        let dir = std::path::PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_OUTPUT").unwrap());
        std::fs::create_dir(&dir).unwrap();
        for fps in [30, 60] {
            for second in [1, 900, 1799, 3600, 7201] {
                // Finalize even the first portion, whose origin is zero.
                // A fragmented source shifts the click by one track tick.
                write_marker_clip(
                    &dir.join(format!("{second}-{fps}.mp4")),
                    fps,
                    second,
                    if second == 1 { 1 } else { 2 },
                    true,
                );
            }
        }
    }

    pub(crate) fn tone_strength(stereo: &[i16], hz: f64) -> f64 {
        let (mut re, mut im) = (0., 0.);
        for (i, pair) in stereo.as_chunks::<2>().0.iter().enumerate() {
            let phase = i as f64 * hz * std::f64::consts::TAU / f64::from(RATE);
            re += f64::from(pair[0]) * phase.cos();
            im += f64::from(pair[0]) * phase.sin();
        }
        re.hypot(im)
    }

    #[test]
    #[ignore = "requires a new output directory for independent decoding"]
    fn project_audio_join_trial() {
        let dir = std::path::PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_OUTPUT").unwrap());
        std::fs::create_dir(&dir).unwrap();
        let duration = std::env::var("KEENSHOT_VIDEO_SECONDS")
            .unwrap()
            .parse::<i64>()
            .unwrap();
        let cuts: Vec<[i64; 2]> =
            serde_json::from_str(&std::env::var("KEENSHOT_VIDEO_CUTS").unwrap()).unwrap();
        let cuts: Vec<_> = cuts.into_iter().map(|[a, b]| a..b).collect();
        let edit = Timeline::from_cuts(duration * SECOND, &cuts).unwrap();
        let levels: [u16; 2] =
            serde_json::from_str(&std::env::var("KEENSHOT_VIDEO_LEVELS").unwrap()).unwrap();
        let (input, origin) = if duration == 30 {
            (
                std::path::PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_REFERENCE").unwrap()),
                0,
            )
        } else {
            let fps = std::env::var("KEENSHOT_VIDEO_FPS")
                .unwrap()
                .parse()
                .unwrap();
            let input = dir.join("input.mp4");
            marker_clip(&input, fps, duration - 1, 2);
            (input, (duration - 3) * SECOND)
        };
        let mut tracks = crate::retouch::project_levels(&input).unwrap();
        assert_eq!(tracks.len(), 2);
        for (track, percent) in tracks.iter_mut().zip(levels) {
            track.percent = percent;
        }
        let output = dir.join("joined.mp4");
        let start = std::time::Instant::now();
        render_project_from(&input, &output, &edit, &tracks, origin).unwrap();
        println!(
            "{tracks:?}, {} ticks, {:?}, {} samples",
            edit.duration(),
            start.elapsed(),
            sample_at(edit.duration())
        );
        assert_eq!(project_streams(&output).unwrap().len(), 1);
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_audio_joins_keep_the_click_and_remove_the_cut_tone() {
        let dir = std::env::temp_dir().join(format!("audio-joins-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let input = dir.join("tones.mp4");
        let output = dir.join("joined.mp4");
        marker_clip(&input, 60, 2, 2);
        let edit =
            Timeline::from_cuts(3 * SECOND, &[SECOND / 4..SECOND / 2, SECOND..2 * SECOND]).unwrap();
        let levels = crate::retouch::project_levels(&input).unwrap();
        {
            // The interval is 2.5008 samples long but crosses three sample
            // boundaries on the global timeline. Neither outside value may
            // contribute, including via an interpolation tap.
            let offset = 7200 * SECOND + 125;
            let sound = ProjectSound::new(offset);
            assert_eq!(sound.written, 345_600_000);
            let mut mix = Mix::project(&input, 104, 625, &levels).unwrap().unwrap();
            mix.length = sample_at(offset + 521) - sound.written;
            mix.add(0, 0, &[30000, 100, 200, -30000]);
            mix.add(1, 0, &[0; 4]);
            assert_eq!(
                mix.take(usize::MAX).unwrap(),
                [100, 100, 150, 150, 200, 200]
            );
            assert_eq!(sound.stamp(sound.written + 3), 625);
            let mut muted = Mix::project(&input, 104, 625, &levels).unwrap().unwrap();
            muted.length = 3;
            muted.silence.push(416..417);
            // Both neighbouring source samples touch this one-tick span.
            muted.add(0, 0, &[0, 30000, 30000, 0]);
            muted.add(1, 0, &[0, 100, 100, 0]);
            assert_eq!(muted.take(3).unwrap(), [0; 6]);
        }
        render_project(&input, &output, &edit, &levels).unwrap();
        assert_eq!(project_streams(&output).unwrap().len(), 1);
        {
            let mut mix = Mix::open(&output, 0, edit.duration()).unwrap().unwrap();
            let pcm = mix.take(usize::MAX).unwrap();
            let click = 36000 * 2;
            let beep = &pcm[click..click + 9600];
            assert!(tone_strength(beep, 600.) > 1e7);
            assert!(tone_strength(beep, 1200.) > 1e7);
            assert!(tone_strength(&pcm, 1800.) < 1e5);
            let peak = pcm
                .as_chunks::<2>()
                .0
                .iter()
                .position(|pair| pair[0].unsigned_abs() > 1000)
                .unwrap();
            println!("first audible sample {peak}");
            assert!(peak.abs_diff(36000) <= 800);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_audio_selects_independent_tones_and_limits_only_the_sum() {
        let dir = std::env::temp_dir().join(format!("mix-trial-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("tones.mp4");
        video_trial_clip(&path, 30, 1);
        assert_eq!(project_streams(&path).unwrap().len(), 2);
        assert!(recorded_streams(&path).is_err());
        let [a, b]: [TrackLevel; 2] = crate::retouch::project_levels(&path)
            .unwrap()
            .try_into()
            .unwrap();
        assert_ne!(a.stream, b.stream);
        let open = |x, y| {
            let levels = [
                TrackLevel { percent: y, ..b },
                TrackLevel { percent: x, ..a },
            ];
            Mix::project(&path, 0, 2 * SECOND, &levels)
                .unwrap()
                .unwrap()
        };
        let tones = |mut mix: Mix| {
            let pcm = mix.take(usize::MAX).unwrap();
            [600., 1200.].map(|hz| tone_strength(&pcm, hz))
        };
        let first = tones(open(100, 0));
        let second = tones(open(0, 100));
        let both = tones(open(150, 50));
        let ordered = [a, TrackLevel { percent: 0, ..b }];
        let same = Mix::project(&path, 0, 2 * SECOND, &ordered)
            .unwrap()
            .unwrap();
        assert_eq!(tones(same), first);
        println!("streams {a:?} {b:?}, 600/1200 Hz: {first:?}, {second:?}, {both:?}");
        // The reader can enumerate the two encoded tones in either order.
        let i = usize::from(first[1] > first[0]);
        assert!(first[i] > 1e6 && first[1 - i] < first[i] / 100.);
        assert!(second[1 - i] > 1e6 && second[i] < second[1 - i] / 100.);
        assert!((both[i] / first[i] - 1.5).abs() < 0.01);
        assert!((both[1 - i] / second[1 - i] - 0.5).abs() < 0.01);
        assert!(open(0, 0).take(usize::MAX).unwrap().iter().all(|&s| s == 0));
        for bad in [
            vec![a],
            vec![a, a],
            vec![a, TrackLevel { percent: 201, ..b }],
        ] {
            assert!(Mix::project(&path, 0, SECOND, &bad).is_err());
        }

        // Inject exact mono samples before quantization. An overloaded
        // first track can still be cancelled by the second one.
        {
            let mut mix = open(150, 50);
            mix.add(0, 0, &[30000, -30000, 30000, -30000, 1, -1]);
            mix.add(1, 0, &[-30000, 30000, 30000, -30000, -1, 1]);
            let expected = [30000, -30000, i16::MAX, i16::MIN, 1, -1];
            assert_eq!(
                mix.take(6).unwrap(),
                expected.map(|s| [s, s]).as_flattened()
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn project_recording_uses_total_counts_for_both_edges() {
        for rate in [30u32, 60, RATE] {
            let count = i64::from(rate) * 7202;
            assert_eq!(boundary(count, rate), 72_020_000_000);
            let last = boundary(count, rate) - boundary(count - 1, rate);
            assert_eq!(last, SECOND / i64::from(rate) + 1);
        }
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_video_trial_markers_survive_encoding_at_both_rates() {
        let dir = std::env::temp_dir().join(format!("video-trial-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for fps in [30, 60] {
            let path = dir.join(format!("marker-{fps}.mp4"));
            video_trial_clip(&path, fps, 1);
            let mut frames = Frames::open(&path, None).unwrap();
            let mut markers = Vec::new();
            while let Some((at, image)) = frames.next().unwrap() {
                let level = image.get_pixel(160, 90)[0];
                if level > 64 {
                    markers.push((at, level));
                }
            }
            assert_eq!(markers.len(), 3);
            for ((at, level), (offset, expected)) in
                markers.iter().zip([(-1, 96), (0, 240), (1, 160)])
            {
                assert!(level.abs_diff(expected) < 10, "{markers:?}");
                let error = (*at - SECOND) * i64::from(fps) - offset * SECOND;
                assert!(error.abs() <= SECOND, "{markers:?}");
            }
            let mut mix = Mix::open(&path, 0, 2 * SECOND).unwrap().unwrap();
            assert_eq!(project_streams(&path).unwrap().len(), 2);
            let pcm = mix.take(usize::MAX).unwrap();
            for hz in [600., 1200.] {
                assert!(tone_strength(&pcm, hz) > 1_000_000., "missing {hz} Hz");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn review_reader_failure_balances_com() {
        std::thread::spawn(|| {
            let missing =
                std::env::temp_dir().join(format!("absent-{}/file.mp4", std::process::id()));
            assert!(Frames::open(&missing, None).is_err());
            assert!(!has_sound(&missing));
            assert_com_released();
            let folder = std::env::temp_dir().join(format!("preview-video-{}", std::process::id()));
            std::fs::create_dir(&folder).unwrap();
            let path = folder.join("recording.mp4");
            record(&path, (640, 360), true);
            assert_com_released();
            let bytes = std::fs::read(&path).unwrap();
            let uri = format!(
                "asset://localhost/{}",
                percent_encoding::utf8_percent_encode(
                    path.to_str().unwrap(),
                    percent_encoding::NON_ALPHANUMERIC
                )
            );
            let request = tauri::http::Request::builder()
                .uri(uri)
                .header("Range", "bytes=32-63")
                .body(vec![])
                .unwrap();
            let response = crate::library::preview(&request, |file| file == path);
            assert_eq!(response.status(), 206);
            assert_eq!(response.body(), &bytes[32..64]);
            {
                let mut frames = Frames::open(&path, None).unwrap();
                assert!(has_sound(&path));
                assert!(frames.next().unwrap().is_some());
            }
            assert_com_released();
            std::fs::remove_dir_all(folder).unwrap();
        })
        .join()
        .unwrap();
    }

    #[test]
    fn files_gif_reports_trailer_and_buffer_failures() {
        struct Full;
        impl std::io::Write for Full {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("last block refused"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut bytes = Vec::new();
        finish_gif(gif::Encoder::new(&mut bytes, 1, 1, &[]).unwrap()).unwrap();
        assert_eq!(bytes.last(), Some(&0x3b));
        let header = bytes.len() - 1;
        for capacity in [header, header + 16] {
            let buffer = BufWriter::with_capacity(capacity, Full);
            let encoder = gif::Encoder::new(buffer, 1, 1, &[]).unwrap();
            assert!(finish_gif(encoder)
                .unwrap_err()
                .contains("last block refused"));
        }
    }

    /// A 2 s test video: a white square crossing a dark frame, and a 440 Hz tone.
    fn record(path: &Path, size: (u32, u32), finish: bool) {
        let source = (640, 360);
        let mut writer = Writer::create(path, source, size, 30, &[2], SCREEN_BPP).unwrap();
        for index in 0..60i64 {
            let mut frame = vec![40u8; (source.0 * source.1 * 4) as usize];
            for y in 100..200 {
                for x in (index as u32 * 8)..(index as u32 * 8 + 100) {
                    let at = ((y * source.0 + x.min(source.0 - 1)) * 4) as usize;
                    frame[at..at + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
            writer.video(&frame, index * SECOND / 30).unwrap();
            let start = index * RATE as i64 / 30;
            let tone: Vec<i16> = (start..start + RATE as i64 / 30)
                .flat_map(|n| {
                    let value = ((n as f64 * 440.0 * std::f64::consts::TAU / RATE as f64).sin()
                        * 8000.0) as i16;
                    [value, value]
                })
                .collect();
            writer.audio(0, &tone, index * SECOND / 30).unwrap();
        }
        if finish {
            writer.finish().unwrap();
            return;
        }
        // A crash keeps only what the sink wrote before it, and the encoder lags behind the frames: given all at
        // once, a busy machine can still hold every one, leaving no frame on disk. A real recording, paced by the
        // clock, has written fragments long before it crashes; wait for the first one, as it would have.
        let start = std::time::Instant::now();
        while !std::fs::read(path)
            .unwrap_or_default()
            .windows(4)
            .any(|name| name == b"mdat")
        {
            assert!(start.elapsed().as_secs() < 30, "no fragment written");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn count(path: &Path) -> (u32, (u32, u32), i64) {
        let mut frames = Frames::open(path, None).unwrap();
        let (mut count, mut last) = (0, 0);
        while let Some((time, _)) = frames.next().unwrap() {
            count += 1;
            last = time;
        }
        (count, (frames.width, frames.height), last)
    }

    #[test]
    fn a_recording_is_written_read_and_turned_into_a_gif() {
        let folder = std::env::temp_dir().join(format!("keenshot-media-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (raw, small, animated) = (
            folder.join("raw.mp4"),
            folder.join("small.mp4"),
            folder.join("a.gif"),
        );

        record(&raw, (640, 360), true);
        let (frames, size, last) = count(&raw);
        assert!(frames >= 58, "{frames} frames");
        assert_eq!(size, (640, 360));
        assert!(last > SECOND * 19 / 10, "last frame at {last}");

        let (poster, duration) = probe(&raw).unwrap();
        assert_eq!(poster.dimensions(), (640, 360));
        // The square of the first frame, at its place: rows were not turned upside down.
        assert!(poster.get_pixel(50, 150)[0] > 200 && poster.get_pixel(50, 250)[0] < 80);
        assert!((1900..=2100).contains(&duration), "{duration} ms");

        // Encoded at another size than the frames given.
        record(&small, (320, 180), true);
        assert_eq!(count(&small).1, (320, 180));

        gif(
            &raw,
            &animated,
            GifOptions {
                fps: 10,
                width: 320,
                optimize: true,
                quality: 80,
            },
        )
        .unwrap();
        let decoder = gif::DecodeOptions::new()
            .read_info(File::open(&animated).unwrap())
            .unwrap();
        assert_eq!((decoder.width(), decoder.height()), (320, 180));
        let mut decoder = decoder;
        let (mut gif_frames, mut centiseconds) = (0, 0u32);
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            gif_frames += 1;
            centiseconds += frame.delay as u32;
        }
        assert!((19..=21).contains(&gif_frames), "{gif_frames} GIF frames");
        assert!((190..=210).contains(&centiseconds), "{centiseconds} cs");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_cut_keeps_its_part_smaller_and_lighter() {
        let folder = std::env::temp_dir().join(format!("keenshot-cut-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (raw, short) = (folder.join("raw.mp4"), folder.join("short.mp4"));
        record(&raw, (640, 360), true);
        let half = Cut {
            start: SECOND / 2,
            end: SECOND * 3 / 2,
            width: 320,
            bpp: SCREEN_BPP / 2.0,
            sound: Sound::Mono,
            volume: 0.5,
        };
        cut(&raw, &short, &half).unwrap();
        let (frames, size, last) = count(&short);
        assert_eq!(size, (320, 180));
        assert!((28..=31).contains(&frames), "{frames} frames");
        assert!(last < SECOND, "last frame at {last}");
        // The square had moved 15 frames of 8 pixels at the start, and the picture is half as wide.
        let (first, _) = probe(&short).unwrap();
        assert!(first.get_pixel(85, 75)[0] > 200 && first.get_pixel(40, 75)[0] < 80);
        let open = || {
            Mix::open(&short, 0, SECOND)
                .unwrap()
                .expect("the sound is kept")
        };
        let sound = open().take(usize::MAX).unwrap();
        assert_eq!(sound.len(), 2 * 48_000, "one second of stereo audio");
        // Taken in parts of 100 ms, as a cut writes it, the sound is the same.
        let mut parts = open();
        let mut pieces = Vec::new();
        while pieces.len() < sound.len() {
            let block = parts.take(pieces.len() / 2 + RATE as usize / 10).unwrap();
            assert!(
                !block.is_empty(),
                "audio stopped after {} samples",
                pieces.len()
            );
            pieces.extend(block);
        }
        assert_eq!(pieces, sound);
        let loudest = sound
            .iter()
            .map(|value| value.unsigned_abs())
            .max()
            .unwrap();
        assert!(
            (3000..5000).contains(&loudest),
            "the tone at half its 8000: {loudest}"
        );
        assert!(std::fs::metadata(&short).unwrap().len() < std::fs::metadata(&raw).unwrap().len());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn interrupted_video_fault_stays_local_to_one_writer_thread() {
        use crate::video_project::recovery::{check_write, full_after};
        let folder = std::env::temp_dir().join(format!("video-write-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let size = (320, 180);
        let mut writer =
            Writer::create(&folder.join("test.mp4"), size, size, 30, &[], SCREEN_BPP).unwrap();
        let frame = vec![48; 320 * 180 * 4];
        full_after(1);
        std::thread::spawn(check_write).join().unwrap().unwrap();
        writer.video(&frame, 0).unwrap();
        assert!(writer.video(&frame, SECOND / 30).is_err());
        drop(writer);
        check_write().unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_recording_cut_short_can_still_be_read() {
        let folder = std::env::temp_dir().join(format!("keenshot-crash-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let raw = folder.join("raw.mp4");
        record(&raw, (640, 360), false); // dropped without `finish`, as a crash would leave it
        let (frames, _, last) = count(&raw);
        assert!(frames > 0, "nothing recovered");
        let _com = init_thread().unwrap();
        assert!(
            (last_frame(&raw).unwrap() - last).abs() < SECOND / 30,
            "the length read without decoding"
        );
        println!("recovered {frames} of 60 frames");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_video_slower_than_the_gif_keeps_its_pace() {
        let folder = std::env::temp_dir().join(format!("keenshot-pace-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (raw, animated) = (folder.join("slow.mp4"), folder.join("slow.gif"));
        // 2 s at 10 frames a second, made into a GIF at 15: each frame shows 10 cs, not one GIF step of 6.7.
        let source = (320, 180);
        let mut writer = Writer::create(&raw, source, source, 10, &[2], SCREEN_BPP).unwrap();
        for index in 0..20i64 {
            let frame = vec![(index * 10) as u8; (source.0 * source.1 * 4) as usize];
            writer.video(&frame, index * SECOND / 10).unwrap();
            let silence = vec![0i16; RATE as usize / 10 * 2];
            writer.audio(0, &silence, index * SECOND / 10).unwrap();
        }
        writer.finish().unwrap();
        let options = GifOptions {
            fps: 15,
            width: 0,
            optimize: false,
            quality: 50,
        };
        gif(&raw, &animated, options).unwrap();
        let mut decoder = gif::DecodeOptions::new()
            .read_info(std::fs::File::open(&animated).unwrap())
            .unwrap();
        let mut total = 0u32;
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            total += frame.delay as u32;
        }
        assert!((190..=210).contains(&total), "{total} cs for 2 s");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
