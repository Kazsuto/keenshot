//! The stack of thumbnails: each capture stays at hand in a corner of the screen until it is closed.
//! The core owns the images and every action on them; one window draws the whole stack (`Thumbs.tsx`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use image::{imageops, RgbaImage};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::modes::Then;
use crate::output::{self, Format};
use crate::settings::Corner;
use crate::style::{self, Dress};
use crate::{settings, shell, surfaces};

/// A thumbnail of the factory size in logical pixels, the gap between two, the transparent ring the window
/// keeps around the stack for its shadow (`p-8` in the UI), the distance to the screen edges, and the
/// height of the tab shown while the stack is hidden.
pub(crate) const SIZE: (f64, f64) = (168.0, 120.0);
/// The five sizes of the preferences, as a share of the factory one (3). Keep `SIZES` in `Thumbs.tsx` equal.
const SIZES: [f64; 5] = [0.667, 0.833, 1.0, 1.25, 1.5];

/// A thumbnail at the size of the settings, in logical pixels.
fn size(settings: &settings::Settings) -> (f64, f64) {
    let k = SIZES[(settings.thumb_size - 1) as usize];
    ((SIZE.0 * k).round(), (SIZE.1 * k).round())
}
const GAP: f64 = 8.0;
const RING: f64 = 32.0;
const EDGE: f64 = 16.0;
const TAB: f64 = 16.0;
/// A new capture beyond this closes the oldest thumbnail.
const MOST: usize = 3;
/// Height of the right-click menu: 12 rows of 28, two separators of 11, 5 of padding above and below.
const MENU_HEIGHT: f64 = 368.0;
/// That of a recording's, without the five rows on the image: 7 rows, one separator.
const RECORDING_MENU_HEIGHT: f64 = 217.0;

/// Keys taken from every application while the pointer is over a thumbnail, and given back when it leaves.
const HOVER_KEYS: [(&str, Action); 5] = [
    ("Ctrl+KeyC", Action::Copy),
    ("Ctrl+KeyS", Action::Save),
    ("Ctrl+KeyW", Action::Close),
    ("Ctrl+KeyE", Action::Annotate),
    ("Space", Action::Preview),
];
/// The hover keys the pointer took: only those are given back, never one an action of KeenShot holds.
static HOVER_HELD: Mutex<Vec<&str>> = Mutex::new(Vec::new());

struct Thumb {
    id: u64,
    /// Bumped each time the image changes, so the UI and the files follow.
    rev: u32,
    image: Arc<RgbaImage>,
    name: String,
    /// The program it was taken from, empty when unknown: the history keeps it with each image the thumbnail gives.
    program: String,
    /// Where the user saved it, if they did.
    saved: Option<PathBuf>,
    /// Put on the clipboard as it is now: its hover then offers no copy.
    copied: bool,
    /// Open in an editor: it stays on screen until the editor closes.
    editing: bool,
    /// The capture before a preset dressed it, and that look: the editor opens on them, the look still free.
    plain: Option<(Arc<RgbaImage>, crate::editor::Look)>,
    /// A video or a GIF: `image` is then its first frame.
    recording: Option<Recording>,
}

/// The file of a recording, made when it stopped, and what its thumbnail says of it.
#[derive(Clone)]
pub struct Recording {
    file: PathBuf,
    /// The MP4 a GIF was made from, saved next to it when the settings keep it.
    raw: Option<PathBuf>,
    duration_ms: u64,
}

impl Recording {
    /// The video the retouch opens: the file, or the MP4 a GIF was made from.
    fn video(&self) -> Option<&PathBuf> {
        match self
            .file
            .extension()
            .is_some_and(|extension| extension == "gif")
        {
            true => self.raw.as_ref(),
            false => Some(&self.file),
        }
    }
}

impl Thumb {
    /// The file behind a drag, a copy or a preview, in the format of `name`, written at the capture. It
    /// is the one saved to the captures folder. It outlives the thumbnail, because the
    /// application it was dropped on may read it later; the folder is emptied at the next launch.
    fn file(&self) -> PathBuf {
        match &self.recording {
            Some(recording) => recording.file.clone(),
            None => temp()
                .join(format!("{}-{}", self.id, self.rev))
                .join(&self.name),
        }
    }
}

#[derive(Default)]
struct Stack {
    next: u64,
    /// Oldest first.
    thumbs: Vec<Thumb>,
    /// The last thumbnail closed, for `Action::Reopen`.
    closed: Option<Thumb>,
    hidden: bool,
    /// The thumbnail whose right-click menu is open.
    menu: Option<u64>,
    hovered: Option<u64>,
    /// Where the pointer was at the last capture: the stack shows on that screen.
    anchor: (f64, f64),
}

impl Stack {
    /// A new thumbnail: on top of the stack, which shows on the screen at `anchor`, or, without one, straight
    /// to the last one closed. Returns its id, image and file.
    fn insert(
        &mut self,
        image: RgbaImage,
        (name, program): (String, String),
        plain: Option<(Arc<RgbaImage>, crate::editor::Look)>,
        recording: Option<Recording>,
        anchor: Option<(f64, f64)>,
    ) -> (u64, Arc<RgbaImage>, PathBuf) {
        self.next += 1;
        let thumb = Thumb {
            id: self.next,
            rev: 0,
            image: Arc::new(image),
            name,
            program,
            saved: None,
            copied: false,
            editing: false,
            plain,
            recording,
        };
        let out = (thumb.id, thumb.image.clone(), thumb.file());
        match anchor {
            Some(anchor) => {
                self.anchor = anchor;
                self.push(thumb);
            }
            None => self.closed = Some(thumb),
        }
        out
    }

    fn push(&mut self, thumb: Thumb) {
        self.thumbs.push(thumb);
        if self.thumbs.len() > MOST {
            self.closed = Some(self.thumbs.remove(0));
        }
        self.hidden = false;
    }

    fn take(&mut self, id: u64) -> Result<Thumb, String> {
        let index = self
            .thumbs
            .iter()
            .position(|thumb| thumb.id == id)
            .ok_or("this thumbnail is closed")?;
        Ok(self.thumbs.remove(index))
    }

    /// A thumbnail on screen, or the last one closed: a capture taken without a thumbnail goes there.
    fn find(&mut self, id: u64) -> Result<&mut Thumb, String> {
        let mut all = self.thumbs.iter_mut().chain(self.closed.iter_mut());
        all.find(|thumb| thumb.id == id)
            .ok_or("this thumbnail is closed".into())
    }
}

