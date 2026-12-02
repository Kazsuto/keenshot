//! Video through Media Foundation, built into Windows: nothing to install. An H.264 and AAC writer whose
//! file stays readable when KeenShot stops in the middle (fragmented MP4, which players, File Explorer and the
//! web read as any MP4), a reader of decoded frames, and the GIF made from those frames.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::Once;

use image::RgbaImage;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToUInt64;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Audio samples per second, of every track.
pub const RATE: u32 = 48_000;
/// Media Foundation counts time in 100 ns units.
pub const SECOND: i64 = 10_000_000;

const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL_STREAMS: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;

fn text(error: windows::core::Error) -> String {
    error.message()
}

/// Joins the calling thread to COM and starts Media Foundation, once for the process.
pub fn init_thread() {
    static STARTED: Once = Once::new();
    unsafe {
        // Already joined, maybe in another mode: either way COM works on this thread.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        STARTED.call_once(|| {
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                eprintln!("Media Foundation: {error}");
            }
        });
    }
}

fn pack(high: u32, low: u32) -> u64 {
    (high as u64) << 32 | low as u64
}

fn unpack(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

unsafe fn video_type(subtype: &GUID, (width, height): (u32, u32), fps: u32) -> windows::core::Result<IMFMediaType> {
    let kind = MFCreateMediaType()?;
    kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
    kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    kind.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
    kind.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
    kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
    Ok(kind)
}

unsafe fn audio_type(subtype: &GUID, channels: u32, bytes_per_second: u32) -> windows::core::Result<IMFMediaType> {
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

unsafe fn sample(bytes: &[u8], time: i64, duration: i64) -> windows::core::Result<IMFSample> {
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

/// Writes an MP4 as it is recorded: BGRA frames of `source` pixels, encoded to H.264 at `size`, and 16-bit
/// PCM tracks encoded to AAC. Fragmented, the file holds everything written so far even if `finish` never runs.
pub struct Writer {
    sink: IMFSinkWriter,
    video: u32,
    audio: Vec<(u32, u32)>,
    fps: u32,
}

// The sink writer is free-threaded; the recording moves it to its own thread.
unsafe impl Send for Writer {}

impl Writer {
    /// `tracks` gives the channels (1 or 2) of each audio track.
    pub fn create(path: &Path, source: (u32, u32), size: (u32, u32), fps: u32, tracks: &[u32]) -> Result<Writer, String> {
        init_thread();
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 2).map_err(text)?;
            let attributes = attributes.ok_or("no attributes")?;
            attributes.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_FMPEG4).map_err(text)?;
            attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1).map_err(text)?;
            let sink = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attributes).map_err(text)?;

            // Screen content: about 0.12 bit per pixel and frame, at least 2 Mbit/s.
            let bitrate = ((size.0 as f64 * size.1 as f64 * fps as f64 * 0.12) as u32).max(2_000_000);
            let output = video_type(&MFVideoFormat_H264, size, fps).map_err(text)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(text)?;
            let video = sink.AddStream(&output).map_err(text)?;
            let input = video_type(&MFVideoFormat_RGB32, source, fps).map_err(text)?;
            // Positive: the rows run top-down, as the screen gives them.
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, source.0 * 4).map_err(text)?;
            sink.SetInputMediaType(video, &input, None).map_err(text)?;

            let mut audio = Vec::new();
            for &channels in tracks {
                let output = audio_type(&MFAudioFormat_AAC, channels, if channels == 1 { 16_000 } else { 24_000 }).map_err(text)?;
                let stream = sink.AddStream(&output).map_err(text)?;
                let input = audio_type(&MFAudioFormat_PCM, channels, RATE * channels * 2).map_err(text)?;
                sink.SetInputMediaType(stream, &input, None).map_err(text)?;
                audio.push((stream, channels));
            }
            sink.BeginWriting().map_err(text)?;
            Ok(Writer { sink, video, audio, fps })
        }
    }

    /// A frame shown from `time` (100 ns units since the start) for one frame's duration.
    pub fn video(&mut self, bgra: &[u8], time: i64) -> Result<(), String> {
        unsafe {
            let sample = sample(bgra, time, SECOND / self.fps as i64).map_err(text)?;
            self.sink.WriteSample(self.video, &sample).map_err(text)
        }
    }

    /// Interleaved samples of audio track `track`, starting at `time`.
    pub fn audio(&mut self, track: usize, pcm: &[i16], time: i64) -> Result<(), String> {
        let (stream, channels) = self.audio[track];
        let frames = pcm.len() as i64 / channels as i64;
        if frames == 0 {
            return Ok(());
        }
        let bytes = unsafe { std::slice::from_raw_parts(pcm.as_ptr() as *const u8, pcm.len() * 2) };
        unsafe {
            let sample = sample(bytes, time, frames * SECOND / RATE as i64).map_err(text)?;
            self.sink.WriteSample(stream, &sample).map_err(text)
        }
    }

    pub fn finish(self) -> Result<(), String> {
        unsafe { self.sink.Finalize().map_err(text) }
    }
}

