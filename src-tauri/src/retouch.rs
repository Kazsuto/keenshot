//! The video retouch: one window per video (`Retouch.tsx`), which shortens it, makes it lighter or turns it
//! into a GIF. The result replaces the video, which goes to the recycle bin, or goes next to it; either way
//! it shows as a recording's thumbnail.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, WebviewWindow};

use crate::media::{self, Cut, GifOptions, Sound, SCREEN_BPP, SECOND};
use crate::{settings, shell, surfaces, text, thumbs};

pub(crate) mod studio;

/// The video files the retouch opens: those Media Foundation reads on Windows 11.
pub const VIDEOS: [&str; 7] = ["mp4", "m4v", "mov", "wmv", "avi", "mkv", "webm"];

pub fn is_video(path: &Path) -> bool {
    shell::has_extension(path, &VIDEOS)
}

/// Imports have no trusted recording roles. Keep the reader's stream IDs
/// even if the editor reorders tracks or the file has only one mixed track.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn project_levels(path: &Path) -> Result<Vec<media::TrackLevel>, String> {
    Ok(media::project_streams(path)?
        .into_iter()
        .map(|stream| media::TrackLevel {
            stream,
            percent: 100,
        })
        .collect())
}

struct Doc {
    label: String,
    file: PathBuf,
    /// The recording's thumbnail the video came from: the result goes back to it.
    thumb: Option<u64>,
    /// Width, height, frames per second and sound, read when the window asks for them.
    probed: Option<(u32, u32, f64, bool)>,
}

static DOCS: Mutex<Vec<Doc>> = Mutex::new(Vec::new());

/// The window's size in logical pixels, and the smallest it may get.
const SIZE: (f64, f64) = (960.0, 660.0);
const SMALLEST: (f64, f64) = (760.0, 520.0);

/// Opens a retouch window on the video `file`, centred on the screen under the pointer.
pub fn open(app: &AppHandle, file: PathBuf, thumb: Option<u64>) -> Result<(), String> {
    static OPENED: AtomicU64 = AtomicU64::new(0);
    let label = format!("retouch-{}", OPENED.fetch_add(1, Ordering::SeqCst));
    crate::commands::trace(format_args!(
        "retouch_open {label} {} thumb={thumb:?}",
        file.display()
    ));
    DOCS.lock().unwrap().push(Doc {
        label: label.clone(),
        file,
        thumb,
        probed: None,
    });
    let size = |_, room: (f64, f64)| {
        (
            SIZE.0.min(room.0).max(SMALLEST.0),
            SIZE.1.min(room.1).max(SMALLEST.1),
        )
    };
    surfaces::open_plain(app, &label, "retouch", SMALLEST, false, size, forget)
        .map_err(text)
        .inspect_err(|_| forget(app, &label))
}

pub(crate) fn preview(label: &str, path: &Path) -> bool {
    with(label, |doc| doc.file == path).unwrap_or(false)
}

/// The window `label` closed: its thumbnail may close itself again.
fn forget(app: &AppHandle, label: &str) {
    let mut docs = DOCS.lock().unwrap();
    let Some(index) = docs.iter().position(|doc| doc.label == label) else {
        return;
    };
    let doc = docs.remove(index);
    drop(docs);
    if let Some(id) = doc.thumb {
        thumbs::edited(app, id);
    }
}

fn with<T>(label: &str, read: impl FnOnce(&mut Doc) -> T) -> Result<T, String> {
    DOCS.lock()
        .unwrap()
        .iter_mut()
        .find(|doc| doc.label == label)
        .map(read)
        .ok_or("this retouch is closed".into())
}

/// What the window shows of its video before any change.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    path: PathBuf,
    name: String,
    bytes: u64,
    width: u32,
    height: u32,
    fps: f64,
    duration_ms: u64,
    sound: bool,
    /// From a thumbnail: the result goes back to it rather than to a folder.
    thumb: bool,
}