#[derive(Default)]
pub struct Thumbs(Mutex<Stack>);

/// What the UI draws, newest first.
#[derive(Serialize, Clone)]
pub struct View {
    thumbs: Vec<ThumbView>,
    hidden: bool,
    menu: Option<u64>,
}

#[derive(Serialize, Clone)]
struct ThumbView {
    id: u64,
    rev: u32,
    editing: bool,
    saved: bool,
    copied: bool,
    recording: Option<RecordingView>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct RecordingView {
    duration_ms: u64,
    bytes: u64,
    gif: bool,
    /// The retouch opens it: an MP4, or a GIF whose MP4 is kept.
    editable: bool,
}

/// An outcome the UI confirms on the thumbnail.
#[derive(Serialize, Clone)]
struct Done {
    id: u64,
    what: &'static str,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    // On one thumbnail.
    Copy,
    CopyText,
    CopyPath,
    Save,
    SaveAs,
    Close,
    Delete,
    Rotate,
    Flip,
    Reveal,
    Preview,
    Annotate,
    Pin,
    Menu,
    // On the stack.
    Hide,
    CloseAll,
    Reopen,
}

static SESSION: std::sync::LazyLock<PathBuf> =
    std::sync::LazyLock::new(|| session_path(&std::env::temp_dir(), cfg!(debug_assertions)));

pub(crate) fn temp() -> PathBuf {
    SESSION.join("files")
}

fn session_path(root: &Path, debug: bool) -> PathBuf {
    let profile = if debug {
        "app.keenshot.dev"
    } else {
        "app.keenshot"
    };
    root.join(profile).join(format!(
        "session-{}-{}",
        std::process::id(),
        crate::history::now_id()
    ))
}

/// Only a session whose owner file can be opened exclusively is ours to clean.
/// Leave the old shared KeenShot folder alone: another build may still be using it.
fn start_session(path: &Path) -> std::io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let root = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(root)?;
    fs::create_dir(path)?;
    let live = fs::File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path.join("owner"))?;
    let Ok(sessions) = fs::read_dir(root) else {
        return Ok(live);
    };
    for entry in sessions.flatten() {
        let old = entry.path();
        if old == path
            || !entry.file_name().to_string_lossy().starts_with("session-")
            || !entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
        {
            continue;
        }
        let owner = old.join("owner");
        let Ok(unused) = fs::File::options().read(true).share_mode(0).open(&owner) else {
            continue;
        };
        if let Err(error) = fs::remove_dir_all(old.join("files")) {
            if error.kind() != std::io::ErrorKind::NotFound {
                continue;
            }
        }
        drop(unused);
        let _ = fs::remove_file(owner);
        let _ = fs::remove_dir(old);
    }
    Ok(live)
}

fn with<T>(app: &AppHandle, run: impl FnOnce(&mut Stack) -> T) -> T {
    run(&mut app.state::<Thumbs>().0.lock().unwrap())
}

/// Image, temporary file, saved file and name of a thumbnail, read without keeping the stack locked.
fn read(
    app: &AppHandle,
    id: u64,
) -> Result<(Arc<RgbaImage>, PathBuf, Option<PathBuf>, String), String> {
    with(app, |stack| {
        let thumb = stack.find(id)?;
        Ok((
            thumb.image.clone(),
            thumb.file(),
            thumb.saved.clone(),
            thumb.name.clone(),
        ))
    })
}

/// Writes the image to `file`, in the format its extension names, at the quality of the settings.
pub(crate) fn write(app: &AppHandle, image: &RgbaImage, file: &Path) -> Result<(), String> {
    crate::write_whole(
        file,
        &output::encode(image, Format::of(file), settings::get(app).quality)?,
    )
}

/// Writes a new capture taken from `source` to the captures folder, under the next free name, and returns where.
pub(crate) fn save_new(
    app: &AppHandle,
    image: &RgbaImage,
    source: (String, String),
) -> Result<PathBuf, String> {
    save_named(&settings::folder(app)?, &next_name(app, source), |path| {
        write(app, image, path)
    })
}

/// Encode or copy in a private directory on the destination volume. Publish the
/// finished file without replacement, retrying just the name on a collision.
pub(crate) fn save_named(
    folder: &Path,
    name: &str,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    save_staged(folder, name, write, false)
}

pub(crate) fn save_staged(
    folder: &Path,
    name: &str,
    write: impl FnOnce(&Path) -> Result<(), String>,
    replacing: bool,
) -> Result<PathBuf, String> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::MoveFileW;
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', ':']) {
        return Err("invalid file name".into());
    }
    fs::create_dir_all(folder).map_err(crate::text)?;
    // Use the canonical Windows path for both MoveFileW arguments, including long staging paths.
    let real = fs::canonicalize(folder).map_err(crate::text)?;
    let stage = format!(
        ".keenshot-{}-{}",
        std::process::id(),
        crate::history::now_id()
    );
    let staging = folder.join(&stage);
    let source = HSTRING::from(real.join(stage).join(name).as_path());
    fs::create_dir(&staging).map_err(crate::text)?;
    let file = staging.join(name);
    let mut preserve = false;
    let saved = write(&file).and_then(|()| loop {
        let target = free_path(folder, name);
        let destination = real.join(target.file_name().unwrap_or_default());
        // SAFETY: both paths are live, nul-terminated strings. MoveFileW never replaces a target.
        match unsafe { MoveFileW(&source, &HSTRING::from(destination.as_path())) } {
            Ok(()) => break Ok(target),
            Err(_) if target.exists() => continue,
            Err(error) if replacing => {
                // The original has already gone to the recycle bin. Keep the edit outside the session.
                preserve = true;
                eprintln!("retouch publication: {error}");
                break Err(format!("recovery:{}", file.display()));
            }
            Err(error) => break Err(crate::text(error)),
        }
    });
    if saved.is_err() && !preserve {
        let _ = fs::remove_file(file);
    }
    let _ = fs::remove_dir(staging);
    saved
}

/// Writes the temporary file of an image unless it is there already. One writer at a time: a drag started
/// while the file of a fresh capture is still being written waits for it instead of reading half of it.
fn ensure(app: &AppHandle, image: &RgbaImage, file: &Path) -> Result<(), String> {
    ensure_with(file, || write(app, image, file))
}