unsafe fn reader(path: &Path) -> windows::core::Result<IMFSourceReader> {
    let mut attributes = None;
    MFCreateAttributes(&mut attributes, 1)?;
    let attributes = attributes.ok_or_else(windows::core::Error::empty)?;
    // Color conversion and resizing by Windows, on the graphics card when it can.
    attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
    MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attributes)
}

/// The decoded frames of a video, in order.
pub struct Frames {
    reader: IMFSourceReader,
    pub width: u32,
    pub height: u32,
    /// Bytes from one row to the next, negative when they run bottom-up.
    stride: i32,
}

impl Frames {
    /// The frames at the video's size, or `width` pixels wide (never wider than the video), the height following.
    pub fn open(path: &Path, width: Option<u32>) -> Result<Frames, String> {
        init_thread();
        unsafe {
            let reader = reader(path).map_err(text)?;
            reader.SetStreamSelection(ALL_STREAMS, false).map_err(text)?;
            reader.SetStreamSelection(VIDEO_STREAM, true).map_err(text)?;
            let native = reader.GetNativeMediaType(VIDEO_STREAM, 0).map_err(text)?;
            let (full_width, full_height) = unpack(native.GetUINT64(&MF_MT_FRAME_SIZE).map_err(text)?);
            let kind = MFCreateMediaType().map_err(text)?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(text)?;
            kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(text)?;
            if let Some(width) = width.filter(|&width| width > 0 && width < full_width) {
                let height = ((full_height as u64 * width as u64 / full_width as u64) as u32).max(1);
                kind.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height)).map_err(text)?;
            }
            reader.SetCurrentMediaType(VIDEO_STREAM, None, &kind).map_err(text)?;
            let current = reader.GetCurrentMediaType(VIDEO_STREAM).map_err(text)?;
            let (width, height) = unpack(current.GetUINT64(&MF_MT_FRAME_SIZE).map_err(text)?);
            // Without the attribute, RGB runs bottom-up.
            let stride = current.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(-(width as i32) * 4, |stride| stride as i32);
            Ok(Frames { reader, width, height, stride })
        }
    }

    /// Length of the video in 100 ns units, when the file tells it.
    pub fn duration(&self) -> Option<i64> {
        unsafe {
            let value = self.reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).ok()?;
            PropVariantToUInt64(&value).ok().map(|value| value as i64).filter(|&value| value > 0)
        }
    }

    /// The next frame and when it shows, `None` at the end.
    pub fn next(&mut self) -> Result<Option<(i64, RgbaImage)>, String> {
        self.next_from(i64::MIN)
    }

    /// The next frame that shows at `from` or later; earlier ones are passed without being converted.
    pub fn next_from(&mut self, from: i64) -> Result<Option<(i64, RgbaImage)>, String> {
        unsafe {
            loop {
                let (mut flags, mut time, mut read) = (0, 0, None);
                self.reader
                    .ReadSample(VIDEO_STREAM, 0, None, Some(&mut flags), Some(&mut time), Some(&mut read))
                    .map_err(text)?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
                let Some(read) = read.filter(|_| time >= from) else { continue };
                // A 2D buffer tells where its first row is and the step to the next, negative when they
                // run bottom-up; a plain one follows the stride of the media type.
                let buffer = read.GetBufferByIndex(0).map_err(text)?;
                let flat = buffer.cast::<IMF2DBuffer>().ok();
                let (first, pitch, plain) = match &flat {
                    Some(flat) => {
                        let (mut first, mut pitch) = (std::ptr::null_mut(), 0);
                        flat.Lock2D(&mut first, &mut pitch).map_err(text)?;
                        (first, pitch as isize, None)
                    }
                    None => {
                        let buffer = read.ConvertToContiguousBuffer().map_err(text)?;
                        let mut data = std::ptr::null_mut();
                        buffer.Lock(&mut data, None, None).map_err(text)?;
                        let first = if self.stride < 0 { data.offset(-(self.stride as isize) * (self.height as isize - 1)) } else { data };
                        (first, self.stride as isize, Some(buffer))
                    }
                };
                let mut rgba = Vec::with_capacity((self.width * self.height * 4) as usize);
                for row in 0..self.height as isize {
                    let line = std::slice::from_raw_parts(first.offset(row * pitch), self.width as usize * 4);
                    rgba.extend(line.as_chunks::<4>().0.iter().flat_map(|[b, g, r, _]| [*r, *g, *b, 255]));
                }
                match (flat, plain) {
                    (Some(flat), _) => flat.Unlock2D().map_err(text)?,
                    (_, Some(plain)) => plain.Unlock().map_err(text)?,
                    _ => {}
                }
                let image = RgbaImage::from_raw(self.width, self.height, rgba).ok_or("the frame is truncated")?;
                return Ok(Some((time, image)));
            }
        }
    }
}

