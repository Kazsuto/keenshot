//! The image editor: one window per image (`Editor.tsx`). The core keeps each window's image until the
//! window closes, and turns the flat image the UI sends back into a copy, a file or a thumbnail.
//! Nothing is written to disk before one of those outputs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use image::RgbaImage;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

pub(super) mod file_drop;

use crate::output::Format;
use crate::settings::ImageAction;
use crate::{settings, shell, surfaces, text, thumbs};

/// The image an editor opens.
pub enum Image {
    /// Pixels the core holds: a capture or a thumbnail.
    Raw(Arc<RgbaImage>),
    /// An image file, decoded by the web view, which reads every format KeenShot writes.
    File(PathBuf),
    /// None yet: the empty editor, where a file dropped, picked or pasted opens in an editor of its own.
    Empty,
}

struct Doc {
    label: String,
    image: Image,
    /// The thumbnail the image came from: "Done" puts the result back into it.
    thumb: Option<u64>,
    /// Application and window title the capture was taken from, for the name of a saved file.
    source: (String, String),
    look: Look,
    /// A capture taken from the editor, waiting for its page to fetch it.
    added: Option<Arc<RgbaImage>>,
    /// The feedback its notes went to (`feedback.rs`), 0 for none: an agent's replies reach this editor.
    feedback: u64,
}

/// The look the editor opens with: a preset's (by its id in the UI's store), or one already worn (JSON);
/// and the scale of the capture's screen, which sizes the look as it was, or will be, on the capture.
#[derive(Serialize, Default, Clone)]
pub struct Look {
    pub preset: Option<String>,
    pub style: Option<String>,
    pub scale: Option<f64>,
}

static DOCS: Mutex<Vec<Doc>> = Mutex::new(Vec::new());
/// The editor that asked for a new capture, hidden while the area is chosen.
static TARGET: Mutex<Option<String>> = Mutex::new(None);

/// The extension of a KeenShot project, which the editor opens with its annotations still editable (`FORMAT.md`).
pub const PROJECT: &str = "keenshot";

pub fn is_project(path: &Path) -> bool {
    shell::has_extension(path, &[PROJECT])
}

/// Room the editor's bars and the canvas padding take around the image, in logical pixels, with a margin.
const CHROME: (f64, f64) = (2.0 * 36.0, 2.0 * 56.0 + 2.0 * 36.0);
const SMALLEST: (f64, f64) = (720.0, 480.0);

/// Opens an editor window on `image`, centred on the screen under the pointer, as large as the image
/// shows at 100 % within nine tenths of that screen.
pub fn open(
    app: &AppHandle,
    image: Image,
    thumb: Option<u64>,
    source: (String, String),
    look: Look,
) -> Result<(), String> {
    static OPENED: AtomicU64 = AtomicU64::new(0);
    let label = format!("editor-{}", OPENED.fetch_add(1, Ordering::SeqCst));
    let pixels = match &image {
        Image::Raw(image) => Some(image.dimensions()),
        Image::File(path) => image::ImageReader::open(path)
            .ok()
            .and_then(|reader| reader.with_guessed_format().ok())
            .and_then(|reader| reader.into_dimensions().ok()),
        Image::Empty => None,
    };
    // The empty editor takes the files dropped on it from Windows, with their paths; an editor takes them in its page.
    let empty = matches!(image, Image::Empty);
    crate::commands::trace(format_args!(
        "editor_open {label} {pixels:?} thumb={thumb:?}"
    ));
    DOCS.lock().unwrap().push(Doc {
        label: label.clone(),
        image,
        thumb,
        source,
        look,
        added: None,
        feedback: 0,
    });
    let (width, height) = pixels.unwrap_or((1280, 800));
    let size = |scale: f64, room: (f64, f64)| {
        (
            (width as f64 / scale + CHROME.0).clamp(SMALLEST.0, room.0.max(SMALLEST.0)),
            (height as f64 / scale + CHROME.1).clamp(SMALLEST.1, room.1.max(SMALLEST.1)),
        )
    };
    // HTML drops: an image dropped on an edge joins the canvas.
    surfaces::open_plain(app, &label, "editor", SMALLEST, empty, size, forget)
        .map_err(text)
        .inspect_err(|_| forget(app, &label))
}

/// The empty editor: no image until one is dropped on it, picked or pasted (`fill`).
pub fn open_empty(app: &AppHandle) -> Result<(), String> {
    open(
        app,
        Image::Empty,
        None,
        Default::default(),
        Default::default(),
    )
}