fn ensure_with(file: &Path, write: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    static WRITING: Mutex<()> = Mutex::new(());
    // A file is there only once whole (`write_whole` renames it in): no need to wait for another image's encoding.
    if file.exists() {
        return Ok(());
    }
    let _one = WRITING.lock().unwrap();
    if file.exists() {
        return Ok(());
    }
    write()
}

/// `name` in `folder`, or `name (2)`, `name (3)`... when it is taken: saving never overwrites.
fn free_path(folder: &Path, name: &str) -> PathBuf {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "png"));
    (1..)
        .map(|count| match count {
            1 => folder.join(name),
            _ => folder.join(format!("{stem} ({count}).{extension}")),
        })
        .find(|path| !path.exists())
        .unwrap()
}

pub(crate) fn scaled(image: &RgbaImage, scale: f64) -> RgbaImage {
    let side = |length: u32| ((length as f64 * scale.min(1.0)).round() as u32).max(1);
    imageops::thumbnail(image, side(image.width()), side(image.height()))
}

/// The image shrunk to fit a box, never enlarged.
pub(crate) fn fitted(image: &RgbaImage, (width, height): (f64, f64)) -> RgbaImage {
    scaled(
        image,
        (width / image.width() as f64).min(height / image.height() as f64),
    )
}

/// Where the pointer is, in physical pixels: the stack shows on that screen.
fn pointer(app: &AppHandle) -> (f64, f64) {
    let cursor = app.cursor_position().unwrap_or_default();
    (cursor.x, cursor.y)
}

/// Creates the hidden window of the stack.
pub fn init(app: &AppHandle) -> tauri::Result<()> {
    app.manage(start_session(&SESSION)?);
    // Never focusable: a thumbnail must not take the keyboard from the application in use.
    surfaces::surface(app, "thumbs", "thumbs")
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .focusable(false)
        .build()?;
    Ok(())
}

/// Runs an action off the main thread, which a shortcut handler must not block.
pub(crate) fn spawn(app: &AppHandle, action: Action, id: Option<u64>) {
    let app = app.clone();
    thread::spawn(move || {
        if let Err(error) = act(&app, action, id) {
            eprintln!("thumbnail action: {error}");
        }
    });
}

/// The file name of a new capture taken from `source` (application and window title), which uses up
/// the counter when the template has one.
pub(crate) fn next_name(app: &AppHandle, source: (String, String)) -> String {
    counted(
        settings::get(app),
        |change| settings::update(app, change),
        source,
    )
}

/// `next_name` from the `settings` read and the `update` of the settings' store.
fn counted(
    settings: settings::Settings,
    update: impl FnOnce(fn(&mut settings::Settings)) -> Result<settings::Settings, String>,
    source: (String, String),
) -> String {
    if !settings.template.contains("{counter}") {
        return output::name_for(&settings, source);
    }
    // From what `update` wrote, under the settings' lock: two captures at once never share a value.
    match update(|settings| settings.counter += 1) {
        Ok(next) => output::name_for(
            &settings::Settings {
                counter: next.counter - 1,
                ..next
            },
            source,
        ),
        Err(error) => {
            eprintln!("settings: {error}");
            output::name_for(&settings, source)
        }
    }
}

/// Takes a capture shot on a screen of `scale`, makes it what the settings want (`output::finish`), dresses
/// it with the preset of every capture unless `how` says otherwise, then `add`s it, and pins it or opens the
/// editor on it when the settings want.
pub fn push(app: &AppHandle, image: RgbaImage, scale: f64, then: Then, how: Dress) {
    let settings = settings::get(app);
    let image = output::finish(image, scale, &settings);
    let scale = if settings.downscale {
        scale.min(1.0)
    } else {
        scale
    };
    let id = match style::dress(app, image, scale, how, &settings) {
        Ok(dressed) => add(
            app,
            dressed.image,
            then,
            surfaces::source(),
            Some((dressed.plain, dressed.look)),
            None,
        ),
        Err(image) => add(app, image, then, surfaces::source(), None, None),
    };
    // The pin and the editor of the settings, for a capture only: not for a copy only or a link's file.
    if then != Then::Settings {
        return;
    }
    if settings.after.pin {
        let pinned = read(app, id).and_then(|(image, ..)| {
            crate::pins::open(app, crate::editor::Image::Raw(image), surfaces::source())
        });
        if let Err(error) = pinned {
            eprintln!("pin: {error}");
        }
    }
    if settings.after.editor {
        spawn(app, Action::Annotate, Some(id));
    }
}

/// Does what the settings want after a capture taken from `source`: a thumbnail on top of the stack, on
/// the screen under the pointer, then saved, then copied. A capture without a thumbnail becomes the last
/// one closed, which the reopen shortcut brings back. `then` may ask for a copy only (Ctrl held during the
/// capture) or a file only (a link's action). `project`, an editor's project of the image, goes to the history with
/// it. Returns the thumbnail's id.
pub fn add(
    app: &AppHandle,
    image: RgbaImage,
    then: Then,
    source: (String, String),
    plain: Option<(Arc<RgbaImage>, crate::editor::Look)>,
    project: Option<Vec<u8>>,
) -> u64 {
    let settings = settings::get(app);
    let program = source.0.clone();
    let name = next_name(app, source);
    let after = match then {
        Then::Copy => settings::After {
            copy: true,
            ..settings::After::NONE
        },
        Then::Save => settings::After {
            save: true,
            ..settings::After::NONE
        },
        _ => settings.after,
    };
    let anchor = after.thumbnail.then(|| pointer(app));
    let (id, image, file) = with(app, |stack| {
        stack.insert(image, (name.clone(), program.clone()), plain, None, anchor)
    });
    if after.thumbnail {
        refresh(app); // the thumbnail shows first, then its file is written
    }
    // The pixels go to the clipboard at once: a paste right after the capture must not wait for the file,
    // whose encoding takes seconds in AVIF. `deliver` adds the file once it is written, with the same bytes.
    let early = after.copy.then(|| {
        let clip =
            shell::clip(&image).and_then(|clip| shell::copy_clip(&clip, None).map(|()| clip));
        clip.inspect_err(|error| eprintln!("copy: {error}"))
            .ok()
            .map(|clip| (shell::clipboard_sequence(), clip))
    });
    // The history keeps a PNG: the temporary file once written, when it is one, rather than the same encoding twice.
    let png = (Format::of(&file) == Format::Png).then(|| file.clone());
    let mut project = project;
    if png.is_none() {
        crate::history::record(
            app,
            image.clone(),
            name.clone(),
            None,
            program.clone(),
            project.take(),
        );
    }
    if let Err(error) = ensure(app, &image, &file) {
        eprintln!("thumbnail file: {error}");
    }
    if png.is_some() {
        crate::history::record(app, image.clone(), name, png, program, project);
    }
    deliver(app, id, after, early.flatten());
    id
}