/// The first frame of a video, and its length in milliseconds (read to the end when the file does not tell it).
pub fn probe(path: &Path) -> Result<(RgbaImage, u64), String> {
    let mut frames = Frames::open(path, None)?;
    let duration = frames.duration();
    let (_, first) = frames.next()?.ok_or("the video has no frame")?;
    let duration = match duration {
        Some(duration) => duration,
        None => last_frame(path)?,
    };
    Ok((first, (duration / 10_000) as u64))
}

/// When the last frame shows, read without decoding: a file cut short by a crash does not tell its length.
fn last_frame(path: &Path) -> Result<i64, String> {
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).map_err(text)?;
        reader.SetStreamSelection(ALL_STREAMS, false).map_err(text)?;
        reader.SetStreamSelection(VIDEO_STREAM, true).map_err(text)?;
        let mut last = 0;
        loop {
            let (mut flags, mut time, mut read) = (0, 0, None);
            reader.ReadSample(VIDEO_STREAM, 0, None, Some(&mut flags), Some(&mut time), Some(&mut read)).map_err(text)?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(last);
            }
            if read.is_some() {
                last = time;
            }
        }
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
    let (w, h) = (width.min(u16::MAX as u32) as u16, height.min(u16::MAX as u32) as u16);
    let file = BufWriter::new(File::create(to).map_err(|error| error.to_string())?);
    let mut encoder = gif::Encoder::new(file, w, h, &[]).map_err(|error| error.to_string())?;
    encoder.set_repeat(gif::Repeat::Infinite).map_err(|error| error.to_string())?;
    let speed = (30 - (options.quality.clamp(1, 100) as i32 - 1) * 29 / 99).clamp(1, 30);
    // Centiseconds, the GIF's unit; each frame's delay is rounded so that the total stays on time.
    let step = 100.0 / options.fps.max(1) as f64;
    let (mut due, mut shown) = (0.0f64, 0u64);
    let mut previous: Option<RgbaImage> = None;
    let mut pending: Option<RgbaImage> = None;
    let mut write = |image: RgbaImage, delay: u16, previous: &mut Option<RgbaImage>| -> Result<(), String> {
        let mut pixels = image.clone().into_raw();
        if let (true, Some(before)) = (options.optimize, previous.as_ref()) {
            for (pixel, old) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(before.as_raw().as_chunks::<4>().0) {
                if pixel.iter().zip(old).take(3).all(|(a, b)| a.abs_diff(*b) <= 2) {
                    pixel[3] = 0;
                }
            }
        }
        let mut frame = gif::Frame::from_rgba_speed(w, h, &mut pixels, speed);
        frame.delay = delay.max(2);
        frame.dispose = gif::DisposalMethod::Keep;
        encoder.write_frame(&frame).map_err(|error| error.to_string())?;
        *previous = Some(image);
        Ok(())
    };
    // A frame counts for the time it is due when it shows less than half a centisecond before.
    while let Some((_, image)) = frames.next_from(((due - 0.5) * 100_000.0) as i64)? {
        if let Some(before) = pending.replace(image) {
            let delay = (due.round() as u64).saturating_sub(shown);
            shown += delay;
            write(before, delay as u16, &mut previous)?;
        }
        due += step;
    }
    if let Some(last) = pending {
        write(last, step.round() as u16, &mut previous)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 s test video: a white square crossing a dark frame, and a 440 Hz tone.
    fn record(path: &Path, size: (u32, u32), finish: bool) {
        let source = (640, 360);
        let mut writer = Writer::create(path, source, size, 30, &[2]).unwrap();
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
                    let value = ((n as f64 * 440.0 * std::f64::consts::TAU / RATE as f64).sin() * 8000.0) as i16;
                    [value, value]
                })
                .collect();
            writer.audio(0, &tone, index * SECOND / 30).unwrap();
        }
        if finish {
            writer.finish().unwrap();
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
        let (raw, small, animated) = (folder.join("raw.mp4"), folder.join("small.mp4"), folder.join("a.gif"));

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

        gif(&raw, &animated, GifOptions { fps: 10, width: 320, optimize: true, quality: 80 }).unwrap();
        let decoder = gif::DecodeOptions::new().read_info(File::open(&animated).unwrap()).unwrap();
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
    fn a_recording_cut_short_can_still_be_read() {
        let folder = std::env::temp_dir().join(format!("keenshot-crash-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let raw = folder.join("raw.mp4");
        record(&raw, (640, 360), false); // dropped without `finish`, as a crash would leave it
        let (frames, _, last) = count(&raw);
        assert!(frames > 0, "nothing recovered");
        assert!((last_frame(&raw).unwrap() - last).abs() < SECOND / 30, "the length read without decoding");
        println!("recovered {frames} of 60 frames");
        std::fs::remove_dir_all(folder).unwrap();
    }
}

