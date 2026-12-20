//! Video through Media Foundation, built into Windows: nothing to install. An H.264 and AAC writer whose
//! file stays readable when KeenShot stops in the middle (fragmented MP4, which players, File Explorer and the
//! web read as any MP4), a reader of decoded frames, and the GIF made from those frames.

use std::collections::VecDeque;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::Once;

use crate::shell::Apartment;
use image::RgbaImage;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToUInt64, PROPVARIANT};
use windows::Win32::System::Com::COINIT_MULTITHREADED;

use crate::text;

/// Audio samples per second, of every track.
pub const RATE: u32 = 48_000;
/// Media Foundation counts time in 100 ns units.
pub const SECOND: i64 = 10_000_000;
/// Bits per pixel and frame of a screen recording.
pub const SCREEN_BPP: f64 = 0.12;

const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL_STREAMS: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
const ANY_STREAM: u32 = MF_SOURCE_READER_ANY_STREAM.0 as u32;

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

fn pack(high: u32, low: u32) -> u64 {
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

    fn open(
        path: &Path,
        source: (u32, u32),
        size: (u32, u32),
        fps: u32,
        tracks: &[u32],
        bpp: f64,
        preserve_timing: bool,
    ) -> Result<Writer, String> {
        let com = init_thread()?;
        // SAFETY: `init_thread` started COM and Media Foundation on this thread; `attributes` is written by MFCreateAttributes before use.
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 2).map_err(text)?;
            let attributes = attributes.ok_or("no attributes")?;
            // On our two-track clips the Windows reader advances video by
            // one track tick across MP4 fragments, losing the join frame.
            // Finalize project audio exports with a single sample table.
            attributes
                .SetGUID(
                    &MF_TRANSCODE_CONTAINERTYPE,
                    if preserve_timing && !tracks.is_empty() {
                        &MFTranscodeContainerType_MPEG4
                    } else {
                        &MFTranscodeContainerType_FMPEG4
                    },
                )
                .map_err(text)?;
            // Opening a hardware encoder per reduced project portion costs
            // more than encoding the short preview in software.
            if !preserve_timing || source == size {
                attributes
                    .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                    .map_err(text)?;
            }
            // Converting to the nominal frame rate can move an excluded
            // frame across a cut. Preserve timestamps on both paths.
            if preserve_timing {
                attributes.SetUINT32(&MF_XVP_DISABLE_FRC, 1).map_err(text)?;
            }
            let sink =
                MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attributes)
                    .map_err(text)?;

            let bitrate = bitrate(size, fps, bpp);
            let output = video_type(&MFVideoFormat_H264, size, fps).map_err(text)?;
            output
                .SetUINT32(&MF_MT_AVG_BITRATE, bitrate)
                .map_err(text)?;
            let video = sink.AddStream(&output).map_err(text)?;
            let input = video_type(&MFVideoFormat_RGB32, source, fps).map_err(text)?;
            // Positive: the rows run top-down, as the screen gives them.
            input
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, source.0 * 4)
                .map_err(text)?;
            sink.SetInputMediaType(video, &input, None).map_err(text)?;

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

    /// The next frame and when it shows, `None` at the end.
    pub fn next(&mut self) -> Result<Option<(i64, RgbaImage)>, String> {
        self.next_from(i64::MIN)
    }

    /// Moves the reading to a key frame at or before `time`, where Media Foundation typically lands, so that
    /// `next_from(time)` decodes from there instead of from the start.
    pub fn seek(&mut self, time: i64) -> Result<(), String> {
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

    /// Like `next_from`, the frame left as top-down BGRA rows, which the writer takes.
    pub fn next_bgra(&mut self, from: i64) -> Result<Option<(i64, Vec<u8>)>, String> {
        // SAFETY: Media Foundation was started on the thread that opened this reader. Each buffer is
        // locked before its rows are read and unlocked after; its length is checked against `height`
        // rows of `width` * 4 bytes at the pitch used, and the frame size is checked unchanged.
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
                let Some(read) = read.filter(|_| time >= from) else {
                    continue;
                };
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
                        if (length as usize) < needed
                            || (self.stride.unsigned_abs() as usize) < line
                        {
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
                return Ok(Some((time, bgra)));
            }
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
            if read.is_some() {
                last = time;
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
    #[cfg(test)]
    shifts: Vec<i64>,
    #[cfg(test)]
    shifted: Vec<Option<IMFSourceReader>>,
    #[cfg(test)]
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

    #[cfg(test)]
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
                #[cfg(test)]
                shifts: vec![0; streams.len()],
                #[cfg(test)]
                shifted: vec![None; streams.len()],
                #[cfg(test)]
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
        self.take_until(until, || false)
    }

    fn take_until(
        &mut self,
        until: usize,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<i16>, String> {
        let until = until.min(self.length).max(self.taken);
        // Every track decoded up to `until`, or done.
        while let Some(pending) = (0..self.streams.len()).find(|&at| {
            !self.ended[at] && self.next[at].is_none_or(|next| next.ceil() < until as f64)
        }) {
            if cancelled() {
                return Err("preview superseded".into());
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
            // Rust's float-to-integer cast saturates once, after all contributions.
            .map(|value| value.round() as i16)
            .collect())
    }

    /// Reads one packet of any track and mixes it in.
    fn read(&mut self, _pending: usize) -> Result<(), String> {
        let (mut index, mut flags, mut time, mut read) = (0, 0, 0, None);
        let reader = &self.reader;
        #[cfg(test)]
        let reader = self.shifted[_pending].as_ref().unwrap_or(reader);
        // SAFETY: Media Foundation was started on the thread that opened this reader (`open`, and the reader is not
        // `Send`). The buffer is read while locked, as `size / 2` i16 samples (16-bit PCM, set in `open`; Media
        // Foundation buffers are aligned), and nothing between `Lock` and `Unlock` can return early.
        unsafe {
            reader
                .ReadSample(
                    ANY_STREAM,
                    0,
                    Some(&mut index),
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut read),
                )
                .map_err(text)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("the sound cannot be read".into());
            }
            let Some(at) = self.streams.iter().position(|&stream| stream == index) else {
                return Ok(());
            };
            #[cfg(test)]
            let time = time.saturating_add(self.shifts[at]);
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || time >= self.end {
                // A track past the end is read no further; one that still answers ends the reading.
                if self.ended[at] {
                    self.ended.fill(true);
                    return Ok(());
                }
                self.ended[at] = true;
                let _ = reader.SetStreamSelection(index, false);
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
        #[cfg(test)]
        let mut spans = self.silence.as_slice();
        for target in begin..stop {
            let source = (target as f64 - first) / step;
            let (before, weight) = ((source as usize).clamp(lo, hi - 1), source.fract());
            let after = (source as usize + 1).clamp(lo, hi - 1);
            // Advance only to the first tap. The next interpolation can
            // still reuse it, including at a fractional protection edge.
            #[cfg(test)]
            let muted = {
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
                #[cfg(test)]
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

#[cfg(test)]
fn sample_at(time: i64) -> usize {
    (i128::from(time) * i128::from(RATE) / i128::from(SECOND)) as usize
}

#[cfg(test)]
struct ProjectSound {
    origin: usize,
    written: usize,
    silence: Vec<std::ops::Range<usize>>,
    trace: Option<BufWriter<File>>,
}

#[cfg(test)]
impl ProjectSound {
    fn new(offset: i64) -> Self {
        let origin = sample_at(offset);
        Self {
            origin,
            written: origin,
            silence: Vec::new(),
            trace: None,
        }
    }

    fn stamp(&self, n: usize) -> i64 {
        boundary((n - self.origin) as i64, RATE)
    }

    fn feed(
        &mut self,
        writer: &mut Writer,
        mix: &mut Mix,
        until: i64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), String> {
        let target = sample_at(until);
        while self.written < target {
            let next = (self.written + RATE as usize / 10).min(target);
            let mut pcm = mix.take_until(mix.taken + (next - self.written), cancelled)?;
            let first = self.silence.partition_point(|s| s.end <= self.written);
            for span in self.silence[first..].iter().take_while(|s| s.start < next) {
                let a = span.start.clamp(self.written, next);
                let b = span.end.clamp(self.written, next);
                pcm[2 * (a - self.written)..2 * (b - self.written)].fill(0);
            }
            if let Some(trace) = &mut self.trace {
                use std::io::Write;
                for sample in &pcm {
                    trace.write_all(&sample.to_le_bytes()).map_err(text)?;
                }
            }
            let time = self.stamp(self.written);
            writer.audio_for(0, &pcm, time, self.stamp(next) - time)?;
            self.written = next;
        }
        Ok(())
    }
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct ProjectTrial {
    // All protection times use the original, uncut source clock.
    pub masks: Vec<(std::ops::Range<i64>, [f64; 4])>,
    pub silence: Vec<std::ops::Range<i64>>,
    // Stream id and signed milliseconds, applied before cuts.
    pub shifts: Vec<(u32, i32)>,
    // Source crop and output dimensions.
    pub zoom: Option<([u32; 4], (u32, u32))>,
    pub trace: Option<std::path::PathBuf>,
    // Clip on the edited clock, independently of the source file's origin.
    pub portion: Option<std::ops::Range<i64>>,
    pub preview: bool,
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

#[cfg(test)]
impl ProjectTrial {
    fn picture(
        &self,
        mut pixels: Vec<u8>,
        size: (u32, u32),
        shown: std::ops::Range<i64>,
    ) -> Result<Vec<u8>, String> {
        let (w, h) = size;
        mask_picture(&self.masks, &mut pixels, size, shown)?;
        let Some(([x, y, width, height], (ow, oh))) = self.zoom else {
            return Ok(pixels);
        };
        // The channel order stays BGRA. Do not premultiply by the unused
        // fourth byte from RGB32 when filtering neighbouring pixels.
        use image::imageops::{crop_imm, resize, FilterType};
        let mut frame = RgbaImage::from_raw(w, h, pixels).ok_or("truncated source")?;
        for p in frame.pixels_mut() {
            p[3] = 255;
        }
        let crop = crop_imm(&frame, x, y, width, height);
        Ok(resize(&*crop, ow, oh, FilterType::Triangle).into_raw())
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
        for &(id, ms) in &self.shifts {
            let index = mix
                .streams
                .iter()
                .position(|&s| s == id)
                .ok_or("unknown audio stream")?;
            mix.shifts[index] = i64::from(ms) * (SECOND / 1000);
        }
        for (index, &shift) in mix.shifts.iter().enumerate().filter(|(_, s)| **s != 0) {
            let stream = mix.streams[index];
            // A single interleaved reader cannot seek to different dates
            // for two tracks. Only shifted tracks need their own reader.
            // SAFETY: Mix holds COM on this thread. The stream and its PCM
            // type come from this same checked source, and seek uses VT_I8.
            unsafe {
                let kind = mix.reader.GetCurrentMediaType(stream).map_err(text)?;
                mix.reader.SetStreamSelection(stream, false).map_err(text)?;
                if mix.formats[index].2 == Some(0.) {
                    mix.ended[index] = true;
                    continue;
                }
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

#[cfg(test)]
fn merge_spans<T: Ord + Copy>(spans: &mut Vec<std::ops::Range<T>>) {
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
    let mut frames = Frames::decode(from, None, true)?;
    let source = (frames.width, frames.height);
    let input = trial.zoom.map_or(source, |(_, size)| size);
    // Let the writer scale only after the source masks are applied.
    let scale = if trial.preview { 2 } else { 1 };
    let size = (
        ((input.0 / scale) & !1).max(2),
        ((input.1 / scale) & !1).max(2),
    );
    let fps = (frames.fps.round() as u32).clamp(1, 120);
    let tracks: &[u32] = if levels.is_empty() { &[] } else { &[2] };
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
    let mut writer = Writer::open(to, input, size, fps, tracks, SCREEN_BPP, true)?;
    let mut sound = ProjectSound::new(offset);
    let mut video_trace = None;
    if let Some(dir) = &trial.trace {
        video_trace = Some(File::create_new(dir.join("frames.bgra")).map_err(text)?);
        sound.trace = Some(BufWriter::new(
            File::create_new(dir.join("mix.pcm")).map_err(text)?,
        ));
    }
    for segment in timeline.segments() {
        // Include the previous segment if it touches the first fractional
        // sample, even when the preview begins exactly on a join.
        if sample_at(segment.output.end) < sound.origin || segment.output.start >= portion.end {
            continue;
        }
        sound.silence.extend(
            trial
                .silence
                .iter()
                .filter_map(|s| segment.muted_samples(s, RATE))
                .filter(|span| span.end > sound.origin && span.start < sample_at(portion.end)),
        );
    }
    merge_spans(&mut sound.silence);
    for segment in timeline.segments() {
        let first = segment.output.start.max(offset);
        let last = segment.output.end.min(portion.end);
        if first >= last {
            continue;
        }
        let start = segment.source.start - origin + (first - segment.output.start);
        let end = start + (last - first);
        let mut mix = trial.mix(from, levels, start, end, origin)?;
        if let Some(mix) = &mut mix {
            // Subtract rounded endpoints, not separately rounded lengths.
            mix.length = sample_at(last) - sound.written;
        }
        if start > 0 {
            // Seeking exactly to a fragment boundary can skip its first
            // key frame. Decode from before it, keeping the strict cutoff.
            frames.seek(start - 1)?;
        }
        // A seek can land on an earlier key frame. Decode through the
        // excluded frames and open the join with the first eligible image.
        let Some((mut time, mut pixels)) = frames.next_bgra(start)?.filter(|(time, _)| *time < end)
        else {
            return Err("no frame in a kept interval".into());
        };
        let mut at = first;
        let mut emit = |pixels, at, until, source_end| -> Result<(), String> {
            if cancelled() {
                return Err("preview superseded".into());
            }
            let source_start = origin + start + (at - first);
            let pixels = trial.picture(pixels, source, source_start..source_end)?;
            if let Some(trace) = &mut video_trace {
                use std::io::Write;
                trace.write_all(&pixels).map_err(text)?;
            }
            writer.video_for(&pixels, at - offset, until - at)?;
            if let Some(mix) = &mut mix {
                sound.feed(&mut writer, mix, until, &cancelled)?;
            }
            Ok(())
        };
        // Clip playback at the join, but protect the entire source frame.
        // With no successor, include any remaining masks through EOF.
        let mut source_end = i64::MAX;
        while let Some((next, image)) = frames.next_bgra(i64::MIN)? {
            if next >= end {
                source_end = origin.saturating_add(next);
                break;
            }
            if next <= time {
                return Err("video timestamps are out of order".into());
            }
            let until = first + (next - start);
            emit(pixels, at, until, origin + next)?;
            (time, pixels, at) = (next, image, until);
        }
        emit(pixels, at, last, source_end)?;
    }
    if let Some(trace) = &mut sound.trace {
        use std::io::Write;
        trace.flush().map_err(text)?;
    }
    writer.finish()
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

/// Makes a looping GIF of the video at `from`, silent.
pub fn gif(from: &Path, to: &Path, options: GifOptions) -> Result<(), String> {
    let mut frames = Frames::open(from, Some(options.width))?;
    let (width, height) = (frames.width, frames.height);
    let (w, h) = (
        width.min(u16::MAX as u32) as u16,
        height.min(u16::MAX as u32) as u16,
    );
    let file = BufWriter::new(File::create(to).map_err(crate::text)?);
    let mut encoder = gif::Encoder::new(file, w, h, &[]).map_err(crate::text)?;
    encoder
        .set_repeat(gif::Repeat::Infinite)
        .map_err(crate::text)?;
    let speed = (30 - (options.quality.clamp(1, 100) as i32 - 1) * 29 / 99).clamp(1, 30);
    // Centiseconds, the GIF's unit; each frame's delay is rounded so that the total stays on time.
    let step = 100.0 / options.fps.max(1) as f64;
    let (mut due, mut shown) = (0.0f64, 0u64);
    // What the GIF shows so far, when optimized: a pixel is compared to it, not to the previous frame, or a
    // slow fade would stay transparent frame after frame and never be painted.
    let mut drawn: Vec<u8> = Vec::new();
    let mut pending: Option<RgbaImage> = None;
    let mut write = |image: RgbaImage, delay: u16, drawn: &mut Vec<u8>| -> Result<(), String> {
        let mut pixels = image.into_raw();
        if options.optimize && drawn.is_empty() {
            drawn.clone_from(&pixels);
        } else if options.optimize {
            for (pixel, old) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(drawn.as_chunks_mut::<4>().0)
            {
                match pixel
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
        let mut frame = gif::Frame::from_rgba_speed(w, h, &mut pixels, speed);
        frame.delay = delay.max(2);
        frame.dispose = gif::DisposalMethod::Keep;
        encoder.write_frame(&frame).map_err(crate::text)
    };
    // A frame counts for the time it is due when it shows less than half a centisecond before.
    while let Some((time, image)) = frames.next_from(((due - 0.5) * 100_000.0) as i64)? {
        // A frame shows at its own time: after a gap the recorder left, or in a video slower than the GIF, the one
        // before stays on screen until then instead of the next ones playing slowed down.
        let at = due.max(time as f64 / 100_000.0);
        match pending.replace(image) {
            Some(before) => {
                let delay = (at.round() as u64).saturating_sub(shown);
                shown += delay;
                write(before, delay as u16, &mut drawn)?;
            }
            None => shown = at.round() as u64,
        }
        due = at + step;
    }
    if let Some(last) = pending {
        write(last, step.round() as u16, &mut drawn)?;
    }
    finish_gif(encoder)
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
    fn project_audio_excludes_the_first_cut_sample_after_a_rounded_packet_timestamp() {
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
    fn project_review_second_pass_skips_muted_shifted_reader_and_keeps_solo() {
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
        assert!(audible.shifted[0].is_some());
        let both = audible.take(9600).unwrap();
        drop(audible);

        levels[0].percent = 0;
        let reference = Mix::project(&path, SECOND, SECOND + SECOND / 5, &levels)
            .unwrap()
            .unwrap()
            .take(9600)
            .unwrap();
        let mut solo = open(&levels);
        // SAFETY: the live mix owns the reader and its stream on this thread.
        let selected = unsafe { solo.reader.GetStreamSelection(stream) }.unwrap();
        let dedicated = solo.shifted[0].is_some();
        let ended = solo.ended[0];
        let signal = solo.take(9600).unwrap();
        let decoded = solo.next[0].is_some();
        drop(solo);
        std::fs::remove_dir_all(dir).unwrap();
        assert!(!selected.as_bool());
        assert!(signal.iter().any(|s| s.unsigned_abs() > 1000));
        assert!(signal != both);
        assert!(signal == reference);
        println!("muted stream: dedicated={dedicated}, ended={ended}, decoded={decoded}");
        assert!(!dedicated);
        assert!(ended);
        assert!(!decoded);
    }

    #[test]
    fn project_review_skip_empty_audio_ranges_and_seek_each_track() {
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
        let silent = empty.take(9600).unwrap();
        let positions = empty.next.clone();
        drop(empty);
        trial.shifts[1].1 = -1000;
        let mut mixed = trial
            .mix(&path, &levels, 0, SECOND / 5, 0)
            .unwrap()
            .unwrap();
        let signal = mixed.take(9600).unwrap();
        let skipped = mixed.next[0].is_none();
        drop(mixed);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(silent.len(), 19200);
        assert!(silent.iter().all(|&s| s == 0));
        assert!(signal.iter().any(|s| s.unsigned_abs() > 1000));
        assert_eq!(positions, [None, None]);
        assert!(skipped);
    }

    #[test]
    fn project_review_cancel_during_one_frame_of_audio() {
        let dir = crate::video_project::tests::scratch("cancel-audio");
        let path = dir.join("source.mp4");
        video_trial_clip(&path, 30, 1);
        let levels = crate::retouch::project_levels(&path).unwrap();
        let timeline = Timeline::from_cuts(2 * SECOND, &[]).unwrap();
        let trial = ProjectTrial {
            portion: Some(0..SECOND / 40),
            ..Default::default()
        };
        let calls = std::cell::Cell::new(0);
        let result = render_portion(
            &path,
            &dir.join("out.mp4"),
            &timeline,
            &levels,
            0,
            &trial,
            || {
                calls.set(calls.get() + 1);
                calls.get() == 2
            },
        );
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(result, Err("preview superseded".into()));
    }

    #[test]
    fn project_review_mute_only_nearby_samples_including_edge_taps() {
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
        let count = mix.silence.len();
        mix.length = 5;
        mix.add(0, 0, &[0, 100, 100, 100, 100, 0]);
        mix.add(1, 0, &[0; 6]);
        let pcm = mix.take(5).unwrap();
        drop(mix);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(pcm, [0, 0, 50, 50, 100, 100, 50, 50, 0, 0]);
        assert_eq!(count, 2);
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
            for (i, stripe) in bgra.as_chunks_mut::<64>().0.iter_mut().enumerate() {
                stripe.fill(if code & (1 << (i % 12)) == 0 { 16 } else { 240 });
            }
            writer
                .video_for(&bgra, stamp(n), stamp(n + 1) - stamp(n))
                .unwrap();
        }
        writer.finish().unwrap();
    }

    fn number(pixels: &[u8]) -> i64 {
        (0..12).fold(0, |code, bit| {
            let level = pixels[4 * (192 * 48 + bit * 16 + 8)];
            code | (i64::from(level > 128) << bit)
        })
    }

    #[test]
    fn project_video_decodes_only_kept_frames_across_both_joins() {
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

    /// Time the same full-resolution export on each manually recorded reference.
    #[test]
    #[ignore = "requires a local 30-second reference recording"]
    fn video_trial_export_time() {
        let source = std::env::var_os("KEENSHOT_VIDEO_REFERENCE").unwrap();
        let dir = std::env::temp_dir().join(format!("video-export-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("export.mp4");
        let plan = Cut {
            start: 0,
            end: 30 * SECOND,
            width: 0,
            bpp: SCREEN_BPP,
            sound: Sound::Keep,
            volume: 1.0,
        };
        let start = std::time::Instant::now();
        cut(Path::new(&source), &file, &plan).unwrap();
        let elapsed = start.elapsed();
        let (poster, duration) = probe(&file).unwrap();
        assert_eq!(poster.dimensions(), (1920, 1080));
        assert!(has_sound(&file));
        println!(
            "export {elapsed:?}, {} bytes, {duration} ms",
            file.metadata().unwrap().len()
        );
        std::fs::remove_dir_all(dir).unwrap();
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
    fn preview_portion_crosses_a_join_on_the_global_clock() {
        let dir = std::env::temp_dir().join(format!("preview-{}", std::process::id()));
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
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires a new local reference directory"]
    fn preview_black_control() {
        let dir = std::path::PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_OUTPUT").unwrap());
        std::fs::create_dir(&dir).unwrap();
        for fps in [30, 60] {
            for (w, h) in [(320, 180), (1920, 1080)] {
                let path = dir.join(format!("{w}-{fps}.mp4"));
                let mut writer =
                    Writer::open(&path, (w, h), (w / 2, h / 2), fps, &[2], SCREEN_BPP, true)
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
    #[ignore = "requires a local two-track reference recording"]
    fn project_audio_reference() {
        let source = std::env::var_os("KEENSHOT_VIDEO_REFERENCE").unwrap();
        let path = Path::new(&source);
        let levels = crate::retouch::project_levels(path).unwrap();
        assert_eq!(levels.len(), 2);
        let solo = |mut levels: Vec<TrackLevel>, muted: usize| {
            levels[muted].percent = 0;
            let mut mix = Mix::project(path, 0, 30 * SECOND, &levels)
                .unwrap()
                .unwrap();
            for n in 1..=210 {
                mix.take(n * RATE as usize / 10).unwrap();
            }
            let pcm = mix.take(22 * RATE as usize).unwrap();
            let (beep, after) = pcm.split_at(RATE as usize / 2);
            let tone = tone_strength(beep, 1200.) / (2400. * 32768.);
            let peak = after.iter().map(|s| s.unsigned_abs()).max().unwrap();
            println!("{levels:?} at 21 s: 1200 Hz {tone}, late peak {peak}");
            (tone, peak)
        };
        let first = solo(levels.clone(), 1);
        let second = solo(levels, 0);
        let (pc, mic) = if first.0 > second.0 {
            (first, second)
        } else {
            (second, first)
        };
        assert!(pc.0 > 0.03 && mic.0 < 0.01);
        // Both sources have real signal after the beep. Compare each peak
        // to an independent decode of the corresponding file track.
        let expected = |name| std::env::var(name).unwrap().parse::<u16>().unwrap();
        assert!(mic.1 > 500);
        assert_eq!(mic.1, expected("KEENSHOT_VIDEO_MIC_PEAK"));
        assert_eq!(pc.1, expected("KEENSHOT_VIDEO_PC_PEAK"));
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
    fn project_audio_joins_keep_the_click_and_remove_the_cut_tone() {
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
            assert_eq!(mix.length, 3);
            mix.add(0, 0, &[30000, 100, 200, -30000]);
            mix.add(1, 0, &[0; 4]);
            assert_eq!(mix.take(3).unwrap(), [100, 100, 150, 150, 200, 200]);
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
    fn recording_reader_rejects_an_unidentified_audio_track() {
        let dir = std::env::temp_dir().join(format!("unlabeled-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("test.mp4");
        video_trial_clip(&path, 30, 1);
        assert_eq!(project_streams(&path).unwrap().len(), 2);
        assert!(recorded_streams(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn project_audio_selects_independent_tones_and_limits_only_the_sum() {
        let dir = std::env::temp_dir().join(format!("mix-trial-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("tones.mp4");
        video_trial_clip(&path, 30, 1);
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
    fn video_trial_markers_survive_encoding_at_both_rates() {
        let dir = std::env::temp_dir().join(format!("video-trial-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for fps in [30, 60] {
            for second in [1, 900, 1799, 3600, 7201] {
                let path = dir.join(format!("{second}-{fps}.mp4"));
                let start = std::time::Instant::now();
                video_trial_clip(&path, fps, second);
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
                assert_eq!(mix.streams.len(), 2);
                let pcm = mix.take(usize::MAX).unwrap();
                for hz in [600., 1200.] {
                    let (mut re, mut im) = (0., 0.);
                    for (i, pair) in pcm.as_chunks::<2>().0.iter().enumerate() {
                        let phase = i as f64 * hz * std::f64::consts::TAU / f64::from(RATE);
                        re += f64::from(pair[0]) * phase.cos();
                        im += f64::from(pair[0]) * phase.sin();
                    }
                    assert!(re.hypot(im) > 1_000_000., "missing {hz} Hz");
                }
                println!(
                    "marker {second}s at {fps} fps: {:?}, {} bytes, {markers:?}",
                    start.elapsed(),
                    path.metadata().unwrap().len()
                );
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
        // Taken in parts of 100 ms, as a cut writes it, the sound is the same.
        let mut parts = open();
        let mut pieces = Vec::new();
        while pieces.len() < sound.len() {
            pieces.extend(parts.take(pieces.len() / 2 + RATE as usize / 10).unwrap());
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