fn auto_save(
    after: settings::After,
    save: impl FnOnce() -> Result<PathBuf, String>,
    reveal: impl FnOnce(&Path) -> Result<(), String>,
) -> Option<PathBuf> {
    if !after.save {
        return None;
    }
    let path = save()
        .inspect_err(|error| eprintln!("save: {error}"))
        .ok()?;
    if after.reveal {
        if let Err(error) = reveal(&path) {
            eprintln!("reveal: {error}");
        }
    }
    Some(path)
}

/// Saves then copies a new thumbnail as `after` says, saved first so the file on the clipboard is the
/// saved one. A capture without a thumbnail says what became of it in a message; a folder that refuses
/// the file is said either way. `early` is the clipboard's sequence number after its pixels were copied
/// alone, and their bytes: the copy with the file replaces them only if nothing else was copied since.
fn deliver(app: &AppHandle, id: u64, after: settings::After, early: Option<(u32, shell::Clip)>) {
    let saved = auto_save(after, || save_told(app, id), shell::reveal);
    let copied = after.copy
        && match &early {
            Some((sequence, _)) if shell::clipboard_sequence() != *sequence => {
                crate::commands::trace(format_args!(
                    "copy {id}: the clipboard changed, its file is not added"
                ));
                true
            }
            _ => copy(app, id, early.as_ref().map(|(_, clip)| clip))
                .inspect_err(|error| eprintln!("copy: {error}"))
                .is_ok(),
        };
    if copied {
        set_copied(app, id);
    }
    if after.thumbnail {
        refresh(app); // the hover offers only what is left to do
    } else {
        match saved {
            Some(path) => surfaces::toast_saved(app, path),
            None if copied => surfaces::toast(app, "copied"),
            None => {}
        }
    }
}

/// A capture of the history back on top of the stack, as if it had just been taken: neither saved nor
/// copied again, and not recorded twice. `program` is the one it was taken from, empty when unknown.
pub fn restore(app: &AppHandle, image: RgbaImage, name: String, program: String) {
    let anchor = Some(pointer(app));
    let (_, image, file) = with(app, |stack| {
        stack.insert(image, (name, program), None, None, anchor)
    });
    refresh(app);
    if let Err(error) = ensure(app, &image, &file) {
        eprintln!("thumbnail file: {error}");
    }
}

/// A video file on top of the stack, from a copy of its own: the original may go while the thumbnail stays.
pub fn restore_recording(app: &AppHandle, path: &Path, name: &str) -> Result<(), String> {
    let folder = temp().join(format!("rec-{}", crate::history::now_id()));
    fs::create_dir_all(&folder).map_err(crate::text)?;
    let file = folder.join(name);
    crate::link_or_copy(path, &file)?;
    let (poster, duration) = crate::media::probe(&file)?;
    add_recording(app, file, None, poster, duration, false);
    Ok(())
}

/// A thumbnail for an image or video file, as `restore` brings one back: neither saved nor copied.
pub fn add_file(app: &AppHandle, path: &PathBuf) -> Result<(), String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match crate::retouch::is_video(path) {
        true => restore_recording(app, path, &name),
        false => {
            // The thumbnail's file is written in the format its name says (`Format::of`), PNG for a BMP or GIF:
            // the name follows, so a saved copy is what its extension says.
            let name = Path::new(&name)
                .with_extension(Format::of(path).extension())
                .to_string_lossy()
                .into_owned();
            restore(app, crate::history::decode(path)?, name, String::new());
            Ok(())
        }
    }
}

/// A recording just made (`fresh`), or restored from the history: its file, the MP4 a GIF was made from if
/// it is kept, its first frame and its length. A fresh one follows the settings for recordings, like `add`; its
/// maker gives it to the history. Returns the thumbnail's id.
pub fn add_recording(
    app: &AppHandle,
    file: PathBuf,
    raw: Option<PathBuf>,
    poster: RgbaImage,
    duration_ms: u64,
    fresh: bool,
) -> u64 {
    let settings = settings::get(app);
    let after = match fresh {
        true => settings.after_recording,
        false => settings::After {
            thumbnail: true,
            ..settings::After::NONE
        },
    };
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let recording = Recording {
        file,
        raw,
        duration_ms,
    };
    let anchor = after.thumbnail.then(|| pointer(app));
    let (id, ..) = with(app, |stack| {
        stack.insert(poster, (name, String::new()), None, Some(recording), anchor)
    });
    if after.thumbnail {
        refresh(app);
    }
    deliver(app, id, after, None);
    if after.retouch {
        spawn(app, Action::Annotate, Some(id));
    }
    id
}

pub fn view(app: &AppHandle) -> View {
    with(app, |stack| View {
        thumbs: stack
            .thumbs
            .iter()
            .rev()
            .map(|thumb| ThumbView {
                id: thumb.id,
                rev: thumb.rev,
                editing: thumb.editing,
                saved: thumb.saved.is_some(),
                copied: thumb.copied,
                recording: thumb.recording.as_ref().map(|recording| RecordingView {
                    duration_ms: recording.duration_ms,
                    bytes: fs::metadata(&recording.file).map_or(0, |meta| meta.len()),
                    gif: recording
                        .file
                        .extension()
                        .is_some_and(|extension| extension == "gif"),
                    editable: recording.video().is_some(),
                }),
            })
            .collect(),
        hidden: stack.hidden,
        menu: stack.menu,
    })
}

/// Sizes, places and shows the window for the current stack, then tells the UI.
pub fn refresh(app: &AppHandle) {
    if let Err(error) = layout(app) {
        eprintln!("thumbnail window: {error}");
    }
    let _ = app.emit("thumbs:state", view(app));
}