/// What the empty editor opens, by its extension: an image, a project or a video.
fn opens(path: &Path) -> bool {
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    if crate::retouch::studio::descriptor(path) {
        return true;
    }
    shell::is_image(path) || is_project(path) || crate::retouch::is_video(path)
}

/// A file dropped on empty editor `label` opens in an editor of its own, which takes its place. One on a network
/// share is refused unread, as on the command line; a file KeenShot does not open is refused in the page.
fn dropped(app: &AppHandle, label: &str, path: Option<PathBuf>) {
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    if label == "history" {
        let opened = path.is_some_and(|path| crate::retouch::studio::open_file(app, path).is_ok());
        let _ = app.emit_to(label, "history:drop", opened);
        return;
    }
    let Some(path) = path else {
        let _ = app.emit_to(label, "editor:refused", ());
        return;
    };
    if !crate::links::on_this_pc(&path) {
        return surfaces::toast(app, "networkFile");
    }
    let opened = match opens(&path) && file_drop::regular_file(&path) {
        true => open_path(app, path)
            .inspect_err(|error| eprintln!("drop: {error}"))
            .is_ok(),
        false => false,
    };
    match (opened, app.get_webview_window(label)) {
        (true, Some(window)) => {
            let _ = window.destroy();
        }
        (false, _) => {
            let _ = app.emit_to(label, "editor:refused", ());
        }
        (true, None) => {}
    }
}

/// The empty editor `window` opens the file the user picks, or the clipboard's image, in an editor of its own,
/// and closes; it stays when the user cancels or the clipboard holds no image.
pub fn fill(app: &AppHandle, window: &WebviewWindow, from: &str) -> Result<(), String> {
    if !with(window.label(), |doc| matches!(doc.image, Image::Empty))? {
        return Err("this editor has an image".into());
    }
    let opened = match from {
        "file" => pick(app)?,
        "clipboard" => clipboard(app)?,
        _ => return Err(format!("cannot fill the editor from {from}")),
    };
    if opened {
        window.destroy().map_err(text)?;
    }
    Ok(())
}

/// The editor `label` closed: its image goes, and its thumbnail may close itself again.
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

fn with<T>(label: &str, read: impl FnOnce(&Doc) -> T) -> Result<T, String> {
    DOCS.lock()
        .unwrap()
        .iter()
        .find(|doc| doc.label == label)
        .map(read)
        .ok_or("this editor is closed".into())
}

/// Editor `label`'s notes went to feedback `id`, or it opened them again.
pub fn link(label: &str, id: u64) {
    if let Some(doc) = DOCS
        .lock()
        .unwrap()
        .iter_mut()
        .find(|doc| doc.label == label)
    {
        doc.feedback = id;
    }
}

/// The editors open on feedback `id`.
pub fn on_feedback(id: u64) -> Vec<String> {
    DOCS.lock()
        .unwrap()
        .iter()
        .filter(|doc| doc.feedback == id)
        .map(|doc| doc.label.clone())
        .collect()
}

/// Application and window title editor `label`'s capture was taken from, empty when unknown.
pub fn source(label: &str) -> Result<(String, String), String> {
    with(label, |doc| doc.source.clone())
}

/// What the UI needs before the image: whether it comes as a file to decode, and from a thumbnail.
#[derive(Serialize)]
pub struct Info {
    file: bool,
    /// The file is a KeenShot project, not an image.
    project: bool,
    thumb: bool,
    /// No image: the empty editor.
    empty: bool,
    #[serde(flatten)]
    look: Look,
}

pub fn info(label: &str) -> Result<Info, String> {
    with(label, |doc| Info {
        file: matches!(doc.image, Image::File(_)),
        project: matches!(&doc.image, Image::File(path) if is_project(path)),
        thumb: doc.thumb.is_some(),
        empty: matches!(doc.image, Image::Empty),
        look: doc.look.clone(),
    })
}

/// The editor's image: width and height as little-endian `u32` then the RGBA pixels, or the bytes of its file.
pub fn image(label: &str) -> Result<Vec<u8>, String> {
    let image = with(label, |doc| match &doc.image {
        Image::Raw(image) => Some(Ok(image.clone())),
        Image::File(path) => Some(Err(path.clone())),
        Image::Empty => None,
    })?;
    match image.ok_or("this editor has no image")? {
        Ok(image) => Ok(crate::style::raw(&image)),
        Err(path) => std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display())),
    }
}