pub fn info(label: &str) -> Result<Info, String> {
    let (file, thumb) = with(label, |doc| (doc.file.clone(), doc.thumb.is_some()))?;
    let mut frames = media::Frames::open(&file, None)?;
    // A file whose pictures do not decode (VP9 WebM files, on some PCs) says so now, not after the work.
    frames.next_bgra(0)?.ok_or("the video has no picture")?;
    let duration = frames.length(&file)?;
    let sound = media::has_sound(&file);
    with(label, |doc| {
        doc.probed = Some((frames.width, frames.height, frames.fps, sound))
    })?;
    Ok(Info {
        name: file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        bytes: fs::metadata(&file).map_or(0, |meta| meta.len()),
        width: frames.width,
        height: frames.height,
        fps: frames.fps,
        duration_ms: (duration / 10_000) as u64,
        sound,
        thumb,
        path: file,
    })
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    High,
    Medium,
    Low,
}

impl Quality {
    /// Bits per pixel and frame of the video.
    pub(crate) fn bpp(self) -> f64 {
        SCREEN_BPP
            * match self {
                Quality::High => 1.0,
                Quality::Medium => 0.5,
                Quality::Low => 0.25,
            }
    }

    /// The care given to a GIF's colors.
    fn gif(self) -> u8 {
        match self {
            Quality::High => 90,
            Quality::Medium => 60,
            Quality::Low => 30,
        }
    }
}

/// What the user set: the part kept, in milliseconds, the size as a share of the video's (at most 1), the
/// quality, the sound and its volume (1 keeps it), and whether a GIF comes out instead of an MP4.
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    start_ms: u64,
    end_ms: u64,
    scale: f64,
    quality: Quality,
    sound: Sound,
    volume: f32,
    gif: bool,
    /// Whether the window closes after a copy; `None` when the user did not choose. A replacement always closes it.
    #[serde(default)]
    close: Option<bool>,
}

/// The size of the result: `scale` of the video's, even sides.
pub(crate) fn target((width, height): (u32, u32), scale: f64) -> (u32, u32) {
    let even = |length: u32| ((length as f64 * scale.clamp(0.05, 1.0)).round() as u32 & !1).max(2);
    (even(width), even(height))
}

/// The weight of the result in bytes, before it is made. An MP4's follows the bit rates it is written at;
/// a GIF's is a rough guess.
pub fn estimate(app: &AppHandle, label: &str, request: Request) -> Result<u64, String> {
    let (width, height, fps, sound) =
        with(label, |doc| doc.probed)?.ok_or("the video is not read yet")?;
    let size = target((width, height), request.scale);
    let seconds = request.end_ms.saturating_sub(request.start_ms) as f64 / 1000.0;
    if request.gif {
        let settings = settings::get(app);
        let fps = u32::from(settings.gif_fps);
        return Ok(gif_weight(size, seconds, fps, settings.gif_optimize));
    }
    let video =
        media::bitrate(size, (fps.round() as u32).max(1), request.quality.bpp()) as f64 / 8.0;
    let audio = match (sound, request.sound) {
        (false, _) | (_, Sound::Off) => 0,
        (true, Sound::Mono) => media::aac_bytes(1),
        (true, Sound::Keep) => media::aac_bytes(2),
    };
    Ok(((video + audio as f64) * seconds) as u64)
}

fn gif_weight((width, height): (u32, u32), seconds: f64, fps: u32, optimize: bool) -> u64 {
    // ponytail: bytes per pixel and frame measured on screen recordings; encode a second of it if the guess must be closer.
    let per_pixel = if optimize { 0.1 } else { 0.45 };
    let frames = seconds * f64::from(fps);
    (width as f64 * height as f64 * frames * per_pixel) as u64
}

/// Where the result goes: in place of the video, or next to it (beside its thumbnail for a recording).
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Replace,
    Beside,
}