fn layout(app: &AppHandle) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window("thumbs") else {
        return Ok(());
    };
    let (count, hidden, anchor, hovered) = with(app, |stack| {
        let hovered = stack
            .hovered
            .filter(|id| stack.thumbs.iter().any(|thumb| thumb.id == *id));
        (
            stack.thumbs.len() as f64,
            stack.hidden,
            stack.anchor,
            hovered,
        )
    });
    // A selection in progress owns the screen; the stack comes back when it ends.
    let shown = count > 0.0 && !surfaces::selecting();
    if !shown || hidden || hovered.is_none() {
        hover(app, None);
    }
    if !shown {
        return window.hide();
    }
    let monitor = surfaces::monitor_at(app, anchor.0, anchor.1)?;
    let (scale, area) = (monitor.scale_factor(), monitor.work_area());
    let settings = settings::get(app);
    let size = size(&settings);
    // In the corner of the settings. Hidden, the stack is a tab resting on the top or bottom edge.
    let (height, ring, lift) = if hidden {
        (TAB, 0.0, 0.0)
    } else {
        (count * size.1 + (count - 1.0) * GAP, RING, EDGE)
    };
    let (width, height) = (size.0 + 2.0 * ring, height + 2.0 * ring);
    let (left, top) = (area.position.x as f64, area.position.y as f64);
    let (right, bottom) = (left + area.size.width as f64, top + area.size.height as f64);
    let x = match settings.thumb_corner {
        Corner::BottomLeft | Corner::TopLeft => left + (EDGE - ring) * scale,
        Corner::BottomRight | Corner::TopRight => right - (EDGE - ring + width) * scale,
    };
    let y = match settings.thumb_corner {
        Corner::TopLeft | Corner::TopRight => top + (lift - ring) * scale,
        Corner::BottomLeft | Corner::BottomRight => bottom - (lift - ring + height) * scale,
    };
    // A logical size: when the window lands on a screen of another scale, Windows rescales it
    // after these calls return, and a size given in physical pixels would come out wrong.
    window.set_position(PhysicalPosition::new(x, y))?;
    window.set_size(LogicalSize::new(width, height))?;
    window.show()
}

/// The pointer entered a thumbnail (`Some`) or left it (`None`). While it is over one, the hover
/// keys act on that thumbnail from any application: the window itself never takes the keyboard.
pub fn hover(app: &AppHandle, id: Option<u64>) {
    let was = with(app, |stack| std::mem::replace(&mut stack.hovered, id));
    let keys = app.global_shortcut();
    match (was.is_some(), id.is_some()) {
        (false, true) => {
            for (key, action) in HOVER_KEYS {
                let registered = keys.on_shortcut(key, move |app, _, event| {
                    let hovered = with(app, |stack| stack.hovered)
                        .filter(|_| event.state() == ShortcutState::Pressed);
                    if let Some(id) = hovered {
                        spawn(app, action, Some(id));
                    }
                });
                match registered {
                    Ok(()) => HOVER_HELD.lock().unwrap().push(key),
                    Err(error) => eprintln!("thumbnail key {key}: {error}"),
                }
            }
        }
        (true, false) => {
            for key in HOVER_HELD.lock().unwrap().drain(..) {
                let _ = keys.unregister(key);
            }
        }
        _ => {}
    }
}

/// The right-click menu closed.
pub fn menu_closed(app: &AppHandle) {
    if with(app, |stack| stack.menu.take()).is_some() {
        refresh(app);
    }
}

/// `save`; a folder that refuses the file is said on the thumbnail and in a message.
fn save_told(app: &AppHandle, id: u64) -> Result<PathBuf, String> {
    save(app, id).inspect_err(|_| {
        done(app, id, "unusable");
        surfaces::toast(app, "unusable");
    })
}

/// Saves a thumbnail to the captures folder, once, and returns where.
fn save(app: &AppHandle, id: u64) -> Result<PathBuf, String> {
    let (image, file, saved, name) = read(app, id)?;
    if let Some(path) = saved {
        return Ok(path);
    }
    let folder = settings::folder(app)?;
    ensure(app, &image, &file)?;
    // A recording is linked, as it takes gigabytes. An image is copied: an image editor may rewrite the saved
    // file in place, which would change the history's copy too.
    let path = save_named(&folder, &name, |path| match is_recording(app, id) {
        true => crate::link_or_copy(&file, path),
        false => crate::copy_whole(&file, path),
    })?;
    // The MP4 a GIF was made from goes next to it, under the same name.
    if let Some(raw) = with(app, |stack| {
        stack
            .find(id)
            .ok()
            .and_then(|thumb| thumb.recording.as_ref()?.raw.clone())
    }) {
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        save_named(&folder, &format!("{stem}.mp4"), |path| {
            crate::link_or_copy(&raw, path)
        })?;
    }
    set_saved(app, id, &path);
    Ok(path)
}

/// The file to open, drag or copy: the saved one while it exists, the temporary one otherwise.
fn current_file(app: &AppHandle, id: u64) -> Result<(Arc<RgbaImage>, PathBuf), String> {
    let (image, file, saved, _) = read(app, id)?;
    match saved.filter(|path| path.exists()) {
        Some(path) => Ok((image, path)),
        None => ensure(app, &image, &file).map(|_| (image, file)),
    }
}

/// Puts the image and its file on the clipboard, from `clip` when its bytes are made already; a recording's
/// file alone, which applications paste as a video.
fn copy(app: &AppHandle, id: u64, clip: Option<&shell::Clip>) -> Result<(), String> {
    let (image, file) = current_file(app, id)?;
    match (is_recording(app, id), clip) {
        (true, _) => shell::copy_file(&file),
        (false, Some(clip)) => shell::copy_clip(clip, Some(&file)),
        (false, None) => shell::copy_image(&image, Some(&file)),
    }
}

fn is_recording(app: &AppHandle, id: u64) -> bool {
    with(app, |stack| {
        stack.find(id).is_ok_and(|thumb| thumb.recording.is_some())
    })
}

pub(crate) fn set_saved(app: &AppHandle, id: u64, path: &Path) {
    with(app, |stack| {
        if let Ok(thumb) = stack.find(id) {
            thumb.saved = Some(path.to_path_buf());
        }
    });
    refresh(app); // its hover offers the folder instead of saving
}