/// A new capture for editor `window`: the editor hides while the area is chosen, and the capture comes back
/// into it (`add_capture`), or the editor simply shows again if the selection is cancelled (`selection_over`).
pub fn capture_into(app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    // No selection opens while a recording, a scrolling capture or another selection runs: the editor stays,
    // or nothing would show it again.
    if crate::record::busy() || crate::scroll::busy() || surfaces::selecting() {
        return Err("a capture is in progress".into());
    }
    *TARGET.lock().unwrap() = Some(window.label().to_string());
    window.hide().map_err(text)?;
    surfaces::show_overlays(app, surfaces::Start::Editor).map_err(text)
}

/// The editor waiting for the capture of the selection that ends, if any.
pub fn take_target() -> Option<String> {
    TARGET.lock().unwrap().take()
}

/// The selection was cancelled: the editor that asked for it shows again.
pub fn selection_over(app: &AppHandle) {
    if let Some(window) = take_target().and_then(|label| app.get_webview_window(&label)) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The capture an editor asked for: kept for its page, which is told to fetch it (`added`), and the editor shows again.
pub fn add_capture(
    app: &AppHandle,
    label: &str,
    image: RgbaImage,
    scale: f64,
) -> Result<(), String> {
    let image = crate::output::finish(image, scale, &settings::get(app));
    let found = DOCS
        .lock()
        .unwrap()
        .iter_mut()
        .find(|doc| doc.label == label)
        .map(|doc| doc.added = Some(Arc::new(image)))
        .is_some();
    let window = app
        .get_webview_window(label)
        .filter(|_| found)
        .ok_or("this editor is closed")?;
    window.show().map_err(text)?;
    let _ = window.set_focus();
    app.emit_to(label, "editor:capture", ()).map_err(text)
}

/// The capture waiting for editor `label`: width and height as little-endian `u32` then RGBA.
pub fn added(label: &str) -> Result<Vec<u8>, String> {
    let image = DOCS
        .lock()
        .unwrap()
        .iter_mut()
        .find(|doc| doc.label == label)
        .and_then(|doc| doc.added.take());
    image
        .map(|image| crate::style::raw(&image))
        .ok_or("no capture is waiting".into())
}

/// Saves editor `window`'s project (`FORMAT.md`) where the user chooses. Returns the file written, if any.
pub fn save_project(
    app: &AppHandle,
    window: &WebviewWindow,
    project: &[u8],
) -> Result<Option<PathBuf>, String> {
    let source = with(window.label(), |doc| doc.source.clone())?;
    let name = crate::output::name_for(&settings::get(app), source);
    let name = Path::new(&name).with_extension(PROJECT);
    let Some(path) = shell::save_file_dialog(&name.to_string_lossy(), PROJECT) else {
        return Ok(None);
    };
    write_project(&path, project)?;
    crate::commands::trace(format_args!(
        "editor_project {} {} bytes",
        window.label(),
        project.len()
    ));
    Ok(Some(path))
}

/// Writes project `project` to `path` whole or not at all: a save that fails leaves the file there as it was.
fn write_project(path: &Path, project: &[u8]) -> Result<(), String> {
    crate::write_whole(path, project).map_err(|error| format!("{}: {error}", path.display()))
}

/// The capture of an area, straight into an editor, wearing the preset of every capture unless Shift was
/// held (`plain`). Nothing is copied or saved.
pub fn open_capture(
    app: &AppHandle,
    image: RgbaImage,
    scale: f64,
    plain: bool,
) -> Result<(), String> {
    let settings = settings::get(app);
    let image = crate::output::finish(image, scale, &settings);
    let scale = if settings.downscale {
        scale.min(1.0)
    } else {
        scale
    };
    let dressed = crate::style::Dress::of(&settings, plain, false) != crate::style::Dress::Plain;
    let look = Look {
        preset: settings.style_preset.filter(|_| dressed),
        style: None,
        scale: Some(scale),
    };
    open(
        app,
        Image::Raw(Arc::new(image)),
        None,
        surfaces::source(),
        look,
    )
}

/// Asks for an image or a video file and opens it, a video in the retouch.
pub fn open_file_dialog(app: &AppHandle) -> Result<(), String> {
    pick(app).map(|_| ())
}

/// Asks for an image or a video file and opens it. True when one opened.
fn pick(app: &AppHandle) -> Result<bool, String> {
    match shell::pick_image(true)? {
        Some(path) => open_path(app, path).map(|()| true),
        None => Ok(false),
    }
}

/// Opens the image on the clipboard, or says there is none.
pub fn open_clipboard(app: &AppHandle) -> Result<(), String> {
    clipboard(app).map(|_| ())
}

/// Opens the image on the clipboard, or says there is none. True when an editor opened.
fn clipboard(app: &AppHandle) -> Result<bool, String> {
    let image = match shell::paste()? {
        Some(shell::Pasted::Image(image)) => Image::Raw(Arc::new(image)),
        // A file copied from a share is not read: Windows may send the user's identity to its host.
        Some(shell::Pasted::File(path)) if !crate::links::on_this_pc(&path) => {
            surfaces::toast(app, "networkFile");
            return Ok(false);
        }
        Some(shell::Pasted::File(path)) => Image::File(path),
        None => {
            surfaces::toast(app, "noImage");
            return Ok(false);
        }
    };
    open(app, image, None, Default::default(), Default::default()).map(|()| true)
}

/// The file the command line names: after `--edit`, as File Explorer's "Annotate with KeenShot" passes it, or
/// alone, the way Windows opens a file with a program. A `keenshot://` link is no file and stays out. A whole path
/// that is not on this PC is taken without looking for it: the check alone would reach its host.
pub fn file_arg(args: &[String]) -> Option<&String> {
    match args.iter().position(|arg| arg == "--edit") {
        Some(at) => args.get(at + 1),
        None => args.iter().skip(1).find(|arg| {
            let path = Path::new(arg);
            #[cfg(any(test, all(debug_assertions, feature = "studio")))]
            if crate::retouch::studio::descriptor(path) {
                return path.is_absolute();
            }
            match crate::links::on_this_pc(path) {
                true => path.is_file(),
                false => path.is_absolute(),
            }
        }),
    }
}

/// The file the command line names (`file_arg`) opens, a video in the retouch; one on a network share is refused
/// with a message, unread. A second launch hands its arguments to the running KeenShot, which comes here. False
/// when they name no file.
pub fn from_args(app: &AppHandle, args: &[String]) -> bool {
    let Some(path) = file_arg(args) else {
        return false;
    };
    let (app, path) = (app.clone(), PathBuf::from(path));
    // Windows deadlocks when a window is created from an event handler: build it on another thread.
    thread::spawn(move || {
        if !crate::links::on_this_pc(&path) {
            eprintln!("edit {}: not on a drive of this PC", path.display());
            return surfaces::toast(&app, "networkFile");
        }
        if let Err(error) = open_path(&app, path) {
            eprintln!("edit: {error}");
        }
    });
    true
}

/// Opens a file: an image or a project in the editor, a video in the retouch.
pub fn open_path(app: &AppHandle, path: PathBuf) -> Result<(), String> {
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    if crate::retouch::studio::descriptor(&path) {
        return crate::retouch::studio::open_file(app, path);
    }
    match crate::retouch::is_video(&path) {
        true => crate::retouch::open(app, path, None),
        false => open(
            app,
            Image::File(path),
            None,
            Default::default(),
            Default::default(),
        ),
    }
}

/// What the user asks of the flat image the editor sends.
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    Copy,
    Save,
    SaveAs,
    /// Back into its thumbnail, or a new capture, and the editor closes.
    Done,
    /// Dragged to another application, as a file, until the mouse button is released.
    Drag,
}

