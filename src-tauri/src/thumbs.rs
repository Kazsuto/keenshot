//! The stack of thumbnails: each capture stays at hand in a corner of the screen until it is closed.
//! The core owns the images and every action on them; one window draws the whole stack (`Thumbs.tsx`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use image::{imageops, ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutEvent, ShortcutState};

use crate::{shell, surfaces};

/// A thumbnail in logical pixels, the gap between two, the transparent ring the window keeps around
/// the stack for its shadow (`p-8` in the UI), the distance to the screen edges, and the height of
/// the tab shown while the stack is hidden.
const SIZE: (f64, f64) = (168.0, 120.0);
const GAP: f64 = 8.0;
const RING: f64 = 32.0;
const EDGE: f64 = 16.0;
const TAB: f64 = 16.0;
/// A new capture beyond this closes the oldest thumbnail.
const MOST: usize = 3;
/// Height of the right-click menu: 8 rows of 28, two separators of 11, 5 of padding above and below.
const MENU_HEIGHT: f64 = 256.0;

/// Global shortcuts of the stack.
// ponytail: fixed until the preferences let the user change them and report a conflict.
const GLOBAL_KEYS: [(&str, Action); 4] = [
    ("Ctrl+Shift+Digit6", Action::Reopen),
    ("Ctrl+Shift+Digit8", Action::Hide),
    ("Ctrl+Shift+Digit9", Action::SaveAll),
    ("Ctrl+Shift+Digit0", Action::CloseAll),
];
/// Keys taken from every application while the pointer is over a thumbnail, and given back when it leaves.
const HOVER_KEYS: [&str; 4] = ["Ctrl+KeyC", "Ctrl+KeyS", "Ctrl+KeyW", "Space"];

struct Thumb {
    id: u64,
    /// Bumped each time the image changes, so the UI and the files follow.
    rev: u32,
    image: Arc<RgbaImage>,
    name: String,
    /// Where the user saved it, if they did.
    saved: Option<PathBuf>,
}