fn set_copied(app: &AppHandle, id: u64) {
    with(app, |stack| {
        if let Ok(thumb) = stack.find(id) {
            thumb.copied = true;
        }
    });
}

fn done(app: &AppHandle, id: u64, what: &'static str) {
    let _ = app.emit("thumbs:done", Done { id, what });
}

/// Runs an action of the stack. Actions on one thumbnail need its `id`.
pub fn act(app: &AppHandle, action: Action, id: Option<u64>) -> Result<(), String> {
    crate::commands::trace(format_args!("thumb {action:?} {id:?}"));
    let one = || id.ok_or("this action needs a thumbnail");
    if matches!(action, Action::Rotate | Action::Flip | Action::Pin) && is_recording(app, one()?) {
        return Err("not for a recording".into());
    }
    match action {
        Action::Copy => {
            copy(app, one()?, None)?;
            set_copied(app, one()?);
            done(app, one()?, "copied");
        }
        Action::CopyText => crate::modes::copy_text(app, &read(app, one()?)?.0, false),
        Action::CopyPath => {
            shell::copy_text(&save_told(app, one()?)?.to_string_lossy())?;
            surfaces::toast(app, "pathCopied");
        }
        Action::Save => {
            let id = one()?;
            save_told(app, id)?;
            done(app, id, "saved");
        }
        Action::SaveAs => {
            let (image, _, _, name) = read(app, one()?)?;
            let recording = is_recording(app, one()?);
            let extension = Path::new(&name)
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("png");
            let path = match recording {
                true => shell::save_file_dialog(&name, extension),
                false => shell::save_dialog(&name, Format::of(Path::new(&name))),
            };
            let Some(path) = path else {
                return Ok(());
            };
            match recording {
                true => crate::copy_whole(&current_file(app, one()?)?.1, &path)?,
                false => write(app, &image, &path)?,
            }
            set_saved(app, one()?, &path);
            done(app, one()?, "saved");
        }
        Action::Close => {
            let id = one()?;
            with(app, |stack| {
                stack.take(id).map(|thumb| stack.closed = Some(thumb))
            })?;
        }
        Action::Delete => {
            let id = one()?;
            // The file the user saved goes to the recycle bin; a capture never saved is simply dropped.
            if let Some(path) = with(app, |stack| stack.take(id))?.saved {
                shell::recycle(&path)?;
            }
        }
        Action::Rotate | Action::Flip => {
            let id = one()?;
            let (image, ..) = read(app, id)?;
            let turned = match action {
                Action::Rotate => imageops::rotate270(&*image), // a quarter turn to the left
                _ => imageops::flip_horizontal(&*image),
            };
            let (image, file, saved) = with(app, |stack| {
                let thumb = stack.find(id)?;
                thumb.image = Arc::new(turned);
                thumb.rev += 1;
                thumb.copied = false;
                thumb.plain = None;
                Ok::<_, String>((thumb.image.clone(), thumb.file(), thumb.saved.clone()))
            })?;
            refresh(app);
            ensure(app, &image, &file)?;
            // The saved file is the capture: it follows the change, in its own format.
            if let Some(path) = saved {
                write(app, &image, &path)?;
            }
            return Ok(());
        }
        Action::Reveal => shell::reveal(&save(app, one()?)?)?,
        Action::Preview => shell::open(&current_file(app, one()?)?.1)?,
        Action::Annotate if is_recording(app, one()?) => {
            let id = one()?;
            let video = with(app, |stack| {
                let thumb = stack.find(id)?;
                let video = thumb
                    .recording
                    .as_ref()
                    .and_then(Recording::video)
                    .cloned()
                    .ok_or("a GIF without its MP4")?;
                thumb.editing = true;
                Ok::<_, String>(video)
            })?;
            crate::retouch::open(app, video, Some(id))?;
        }
        Action::Annotate => {
            let id = one()?;
            // A dressed capture opens plain, with its look: the look can still change, or go.
            let (image, look) = with(app, |stack| {
                let thumb = stack.find(id)?;
                thumb.editing = true;
                Ok::<_, String>(match &thumb.plain {
                    Some((plain, look)) => (plain.clone(), look.clone()),
                    None => (thumb.image.clone(), Default::default()),
                })
            })?;
            crate::editor::open(
                app,
                crate::editor::Image::Raw(image),
                Some(id),
                surfaces::source(),
                look,
            )?;
        }
        Action::Pin => {
            // The capture moves from the stack to the pin; the reopen shortcut brings the thumbnail back.
            let id = one()?;
            let (image, ..) = read(app, id)?;
            crate::pins::open(app, crate::editor::Image::Raw(image), Default::default())?;
            with(app, |stack| {
                stack.take(id).map(|thumb| stack.closed = Some(thumb))
            })?;
        }
        Action::Menu => {
            let id = one()?;
            with(app, |stack| stack.menu = Some(id));
            let cursor = app.cursor_position().map_err(crate::text)?;
            let editable = with(app, |stack| {
                stack
                    .find(id)
                    .ok()
                    .and_then(|thumb| thumb.recording.as_ref()?.video())
                    .is_some()
            });
            let (route, height) = match (is_recording(app, id), editable) {
                // The retouch adds a row and a separator.
                (true, true) => (
                    format!("menu&thumb={id}&recording=1&retouch=1"),
                    RECORDING_MENU_HEIGHT + 28.0 + 11.0,
                ),
                (true, false) => (
                    format!("menu&thumb={id}&recording=1"),
                    RECORDING_MENU_HEIGHT,
                ),
                (false, _) => (format!("menu&thumb={id}"), MENU_HEIGHT),
            };
            surfaces::open_menu(app, cursor, &route, height).map_err(crate::text)?;
        }
        Action::Hide => with(app, |stack| stack.hidden = !stack.hidden),
        Action::CloseAll => {
            with(app, |stack| {
                if let Some(newest) = stack.thumbs.pop() {
                    stack.closed = Some(newest);
                }
                stack.thumbs.clear();
            });
            // The message too: it never takes the keyboard, so the close-all shortcut is how the keyboard closes it.
            surfaces::close(app, "toast");
        }
        Action::Reopen => with(app, |stack| {
            if let Some(thumb) = stack.closed.take() {
                stack.push(thumb);
            }
        }),
    }
    refresh(app);
    Ok(())
}