/// Makes the result, puts it where `place` says, shows it as a thumbnail and closes the window. Returns the file.
pub fn output(
    app: &AppHandle,
    window: &WebviewWindow,
    request: Request,
    place: Place,
) -> Result<PathBuf, String> {
    let (file, thumb, probed) = with(window.label(), |doc| {
        (doc.file.clone(), doc.thumb, doc.probed)
    })?;
    let (width, height, ..) = probed.ok_or("the video is not read yet")?;
    crate::commands::trace(format_args!(
        "retouch_output {} {request:?} {place:?}",
        window.label()
    ));
    if request.end_ms <= request.start_ms {
        return Err("nothing is kept".into());
    }
    let stem = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("KeenShot")
        .to_string();
    let work = thumbs::temp().join(format!("retouch-{}", crate::history::now_id()));
    fs::create_dir_all(&work).map_err(text)?;
    let size = target((width, height), request.scale);
    let mut cut = Cut {
        start: request.start_ms as i64 * SECOND / 1000,
        end: request.end_ms as i64 * SECOND / 1000,
        width: if size.0 >= width { 0 } else { size.0 },
        bpp: request.quality.bpp(),
        sound: request.sound,
        volume: request.volume.clamp(0.0, 4.0),
    };
    let made = match request.gif {
        true => {
            // The GIF comes from a silent MP4 of the part, at a quality that leaves the colors to the GIF.
            let gif = work.join(format!("{stem}.gif"));
            let part = work.join("part.mp4");
            (cut.bpp, cut.sound) = (SCREEN_BPP, Sound::Off);
            media::cut(&file, &part, &cut)?;
            let settings = settings::get(app);
            let options = GifOptions {
                fps: settings.gif_fps as u32,
                width: 0,
                optimize: settings.gif_optimize,
                quality: request.quality.gif(),
            };
            media::gif(&part, &gif, options)?;
            gif
        }
        false => {
            let mp4 = work.join(format!("{stem}.mp4"));
            media::cut(&file, &mp4, &cut)?;
            mp4
        }
    };
    let (poster, duration) = media::probe(&if request.gif {
        work.join("part.mp4")
    } else {
        made.clone()
    })?;
    let delivered = match (thumb, place) {
        (Some(id), Place::Replace) => {
            // The file the user saved is replaced too; a recording never saved keeps its result in the temporary folder.
            let saved = thumbs::saved(app, id).filter(|saved| saved.exists());
            let file = match &saved {
                Some(saved) => replace(saved, &made)?,
                None => made,
            };
            thumbs::replace_recording(app, id, file.clone(), saved.is_some(), poster, duration);
            file
        }
        (Some(_), Place::Beside) => {
            thumbs::add_recording(app, made.clone(), None, poster, duration, false);
            made
        }
        (None, place) => {
            let target = match place {
                Place::Replace => replace(&file, &made)?,
                Place::Beside => thumbs::save_named(
                    file.parent().ok_or("no folder")?,
                    &made.file_name().unwrap_or_default().to_string_lossy(),
                    |path| move_file(&made, path),
                )?,
            };
            let id = thumbs::add_recording(app, target.clone(), None, poster, duration, false);
            thumbs::set_saved(app, id, &target);
            target
        }
    };
    // The result may stay in `work`, which the next launch empties.
    cleanup(&work, request.gif);
    crate::commands::trace(format_args!(
        "retouch_done {} {} bytes",
        delivered.display(),
        fs::metadata(&delivered).map_or(0, |meta| meta.len())
    ));
    if matches!(place, Place::Beside) {
        settings::remember_video(app, request.gif, request.close);
        let close = request.close.or(settings::get(app).video_close);
        if close == Some(false) {
            return Ok(delivered);
        }
    }
    window.destroy().map_err(text)?;
    Ok(delivered)
}

fn cleanup(work: &Path, gif: bool) {
    if gif {
        let _ = fs::remove_file(work.join("part.mp4"));
    }
}

/// Puts `made` in place of `original`, which goes to the recycle bin: under the original's name, with the
/// extension of `made` when the format changed. The result reaches the folder first, so a failure loses nothing.
fn replace(original: &Path, made: &Path) -> Result<PathBuf, String> {
    replace_with(original, made, shell::recycle)
}

fn replace_with(
    original: &Path,
    made: &Path,
    recycle: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let folder = original.parent().ok_or("no folder")?;
    let name = original.with_extension(made.extension().unwrap_or_default());
    let target = thumbs::save_staged(
        folder,
        &name.file_name().unwrap_or_default().to_string_lossy(),
        |part| {
            // Keep the result in the work folder until publication succeeds too.
            crate::link_or_copy(made, part)?;
            recycle(original)
        },
        true,
    )?;
    let _ = fs::remove_file(made);
    Ok(target)
}