/// Sends the flat image of editor `window` where `output` says. `close`: its page closes it after a success, a
/// choice remembered with the action. `project`, the editor's project (`FORMAT.md`), is kept
/// in the history with the image that `Done` makes; nothing else takes it. Returns the file written, if any.
pub fn output(
    app: &AppHandle,
    window: &WebviewWindow,
    output: Output,
    image: RgbaImage,
    project: Option<Vec<u8>>,
    close: bool,
) -> Result<Option<PathBuf>, String> {
    let (thumb, source) = with(window.label(), |doc| (doc.thumb, doc.source.clone()))?;
    crate::commands::trace(format_args!(
        "editor_output {} {}x{}",
        window.label(),
        image.width(),
        image.height()
    ));
    match output {
        Output::Copy => {
            shell::copy_image(&image, None)?;
            settings::remember_image(app, ImageAction::Copy, close);
            Ok(None)
        }
        Output::Save => {
            let path = thumbs::save_new(app, &image, source)?;
            settings::remember_image(app, ImageAction::Save, close);
            Ok(Some(path))
        }
        Output::SaveAs => {
            let name = crate::output::name_for(&settings::get(app), source);
            let Some(path) = shell::save_dialog(&name, Format::of(Path::new(&name))) else {
                return Ok(None);
            };
            thumbs::write(app, &image, &path)?;
            settings::remember_image(app, ImageAction::Save, close);
            Ok(Some(path))
        }
        Output::Done => {
            if !thumb.is_some_and(|id| thumbs::replace(app, id, image.clone(), project.clone())) {
                thumbs::add(
                    app,
                    image,
                    crate::modes::Then::Settings,
                    source,
                    None,
                    project,
                );
            }
            window.destroy().map_err(text)?;
            Ok(None)
        }
        Output::Drag => drag(app, window.label(), image).map(|_| None),
    }
}

