//! A capture dressed by the preset the settings apply to every capture. The hidden window of the thumbnails
//! draws it with the editor's own code (`src/editor/style.ts`), so a capture looks the same as in the editor;
//! the core hands it the shot and waits for the result.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use image::RgbaImage;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::editor::Look;
use crate::settings::Settings;

/// How long the core waits for the dressed capture before delivering it as it was.
const WAIT: Duration = Duration::from_secs(5);

/// How a capture leaves: as it is, or dressed by the preset; a window keeps its own corners and shadow shape.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dress {
    Plain,
    Capture,
    Window,
}

impl Dress {
    /// The preset dresses a capture, unless Shift was held (`plain`) or no preset is chosen.
    pub fn of(settings: &Settings, plain: bool, window: bool) -> Dress {
        match (plain || settings.style_preset.is_none(), window) {
            (true, _) => Dress::Plain,
            (false, false) => Dress::Capture,
            (false, true) => Dress::Window,
        }
    }
}

/// A capture dressed, the plain one under it, and the look it wears, for the editor.
pub struct Dressed {
    pub image: RgbaImage,
    pub plain: Arc<RgbaImage>,
    pub look: Look,
}

struct Job {
    id: u64,
    image: Arc<RgbaImage>,
    reply: mpsc::Sender<Option<(RgbaImage, String)>>,
}

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

#[derive(Serialize, Clone)]
struct Request {
    id: u64,
    preset: String,
    scale: f64,
    window: bool,
    shuffle: bool,
}

/// Asks the thumbnails' window to dress `image`, shot on a screen of `scale`. `Err` gives the capture back
/// as it was: no preset, no answer in time, or a preset that no longer exists.
/// Never call it from the main thread: the answer comes through it.
pub fn dress(
    app: &AppHandle,
    image: RgbaImage,
    scale: f64,
    how: Dress,
    settings: &Settings,
) -> Result<Dressed, RgbaImage> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let Some(preset) = settings
        .style_preset
        .clone()
        .filter(|_| how != Dress::Plain)
    else {
        return Err(image);
    };
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let plain = Arc::new(image);
    let (reply, answer) = mpsc::channel();
    JOBS.lock().unwrap().push(Job {
        id,
        image: plain.clone(),
        reply,
    });
    let request = Request {
        id,
        preset,
        scale,
        window: how == Dress::Window,
        shuffle: settings.style_shuffle,
    };
    let start = std::time::Instant::now();
    let result = match app.emit_to("thumbs", "style:job", &request) {
        Ok(()) => answer.recv_timeout(WAIT).unwrap_or_else(|error| {
            eprintln!("style: {error}");
            None
        }),
        Err(error) => {
            eprintln!("style: {error}");
            None
        }
    };
    JOBS.lock().unwrap().retain(|job| job.id != id);
    crate::commands::trace(format_args!(
        "style {id} {:?} {:.0} ms",
        result.as_ref().map(|(image, _)| image.dimensions()),
        start.elapsed().as_secs_f64() * 1000.0
    ));
    match result {
        Some((image, style)) => Ok(Dressed {
            image,
            plain,
            look: Look {
                preset: Some(request.preset),
                style: Some(style),
                scale: Some(scale),
            },
        }),
        None => Err(Arc::unwrap_or_clone(plain)),
    }
}

/// The shot of job `id`: width and height as little-endian `u32`, then RGBA.
pub fn source(id: u64) -> Result<Vec<u8>, String> {
    let image = JOBS
        .lock()
        .unwrap()
        .iter()
        .find(|job| job.id == id)
        .map(|job| job.image.clone())
        .ok_or("this capture is gone")?;
    Ok(raw(&image))
}

/// The answer to job `id`: the dressed image and its look, or `None` when the UI could not dress it.
pub fn answer(id: u64, result: Option<(RgbaImage, String)>) {
    if let Some(job) = JOBS.lock().unwrap().iter().find(|job| job.id == id) {
        let _ = job.reply.send(result);
    }
}

/// An image as the UI reads it: width and height as little-endian `u32`, then RGBA.
pub fn raw(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(8 + image.as_raw().len());
    bytes.extend(image.width().to_le_bytes());
    bytes.extend(image.height().to_le_bytes());
    bytes.extend(image.as_raw());
    bytes
}

/// The desktop's wallpaper for a background, or one pixel of the desktop's colour when there is none.
pub fn wallpaper() -> Vec<u8> {
    raw(&crate::shell::wallpaper())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_or_no_preset_leaves_a_capture_plain() {
        let mut settings = Settings::default();
        assert_eq!(
            Dress::of(&settings, false, false),
            Dress::Plain,
            "no preset"
        );
        settings.style_preset = Some("default".into());
        assert_eq!(Dress::of(&settings, false, false), Dress::Capture);
        assert_eq!(Dress::of(&settings, false, true), Dress::Window);
        assert_eq!(
            Dress::of(&settings, true, false),
            Dress::Plain,
            "Shift held"
        );
    }

    #[test]
    fn raw_starts_with_the_size() {
        let bytes = raw(&RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 4])));
        assert_eq!(&bytes[..8], &[3, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(bytes.len(), 8 + 3 * 2 * 4);
        assert_eq!(&bytes[8..12], &[1, 2, 3, 4]);
    }
}