/// Moves a file, across drives too.
pub(crate) fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    crate::copy_whole(from, to)?;
    let _ = fs::remove_file(from);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_audio_offers_only_the_tracks_present() {
        let dir = std::env::temp_dir().join(format!("track-trial-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for count in [0, 1] {
            let path = dir.join(format!("{count}.mp4"));
            let size = (160, 90);
            let mut writer =
                media::Writer::create(&path, size, size, 10, &vec![2; count], SCREEN_BPP).unwrap();
            for n in 0..5 {
                let at = n * SECOND / 10;
                writer.video(&[0; 160 * 90 * 4], at).unwrap();
                if count == 1 {
                    writer.audio(0, &[5000; 9600], at).unwrap();
                }
            }
            writer.finish().unwrap();
            let mut levels = project_levels(&path).unwrap();
            assert_eq!(levels.len(), count);
            let read = |levels: &[media::TrackLevel]| {
                media::Mix::project(&path, 0, SECOND / 2, levels)
                    .unwrap()
                    .map(|mut mix| mix.take(usize::MAX).unwrap())
            };
            if count == 0 {
                assert!(read(&levels).is_none());
                continue;
            }
            assert_eq!(levels[0].percent, 100);
            let full = read(&levels).unwrap();
            assert!(full.iter().any(|s| s.unsigned_abs() > 1000));
            levels[0].percent = 50;
            let half = read(&levels).unwrap();
            assert_eq!(half.len(), full.len());
            for (s, t) in full.iter().zip(half) {
                assert!((i32::from(*s) - 2 * i32::from(t)).abs() <= 1);
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tour_refused_move_after_recycling_keeps_a_durable_edit() {
        let root = std::env::temp_dir().join(format!("replacing-{}", std::process::id()));
        let folder = root.join("saved");
        fs::create_dir_all(&folder).unwrap();
        let original = folder.join(format!("{}.mp4", "a".repeat(250)));
        let made = root.join("work.mp4");
        fs::write(&made, b"edited").unwrap();
        fs::write(&original, b"original").unwrap();
        let recycled = root.join("bin.mp4");
        let failed = replace_with(&original, &made, |old| {
            fs::rename(old, &recycled).unwrap();
            // The numbered alternative would exceed the volume's component limit.
            fs::write(old, b"concurrent").unwrap();
            Ok(())
        });
        assert!(failed.is_err());
        assert_eq!(fs::read(recycled).unwrap(), b"original");
        assert_eq!(fs::read(&original).unwrap(), b"concurrent");
        fs::remove_file(made).unwrap();
        let durable = fs::read_dir(&folder).unwrap().flatten().any(|e| {
            fs::read(e.path().join(original.file_name().unwrap()))
                .is_ok_and(|bytes| bytes == b"edited")
        });
        fs::remove_dir_all(root).unwrap();
        assert!(durable, "only the work file survived");
    }

    #[test]
    fn review_retouch_preview_belongs_to_its_open_document() {
        let path = std::env::temp_dir().join("example.mp4");
        let label = "retouch-test";
        DOCS.lock().unwrap().push(Doc {
            label: label.into(),
            file: path.clone(),
            thumb: None,
            probed: None,
        });
        assert!(preview(label, &path));
        assert!(!preview("retouch-other", &path));
        assert!(!preview(label, &path.with_extension("webm")));
        DOCS.lock().unwrap().retain(|doc| doc.label != label);
        assert!(!preview(label, &path));
    }

    #[test]
    fn files_only_gif_cleanup_removes_the_intermediate() {
        let work = std::env::temp_dir().join(format!("retouch-{}", std::process::id()));
        fs::create_dir(&work).unwrap();
        let mp4 = work.join("part.mp4");
        let gif = work.join("part.gif");
        fs::write(&mp4, b"video").unwrap();
        cleanup(&work, false);
        assert_eq!(fs::read(&mp4).unwrap(), b"video");
        fs::write(&gif, b"animation").unwrap();
        cleanup(&work, true);
        assert!(!mp4.exists());
        assert_eq!(fs::read(&gif).unwrap(), b"animation");
        fs::remove_dir_all(work).unwrap();
    }

    #[test]
    fn the_result_is_even_and_never_larger() {
        assert_eq!(target((1920, 1080), 0.5), (960, 540));
        assert_eq!(target((1366, 767), 1.0), (1366, 766));
        assert_eq!(target((1000, 600), 2.0), (1000, 600));
        assert_eq!(target((1001, 601), 0.25), (250, 150));
    }
}