/// Puts the image an editor made into thumbnail `id`, which shows again if it was closed. The file saved
/// before is left as it was: the thumbnail no longer stands for it. `project`, the editor's, goes to the history with
/// the image. False when the thumbnail is gone.
pub fn replace(app: &AppHandle, id: u64, image: RgbaImage, project: Option<Vec<u8>>) -> bool {
    let replaced = with(app, |stack| {
        if let Some(thumb) = stack.closed.take_if(|thumb| thumb.id == id) {
            stack.push(thumb);
        }
        let thumb = stack.find(id).ok()?;
        thumb.image = Arc::new(image);
        thumb.rev += 1;
        thumb.saved = None;
        thumb.copied = false;
        thumb.plain = None;
        thumb.editing = false;
        Some((
            thumb.image.clone(),
            thumb.file(),
            thumb.name.clone(),
            thumb.program.clone(),
        ))
    });
    let Some((image, file, name, program)) = replaced else {
        return false;
    };
    refresh(app);
    let written =
        ensure(app, &image, &file).inspect_err(|error| eprintln!("thumbnail file: {error}"));
    // The history keeps the annotated image too: once the thumbnail leaves the stack, nothing else holds it.
    let png = (written.is_ok() && Format::of(&file) == Format::Png).then_some(file);
    crate::history::record(app, image, name, png, program, project);
    true
}

/// Where the user saved thumbnail `id`, if they did.
pub fn saved(app: &AppHandle, id: u64) -> Option<PathBuf> {
    with(app, |stack| stack.find(id).ok()?.saved.clone())
}

/// Puts the retouched video `file` (saved there if `saved`) into thumbnail `id`, which shows again if it
/// was closed. The MP4 a GIF came from no longer goes with it. A thumbnail gone from the stack meanwhile
/// leaves the video to a new one, as the image editor does.
pub fn replace_recording(
    app: &AppHandle,
    id: u64,
    file: PathBuf,
    saved: bool,
    poster: RgbaImage,
    duration_ms: u64,
) {
    let mut poster = Some(poster);
    with(app, |stack| {
        if let Some(thumb) = stack.closed.take_if(|thumb| thumb.id == id) {
            stack.push(thumb);
        }
        if let Ok(thumb) = stack.find(id) {
            thumb.name = file
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            thumb.image = Arc::new(poster.take().expect("taken once"));
            thumb.rev += 1;
            thumb.saved = saved.then(|| file.clone());
            thumb.copied = false;
            thumb.editing = false;
            thumb.recording = Some(Recording {
                file: file.clone(),
                raw: None,
                duration_ms,
            });
        }
    });
    match poster {
        Some(poster) => {
            add_recording(app, file, None, poster, duration_ms, false);
        }
        None => refresh(app),
    }
}

/// The editor of thumbnail `id` closed: the thumbnail may close itself again.
pub fn edited(app: &AppHandle, id: u64) {
    with(app, |stack| {
        stack.find(id).map(|thumb| thumb.editing = false).ok()
    });
    refresh(app);
}

/// PNG of a thumbnail's image, shrunk to what its box shows on a dense screen.
pub fn preview(app: &AppHandle, id: u64) -> Result<Vec<u8>, String> {
    let (image, ..) = read(app, id)?;
    let size = size(&settings::get(app));
    let cover = (2.0 * size.0 / image.width() as f64).max(2.0 * size.1 / image.height() as f64);
    output::encode(&scaled(&image, cover), Format::Png, 100)
}