/// Writes the image to a file of its own in KeenShot's temporary folder and drags it out.
fn drag(app: &AppHandle, label: &str, image: RgbaImage) -> Result<(), String> {
    let format = settings::get(app).format;
    let file = thumbs::temp()
        .join(label)
        .join(format!("KeenShot.{}", format.extension()));
    thumbs::write(app, &image, &file)?;
    shell::drag_on_main(app, file, Some(thumbs::fitted(&image, thumbs::SIZE))).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::{file_arg, opens, write_project};
    use std::path::Path;

    #[test]
    fn a_project_save_that_fails_leaves_the_old_project_whole() {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            LockFileEx, FILE_SHARE_READ, FILE_SHARE_WRITE, LOCKFILE_EXCLUSIVE_LOCK,
            LOCKFILE_FAIL_IMMEDIATELY,
        };
        use windows::Win32::System::IO::OVERLAPPED;

        let folder =
            std::env::temp_dir().join(format!("keenshot-editor-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.keenshot");
        let old = vec![7u8; 4096];
        std::fs::write(&path, &old).unwrap();
        // Another program holds the project: it lets it be written but not replaced, and locks its bytes from
        // 64 KiB on, so a longer save fails before its end.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
            .open(&path)
            .unwrap();
        let mut overlapped = OVERLAPPED::default();
        overlapped.Anonymous.Anonymous.Offset = 64 * 1024;
        // SAFETY: `held` is an open file and `overlapped` lives through the call.
        unsafe {
            LockFileEx(
                HANDLE(held.as_raw_handle()),
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                None,
                64 * 1024,
                0,
                &mut overlapped,
            )
        }
        .unwrap();

        let saved = write_project(&path, &vec![9u8; 256 * 1024]);
        drop(held);
        let after = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_dir_all(&folder);

        assert!(saved.is_err(), "the save went through a held file");
        assert!(
            after == old,
            "a failed save left {} bytes in place of the old project ({} bytes): it was cut, not kept",
            after.len(),
            old.len()
        );
    }

    #[test]
    fn the_empty_editor_opens_images_projects_and_videos_only() {
        for name in ["a.PNG", "b.jpeg", "c.webp", "d.keenshot", "e.mp4", "f.MKV"] {
            assert!(opens(Path::new(name)), "{name}");
        }
        for name in ["g.txt", "h.exe", "i.lnk", "keenshot", "j.png.exe"] {
            assert!(!opens(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn finds_the_file_with_or_without_edit() {
        let exe = std::env::current_exe().unwrap().display().to_string();
        let args = |rest: &[&str]| {
            [String::from("keenshot.exe")]
                .into_iter()
                .chain(rest.iter().map(|arg| arg.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            file_arg(&args(&["--edit", "a.png"])).map(String::as_str),
            Some("a.png")
        );
        assert_eq!(file_arg(&args(&[&exe])), Some(&exe));
        assert_eq!(file_arg(&args(&["keenshot://capture/region"])), None);
        assert_eq!(file_arg(&args(&[])), None);
        // Taken unlooked-for, for `from_args` to refuse; a relative name that is no file stays out.
        assert_eq!(
            file_arg(&args(&[r"\\host\share\a.png"])).map(String::as_str),
            Some(r"\\host\share\a.png")
        );
        assert_eq!(file_arg(&args(&["a.png"])), None);
    }
}