impl Thumb {
    /// The PNG behind a drag or a preview, written on demand. It outlives the thumbnail, because the
    /// application it was dropped on may read it later; the folder is emptied at the next launch.
    fn file(&self) -> PathBuf {
        temp().join(format!("{}-{}", self.id, self.rev)).join(&self.name)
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
    fn push(&mut self, thumb: Thumb) {
        self.thumbs.push(thumb);
        if self.thumbs.len() > MOST {
            self.closed = Some(self.thumbs.remove(0));
        }
        self.hidden = false;
    }

    fn take(&mut self, id: u64) -> Result<Thumb, String> {
        let index = self.thumbs.iter().position(|thumb| thumb.id == id).ok_or("this thumbnail is closed")?;
        Ok(self.thumbs.remove(index))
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
    Save,
    SaveAs,
    Close,
    Delete,
    Rotate,
    Flip,
    Reveal,
    Preview,
    Menu,
    // On the stack.
    Hide,
    CloseAll,
    SaveAll,
    Reopen,
}

fn temp() -> PathBuf {
    std::env::temp_dir().join("KeenShot")
}

fn with<T>(app: &AppHandle, run: impl FnOnce(&mut Stack) -> T) -> T {
    run(&mut app.state::<Thumbs>().0.lock().unwrap())
}

/// Image, temporary file, saved file and name of a thumbnail, read without keeping the stack locked.
fn read(app: &AppHandle, id: u64) -> Result<(Arc<RgbaImage>, PathBuf, Option<PathBuf>, String), String> {
    with(app, |stack| {
        let thumb = stack.thumbs.iter().find(|thumb| thumb.id == id).ok_or("this thumbnail is closed")?;
        Ok((thumb.image.clone(), thumb.file(), thumb.saved.clone(), thumb.name.clone()))
    })
}

/// Writes the PNG of an image unless it is there already. One writer at a time: a drag started
/// while the file of a fresh capture is still being written waits for it instead of reading half of it.
fn ensure(image: &RgbaImage, file: &Path) -> Result<(), String> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock().unwrap();
    if file.exists() {
        return Ok(());
    }
    let folder = file.parent().ok_or("no folder")?;
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let part = file.with_extension("part");
    image.save_with_format(&part, ImageFormat::Png).map_err(|error| error.to_string())?;
    fs::rename(part, file).map_err(|error| error.to_string())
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

fn scaled(image: &RgbaImage, scale: f64) -> RgbaImage {
    let side = |length: u32| ((length as f64 * scale.min(1.0)).round() as u32).max(1);
    imageops::thumbnail(image, side(image.width()), side(image.height()))
}

/// Creates the hidden window of the stack and registers its global shortcuts.
pub fn init(app: &AppHandle) -> tauri::Result<()> {
    // Files of the previous session, in a folder only KeenShot writes to.
    let _ = fs::remove_dir_all(temp());
    // Never focusable: a thumbnail must not take the keyboard from the application in use.
    surfaces::surface(app, "thumbs", "thumbs")
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .focusable(false)
        .build()?;
    for (keys, action) in GLOBAL_KEYS {
        // A shortcut another app already holds must not stop KeenShot from starting.
        let registered = app.global_shortcut().on_shortcut(keys, move |app, _, event| {
            if event.state() == ShortcutState::Pressed {
                spawn(app, action, None);
            }
        });
        if let Err(error) = registered {
            eprintln!("thumbnail shortcut {keys}: {error}");
        }
    }
    Ok(())
}

/// Runs an action off the main thread, which a shortcut handler must not block.
fn spawn(app: &AppHandle, action: Action, id: Option<u64>) {
    let app = app.clone();
    thread::spawn(move || {
        if let Err(error) = act(&app, action, id) {
            eprintln!("thumbnail action: {error}");
        }
    });
}

/// Adds a capture on top of the stack, on the screen under the pointer.
pub fn push(app: &AppHandle, image: RgbaImage) {
    let cursor = app.cursor_position().unwrap_or_default();
    let (image, file) = with(app, |stack| {
        stack.next += 1;
        // ponytail: fixed name until the file name template of the preferences.
        let name = format!("KeenShot {}.png", shell::stamp());
        let thumb = Thumb { id: stack.next, rev: 0, image: Arc::new(image), name, saved: None };
        let out = (thumb.image.clone(), thumb.file());
        stack.anchor = (cursor.x, cursor.y);
        stack.push(thumb);
        out
    });
    refresh(app);
    // The thumbnail shows first; its file is then ready before a drag can start.
    if let Err(error) = ensure(&image, &file) {
        eprintln!("thumbnail file: {error}");
    }
}

pub fn view(app: &AppHandle) -> View {
    with(app, |stack| View {
        thumbs: stack.thumbs.iter().rev().map(|thumb| ThumbView { id: thumb.id, rev: thumb.rev }).collect(),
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
        let hovered = stack.hovered.filter(|id| stack.thumbs.iter().any(|thumb| thumb.id == *id));
        (stack.thumbs.len() as f64, stack.hidden, stack.anchor, hovered)
    });
    // A selection in progress owns the screen; the stack comes back when it ends.
    let shown = count > 0.0 && !surfaces::selecting();
    if !shown || hidden || hovered.is_none() {
        hover(app, None);
    }
    if !shown {
        return window.hide();
    }
    let monitor = match app.monitor_from_point(anchor.0, anchor.1)? {
        Some(monitor) => monitor,
        None => match app.primary_monitor()? {
            Some(monitor) => monitor,
            None => return Ok(()),
        },
    };
    let (scale, area) = (monitor.scale_factor(), monitor.work_area());
    // Bottom right corner. Hidden, the stack is a tab resting on the bottom edge.
    // ponytail: fixed corner and size until the preferences offer the four corners and the five sizes.
    let (height, ring, lift) =
        if hidden { (TAB, 0.0, 0.0) } else { (count * SIZE.1 + (count - 1.0) * GAP, RING, EDGE) };
    let right = area.position.x as f64 + area.size.width as f64 - EDGE * scale;
    let bottom = area.position.y as f64 + area.size.height as f64 - lift * scale;
    // A logical size: when the window lands on a screen of another scale, Windows rescales it
    // after these calls return, and a size given in physical pixels would come out wrong.
    window.set_position(PhysicalPosition::new(right - (SIZE.0 + ring) * scale, bottom - (height + ring) * scale))?;
    window.set_size(LogicalSize::new(SIZE.0 + 2.0 * ring, height + 2.0 * ring))?;
    window.show()
}

/// The pointer entered a thumbnail (`Some`) or left it (`None`). While it is over one, the hover
/// keys act on that thumbnail from any application: the window itself never takes the keyboard.
pub fn hover(app: &AppHandle, id: Option<u64>) {
    let was = with(app, |stack| std::mem::replace(&mut stack.hovered, id));
    let keys = app.global_shortcut();
    match (was.is_some(), id.is_some()) {
        (false, true) => {
            for key in HOVER_KEYS {
                if let Err(error) = keys.on_shortcut(key, on_hover_key) {
                    eprintln!("thumbnail key {key}: {error}");
                }
            }
        }
        (true, false) => {
            for key in HOVER_KEYS {
                let _ = keys.unregister(key);
            }
        }
        _ => {}
    }
}

fn on_hover_key(app: &AppHandle, key: &Shortcut, event: ShortcutEvent) {
    if event.state() != ShortcutState::Pressed {
        return;
    }
    let Some(id) = with(app, |stack| stack.hovered) else {
        return;
    };
    let action = if key.matches(Modifiers::CONTROL, Code::KeyC) {
        Action::Copy
    } else if key.matches(Modifiers::CONTROL, Code::KeyS) {
        Action::Save
    } else if key.matches(Modifiers::CONTROL, Code::KeyW) {
        Action::Close
    } else {
        Action::Preview
    };
    spawn(app, action, Some(id));
}

/// The right-click menu closed.
pub fn menu_closed(app: &AppHandle) {
    if with(app, |stack| stack.menu.take()).is_some() {
        refresh(app);
    }
}

/// Saves a thumbnail to the captures folder, once, and returns where.
// ponytail: `Pictures\KeenShot` and PNG until the preferences choose the folder and the format.
fn save(app: &AppHandle, id: u64) -> Result<PathBuf, String> {
    let (image, file, saved, name) = read(app, id)?;
    if let Some(path) = saved {
        return Ok(path);
    }
    let folder = app.path().picture_dir().map_err(|error| error.to_string())?.join("KeenShot");
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    ensure(&image, &file)?;
    let path = free_path(&folder, &name);
    fs::copy(&file, &path).map_err(|error| error.to_string())?;
    set_saved(app, id, &path);
    Ok(path)
}

fn set_saved(app: &AppHandle, id: u64, path: &Path) {
    with(app, |stack| {
        if let Some(thumb) = stack.thumbs.iter_mut().find(|thumb| thumb.id == id) {
            thumb.saved = Some(path.to_path_buf());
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
    match action {
        Action::Copy => {
            shell::copy_image(&read(app, one()?)?.0)?;
            done(app, one()?, "copied");
        }
        Action::Save => {
            save(app, one()?)?;
            done(app, one()?, "saved");
        }
        Action::SaveAs => {
            let (image, file, _, name) = read(app, one()?)?;
            let Some(path) = shell::save_dialog(&name) else {
                return Ok(());
            };
            ensure(&image, &file)?;
            fs::copy(&file, &path).map_err(|error| error.to_string())?;
            set_saved(app, one()?, &path);
            done(app, one()?, "saved");
        }
        Action::Close => {
            let id = one()?;
            with(app, |stack| stack.take(id).map(|thumb| stack.closed = Some(thumb)))?;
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
                let thumb = stack.thumbs.iter_mut().find(|thumb| thumb.id == id).ok_or("this thumbnail is closed")?;
                thumb.image = Arc::new(turned);
                thumb.rev += 1;
                Ok::<_, String>((thumb.image.clone(), thumb.file(), thumb.saved.clone()))
            })?;
            refresh(app);
            ensure(&image, &file)?;
            // The saved file is the capture: it follows the change.
            if let Some(path) = saved {
                fs::copy(&file, path).map_err(|error| error.to_string())?;
            }
            return Ok(());
        }
        Action::Reveal => shell::reveal(&save(app, one()?)?)?,
        Action::Preview => {
            let (image, file, saved, _) = read(app, one()?)?;
            let path = match saved.filter(|path| path.exists()) {
                Some(path) => path,
                None => ensure(&image, &file).map(|_| file)?,
            };
            shell::open(&path)?;
        }
        Action::Menu => {
            let id = one()?;
            with(app, |stack| stack.menu = Some(id));
            let cursor = app.cursor_position().map_err(|error| error.to_string())?;
            surfaces::open_menu(app, cursor, &format!("menu&thumb={id}"), MENU_HEIGHT)
                .map_err(|error| error.to_string())?;
        }
        Action::Hide => with(app, |stack| stack.hidden = !stack.hidden),
        Action::CloseAll => with(app, |stack| {
            if let Some(newest) = stack.thumbs.pop() {
                stack.closed = Some(newest);
            }
            stack.thumbs.clear();
        }),
        Action::SaveAll => {
            for id in with(app, |stack| stack.thumbs.iter().map(|thumb| thumb.id).collect::<Vec<_>>()) {
                save(app, id)?;
                done(app, id, "saved");
            }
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

/// PNG of a thumbnail's image, shrunk to what its box shows on a dense screen.
pub fn preview(app: &AppHandle, id: u64) -> Result<Vec<u8>, String> {
    let (image, ..) = read(app, id)?;
    let cover = (2.0 * SIZE.0 / image.width() as f64).max(2.0 * SIZE.1 / image.height() as f64);
    let mut bytes = Vec::new();
    scaled(&image, cover)
        .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// Drags the file of a thumbnail to another application, until the mouse button is released.
/// A drop that a target took closes the thumbnail, unless Alt or Ctrl is held at that moment.
/// Ctrl counts too because File Explorer reads Alt at the drop as "create a shortcut" and then refuses
/// a drag that only copies, while Ctrl is its own key for "copy".
pub fn drag(app: &AppHandle, id: u64) -> Result<(), String> {
    let (image, file, saved, _) = read(app, id)?;
    let path = match saved.filter(|path| path.exists()) {
        Some(path) => path,
        None => ensure(&image, &file).map(|_| file)?,
    };
    let fit = (SIZE.0 / image.width() as f64).min(SIZE.1 / image.height() as f64);
    let small = scaled(&image, fit);
    let (reply, outcome) = mpsc::channel();
    // Drag and drop belongs to the thread that owns the windows.
    app.run_on_main_thread(move || {
        let dropped = shell::drag_file(&path, &small);
        let _ = reply.send((dropped, shell::keep_down()));
    })
    .map_err(|error| error.to_string())?;
    let (dropped, keep) = outcome.recv().map_err(|error| error.to_string())?;
    if dropped? && !keep {
        act(app, Action::Close, Some(id))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thumb(id: u64) -> Thumb {
        Thumb { id, rev: 0, image: Arc::new(RgbaImage::new(1, 1)), name: "a.png".into(), saved: None }
    }

    #[test]
    fn a_fourth_capture_closes_the_oldest_and_it_can_come_back() {
        let mut stack = Stack::default();
        (1..=4).for_each(|id| stack.push(thumb(id)));
        assert_eq!(stack.thumbs.iter().map(|thumb| thumb.id).collect::<Vec<_>>(), [2, 3, 4]);
        assert_eq!(stack.closed.as_ref().map(|thumb| thumb.id), Some(1));
        assert!(stack.take(1).is_err());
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
    fn scaled_never_enlarges() {
        let image = RgbaImage::new(400, 100);
        assert_eq!(scaled(&image, 0.5).dimensions(), (200, 50));
        assert_eq!(scaled(&image, 3.0).dimensions(), (400, 100));
    }
}