/// Drags the file of a thumbnail to another application, until the mouse button is released.
/// A drop that a target took closes the thumbnail, if the settings say so, unless Alt or Ctrl is held at that moment.
/// Ctrl counts too because File Explorer reads Alt at the drop as "create a shortcut" and then refuses
/// a drag that only copies, while Ctrl is its own key for "copy".
pub fn drag(app: &AppHandle, id: u64) -> Result<(), String> {
    let (image, path) = current_file(app, id)?;
    let settings = settings::get(app);
    let (dropped, keep) = shell::drag_on_main(app, path, Some(fitted(&image, size(&settings))))?;
    if dropped && settings.thumb_drop_close && !keep {
        act(app, Action::Close, Some(id))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reveal_uses_only_the_successfully_saved_capture() {
        let mut after = crate::settings::After {
            reveal: true,
            ..crate::settings::After::NONE
        };
        assert!(super::auto_save(after, || panic!(), |_| panic!()).is_none());
        after.save = true;
        assert!(super::auto_save(after, || Err("disk full".into()), |_| panic!()).is_none());
        let path = std::path::PathBuf::from("chosen-2.mp4");
        let mut opened = Vec::new();
        let saved = super::auto_save(
            after,
            || Ok(path.clone()),
            |file| {
                opened.push(file.to_owned());
                Err("Explorer unavailable".into())
            },
        );
        assert_eq!(opened, std::slice::from_ref(&path));
        assert_eq!(saved, Some(path));
        after.reveal = false;
        assert!(super::auto_save(after, || Ok("photo.png".into()), |_| panic!()).is_some());
    }
    use super::*;

    #[test]
    fn tour_failed_publication_keeps_only_completed_replacements() {
        let folder = std::env::temp_dir().join(format!("staged-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let name = format!("{}.mp4", "v".repeat(250));
        fs::write(folder.join(&name), b"other").unwrap();
        let write = |path: &Path| fs::write(path, b"edited").map_err(crate::text);
        assert!(save_named(&folder, &name, write).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        let mut prepared = PathBuf::new();
        let error = save_staged(
            &folder,
            &name,
            |file| {
                prepared = file.to_owned();
                write(file)
            },
            true,
        )
        .unwrap_err();
        let copy = fs::read(&prepared);
        assert_eq!(fs::read(folder.join(name)).unwrap(), b"other");
        fs::remove_dir_all(folder).unwrap();
        assert_eq!(copy.unwrap(), b"edited");
        assert!(error.contains(&*prepared.to_string_lossy()));
        assert_eq!(error.strip_prefix("recovery:"), prepared.to_str());
    }

    fn session(root: &Path, debug: bool) -> std::io::Result<(PathBuf, fs::File)> {
        let path = session_path(root, debug);
        Ok((path.join("files"), start_session(&path)?))
    }

    #[test]
    fn files_simultaneous_saves_preserve_both_contents() {
        let folder = std::env::temp_dir().join(format!("parallel-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let ready = std::sync::Barrier::new(2);
        let save = |bytes: &[u8]| {
            save_named(&folder, "a.png", |path| {
                ready.wait();
                crate::write_whole(path, bytes)
            })
        };
        let (first, second) = thread::scope(|scope| {
            let a = scope.spawn(|| save(b"first"));
            let b = scope.spawn(|| save(b"second"));
            (a.join().unwrap().unwrap(), b.join().unwrap().unwrap())
        });
        assert_ne!(first, second);
        assert_eq!(fs::read(first).unwrap(), b"first");
        assert_eq!(fs::read(second).unwrap(), b"second");
        assert!(folder.join("a.png").exists() && folder.join("a (2).png").exists());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn files_launch_preserves_other_build_and_legacy_work() {
        let root = std::env::temp_dir().join(format!("builds-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let legacy = root.join("KeenShot/retouch-1/part.mp4");
        crate::write_whole(&legacy, b"legacy").unwrap();
        let (release, live) = session(&root, false).unwrap();
        let work = release.join("retouch-2/part.mp4");
        crate::write_whole(&work, b"release").unwrap();
        let (debug, dev) = session(&root, true).unwrap();
        assert!(work.is_file(), "debug launch deleted release work");
        assert_ne!(debug.parent(), release.parent());
        assert_eq!(fs::read(&legacy).unwrap(), b"legacy");
        let (another, guard) = session(&root, false).unwrap();
        assert_ne!(release, another);
        assert_eq!(fs::read(&work).unwrap(), b"release");
        drop(live);
        drop(session(&root, false).unwrap());
        assert!(!work.exists());
        drop((guard, dev));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn files_failed_cleanup_never_reuses_old_pixels() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = std::env::temp_dir().join(format!("pixels-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let (old, guard) = session(&root, true).unwrap();
        let stale = old.join("1-0/a.png");
        let image = |color| RgbaImage::from_pixel(1, 1, image::Rgba([color, 0, 0, 255]));
        let png = |color| output::encode(&image(color), Format::Png, 100).unwrap();
        crate::write_whole(&stale, &png(1)).unwrap();
        drop(guard);
        let held = fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&stale)
            .unwrap();
        let (current, live) = session(&root, true).unwrap();
        let file = current.join("1-0/a.png");
        ensure_with(&file, || crate::write_whole(&file, &png(2))).unwrap();
        let saved = root.join("saved.png");
        let copy = root.join("history.png");
        crate::copy_whole(&file, &saved).unwrap();
        crate::link_or_copy(&file, &copy).unwrap();
        let pixels = |path| image::open(path).unwrap().to_rgba8();
        assert_eq!(pixels(&stale), image(1));
        assert_eq!(
            [pixels(&file), pixels(&saved), pixels(&copy)],
            [image(2), image(2), image(2)]
        );
        drop((live, held));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn two_captures_at_once_never_share_a_counter_and_one_alone_keeps_its_value() {
        let store = Mutex::new(settings::Settings {
            template: "shot-{counter}".into(),
            counter: 5,
            ..Default::default()
        });
        // As `settings::update` does: the change is made and read back under the store's lock.
        let update = |change: fn(&mut settings::Settings)| {
            let mut settings = store.lock().unwrap();
            change(&mut settings);
            Ok(settings.clone())
        };
        let source = || (String::new(), String::new());

        // Both captures read the settings before either takes a number.
        let ready = std::sync::Barrier::new(2);
        let names = thread::scope(|scope| {
            let take = || {
                let read = store.lock().unwrap().clone();
                ready.wait();
                counted(read, update, source())
            };
            let (a, b) = (scope.spawn(take), scope.spawn(take));
            [a.join().unwrap(), b.join().unwrap()]
        });
        assert_ne!(
            names[0], names[1],
            "two captures at once share a {{counter}}"
        );
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(sorted, ["shot-5.png", "shot-6.png"]);
        assert_eq!(store.lock().unwrap().counter, 7);

        // Alone, a capture is named from the counter as it was, which then moves on by one.
        let read = store.lock().unwrap().clone();
        assert_eq!(counted(read, update, source()), "shot-7.png");
        assert_eq!(store.lock().unwrap().counter, 8);
    }

    fn thumb(id: u64) -> Thumb {
        Thumb {
            id,
            rev: 0,
            image: Arc::new(RgbaImage::new(1, 1)),
            name: "a.png".into(),
            program: String::new(),
            saved: None,
            copied: false,
            editing: false,
            plain: None,
            recording: None,
        }
    }

    #[test]
    fn a_fourth_capture_closes_the_oldest_and_it_can_come_back() {
        let mut stack = Stack::default();
        (1..=4).for_each(|id| stack.push(thumb(id)));
        assert_eq!(
            stack
                .thumbs
                .iter()
                .map(|thumb| thumb.id)
                .collect::<Vec<_>>(),
            [2, 3, 4]
        );
        assert_eq!(stack.closed.as_ref().map(|thumb| thumb.id), Some(1));
        assert!(stack.take(1).is_err());
        assert_eq!(
            stack.find(1).unwrap().id,
            1,
            "the closed one is still found"
        );
        assert_eq!(stack.take(3).unwrap().id, 3);
    }

    #[test]
    fn saving_never_overwrites() {
        let folder = std::env::temp_dir().join(format!("keenshot-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(free_path(&folder, "a.png"), folder.join("a.png"));
        fs::write(folder.join("a.png"), "").unwrap();
        assert_eq!(free_path(&folder, "a.png"), folder.join("a (2).png"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_linked_file_keeps_its_content_when_the_other_name_is_rewritten() {
        let folder = std::env::temp_dir().join(format!("keenshot-link-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (first, second) = (folder.join("a.mp4"), folder.join("b.mp4"));
        fs::write(&first, "one").unwrap();
        crate::link_or_copy(&first, &second).unwrap();
        crate::write_whole(&first, b"two").unwrap();
        assert_eq!(fs::read(&second).unwrap(), b"one");
        fs::remove_file(&first).unwrap();
        assert_eq!(fs::read(&second).unwrap(), b"one");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn scaled_never_enlarges() {
        let image = RgbaImage::new(400, 100);
        assert_eq!(scaled(&image, 0.5).dimensions(), (200, 50));
        assert_eq!(scaled(&image, 3.0).dimensions(), (400, 100));
    }
}
