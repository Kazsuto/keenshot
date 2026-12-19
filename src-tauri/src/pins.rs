//! Pins: an image kept above every window, in a window of its own (`Pin.tsx`), until it is closed.
//! A locked pin lets the pointer through to the application under it, except over its lock badge.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewWindow,
    WindowEvent,
};

use crate::{editor, shell, surfaces, text, thumbs};

/// Height of the right-click menu: 7 rows of 28, two separators of 11, 5 of padding above and below.
const MENU_HEIGHT: f64 = 228.0;
/// The lock badge of `Pin.tsx`, in logical pixels: its size and its distance to the top and right edges,
/// clear of the corner grip.
const BADGE: f64 = 22.0;
const BADGE_INSET: f64 = 14.0;
/// Zoom bounds and step, as a share of the image's own pixels.
const ZOOM: (f64, f64, f64) = (0.1, 5.0, 0.1);

/// While a corner is dragged: the window's frame (x, y, width, height, physical pixels) and the pointer
/// when the drag began.
type Grip = ((f64, f64, f64, f64), (f64, f64));

struct Pin {
    id: u64,
    /// Until its page has decoded it, a pin opened on a file only has the file.
    image: Option<Arc<RgbaImage>>,
    file: Option<PathBuf>,
    source: (String, String),
    locked: bool,
    grip: Option<Grip>,
    /// Locked, the window takes the pointer while it is over the badge, and lets it through elsewhere.
    catching: bool,
}

#[derive(Default)]
struct Board {
    next: u64,
    pins: Vec<Pin>,
    hidden: bool,
    /// The thread that watches the badges of the locked pins runs.
    watching: bool,
}

static BOARD: Mutex<Board> = Mutex::new(Board {
    next: 0,
    pins: Vec::new(),
    hidden: false,
    watching: false,
});

fn with<T>(run: impl FnOnce(&mut Board) -> T) -> T {
    run(&mut BOARD.lock().unwrap())
}

fn pin<T>(id: u64, read: impl FnOnce(&mut Pin) -> T) -> Result<T, String> {
    with(|board| {
        board
            .pins
            .iter_mut()
            .find(|pin| pin.id == id)
            .map(read)
            .ok_or("this pin is closed".into())
    })
}

fn label(id: u64) -> String {
    format!("pin-{id}")
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Copy,
    CopyText,
    Save,
    Annotate,
    Lock,
    Unlock,
    Close,
    CloseAll,
    Menu,
}

/// A corner of a pin, dragged to resize it.
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    Nw,
    Ne,
    Se,
    Sw,
}

/// What a pin's page shows: whether it is locked.
#[derive(Serialize, Clone)]
struct State {
    locked: bool,
}

fn windows(app: &AppHandle) -> Vec<WebviewWindow> {
    let ids = with(|board| board.pins.iter().map(|pin| pin.id).collect::<Vec<_>>());
    ids.into_iter()
        .filter_map(|id| app.get_webview_window(&label(id)))
        .collect()
}

/// Shows or hides every pin. A hidden pin takes no click: it is not on screen.
pub fn toggle_hidden(app: &AppHandle) {
    let hidden = with(|board| {
        board.hidden = !board.hidden;
        board.hidden
    });
    crate::commands::trace(format_args!("pins hidden={hidden}"));
    for window in windows(app) {
        let _ = if hidden { window.hide() } else { window.show() };
    }
}

/// Pins an image: a window, hidden until its page has the image and says its size (`ready`).
/// Pinning shows the pins hidden by the shortcut.
pub fn open(app: &AppHandle, image: editor::Image, source: (String, String)) -> Result<(), String> {
    if with(|board| board.hidden) {
        toggle_hidden(app);
    }
    let (image, file) = match image {
        editor::Image::Raw(image) => (Some(image), None),
        editor::Image::File(path) => (None, Some(path)),
        editor::Image::Empty => return Err("nothing to pin".into()),
    };
    let is_file = u8::from(file.is_some());
    let id = with(|board| {
        board.next += 1;
        let id = board.next;
        board.pins.push(Pin {
            id,
            image,
            file,
            source,
            locked: false,
            grip: None,
            catching: true,
        });
        id
    });
    crate::commands::trace(format_args!("pin_open {id}"));
    let window = surfaces::surface(app, &label(id), &format!("pin&id={id}&file={is_file}"))
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .build()
        .map_err(|error| {
            forget(id);
            error.to_string()
        })?;
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            forget(id);
        }
    });
    Ok(())
}

fn forget(id: u64) {
    with(|board| board.pins.retain(|pin| pin.id != id));
}

/// Asks for an image file and pins it.
pub fn open_file_dialog(app: &AppHandle) -> Result<(), String> {
    match shell::pick_image(false)? {
        Some(path) => open(app, editor::Image::File(path), Default::default()),
        None => Ok(()),
    }
}

/// The pin's image: width and height as little-endian `u32` then the RGBA pixels, or the bytes of its file.
pub fn image(id: u64) -> Result<Vec<u8>, String> {
    match pin(id, |pin| (pin.image.clone(), pin.file.clone()))? {
        (Some(image), _) => Ok(crate::style::raw(&image)),
        (None, Some(path)) => {
            std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))
        }
        (None, None) => Err("this pin has no image".into()),
    }
}

/// The page of pin `id` shows its image, `width` × `height` pixels; `decoded` holds the pixels it decoded
/// from a file. The window opens centred on the screen under the pointer, the image at its own size,
/// within a third of that screen.
pub fn ready(
    app: &AppHandle,
    window: &WebviewWindow,
    id: u64,
    (width, height): (u32, u32),
    decoded: Option<RgbaImage>,
) -> Result<(), String> {
    if let Some(image) = decoded {
        pin(id, |pin| pin.image = Some(Arc::new(image)))?;
    }
    let monitor = surfaces::pointer_monitor(app).map_err(text)?;
    let (scale, area) = (monitor.scale_factor(), monitor.work_area());
    let fit = (area.size.width as f64 / 3.0 / width as f64)
        .min(area.size.height as f64 / 3.0 / height as f64)
        .min(1.0);
    let size = (width as f64 * fit, height as f64 * fit);
    let x = area.position.x as f64 + (area.size.width as f64 - size.0) / 2.0;
    let y = area.position.y as f64 + (area.size.height as f64 - size.1) / 2.0;
    // A logical size after the position: see `surfaces::open_menu`.
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(text)?;
    window
        .set_size(LogicalSize::new(size.0 / scale, size.1 / scale))
        .map_err(text)?;
    if !with(|board| board.hidden) {
        window.show().map_err(text)?;
        // A pin a link opened is built unfocusable (`surfaces::surface`): a click gives it the keyboard now.
        window.set_focusable(true).map_err(text)?;
    }
    Ok(())
}

/// Grows or shrinks the pin by `steps` tenths of its image's own size, around its centre.
pub fn zoom(window: &WebviewWindow, id: u64, steps: i32) -> Result<(), String> {
    let natural = pin(id, |pin| pin.image.as_ref().map(|image| image.dimensions()))?
        .ok_or("this pin has no image")?;
    let (position, size) = (
        window.outer_position().map_err(text)?,
        window.inner_size().map_err(text)?,
    );
    let now = size.width as f64 / natural.0 as f64;
    let next = (((now / ZOOM.2).round() + steps as f64) * ZOOM.2).clamp(ZOOM.0, ZOOM.1);
    let (width, height) = (
        (natural.0 as f64 * next).round().max(1.0),
        (natural.1 as f64 * next).round().max(1.0),
    );
    let x = position.x as f64 + (size.width as f64 - width) / 2.0;
    let y = position.y as f64 + (size.height as f64 - height) / 2.0;
    window
        .set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32))
        .map_err(text)?;
    window
        .set_size(PhysicalSize::new(width as u32, height as u32))
        .map_err(text)
}

/// Starts (`begin`) or follows the drag of a `corner` of pin `id`, the pointer read here in physical pixels.
pub fn resize(
    app: &AppHandle,
    window: &WebviewWindow,
    id: u64,
    corner: Corner,
    begin: bool,
) -> Result<(), String> {
    let cursor = app.cursor_position().map_err(text)?;
    if begin {
        let (position, size) = (
            window.outer_position().map_err(text)?,
            window.inner_size().map_err(text)?,
        );
        let frame = (
            position.x as f64,
            position.y as f64,
            size.width as f64,
            size.height as f64,
        );
        return pin(id, |pin| pin.grip = Some((frame, (cursor.x, cursor.y))));
    }
    let (natural, grip) = pin(id, |pin| {
        (pin.image.as_ref().map(|image| image.dimensions()), pin.grip)
    })?;
    let (Some(natural), Some((frame, from))) = (natural, grip) else {
        return Ok(());
    };
    let (x, y, width, height) = stretched(frame, corner, from, (cursor.x, cursor.y), natural);
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(text)?;
    window
        .set_size(PhysicalSize::new(width, height))
        .map_err(text)
}

/// The frame (x, y, width, height) a pin at `frame` takes when its `corner` moves from `from` to `to`: the
/// opposite corner stays, the image keeps the proportions of its `natural` size, within the zoom's bounds.
/// The pointer's larger move, across or down, sets the size.
fn stretched(
    (x, y, width, height): (f64, f64, f64, f64),
    corner: Corner,
    from: (f64, f64),
    to: (f64, f64),
    natural: (u32, u32),
) -> (i32, i32, u32, u32) {
    let (west, north) = (
        matches!(corner, Corner::Nw | Corner::Sw),
        matches!(corner, Corner::Nw | Corner::Ne),
    );
    let ratio = natural.0 as f64 / natural.1.max(1) as f64;
    let across = width + if west { from.0 - to.0 } else { to.0 - from.0 };
    let down = (height + if north { from.1 - to.1 } else { to.1 - from.1 }) * ratio;
    let wanted = if (across - width).abs() >= (down - width).abs() {
        across
    } else {
        down
    };
    let new_width = wanted
        .clamp(natural.0 as f64 * ZOOM.0, natural.0 as f64 * ZOOM.1)
        .round()
        .max(1.0);
    let new_height = (new_width / ratio).round().max(1.0);
    let left = if west { x + width - new_width } else { x };
    let top = if north { y + height - new_height } else { y };
    (
        left.round() as i32,
        top.round() as i32,
        new_width as u32,
        new_height as u32,
    )
}

/// Moves the pin by physical pixels.
pub fn nudge(window: &WebviewWindow, dx: i32, dy: i32) -> Result<(), String> {
    let position = window.outer_position().map_err(text)?;
    window
        .set_position(PhysicalPosition::new(position.x + dx, position.y + dy))
        .map_err(text)
}

fn done(app: &AppHandle, id: u64, what: &'static str) {
    let _ = app.emit_to(label(id), "pin:done", what);
}

/// Runs an action on pin `id`; `CloseAll` closes every pin.
pub fn act(app: &AppHandle, action: Action, id: u64) -> Result<(), String> {
    crate::commands::trace(format_args!("pin {action:?} {id}"));
    let window = || {
        app.get_webview_window(&label(id))
            .ok_or("this pin is closed")
    };
    let image = || pin(id, |pin| pin.image.clone())?.ok_or("this pin has no image".to_string());
    match action {
        Action::Copy => {
            shell::copy_image(&*image()?, None)?;
            done(app, id, "copied");
        }
        Action::CopyText => crate::modes::copy_text(app, &*image()?, false),
        Action::Save => {
            let source = pin(id, |pin| pin.source.clone())?;
            let saved = image().and_then(|image| thumbs::save_new(app, &image, source));
            done(app, id, if saved.is_ok() { "saved" } else { "unusable" });
            saved.inspect_err(|_| crate::surfaces::toast(app, "unusable"))?;
        }
        Action::Annotate => {
            let source = pin(id, |pin| pin.source.clone())?;
            editor::open(
                app,
                editor::Image::Raw(image()?),
                None,
                source,
                Default::default(),
            )?;
            window()?.destroy().map_err(text)?;
        }
        Action::Lock | Action::Unlock => {
            let locked = matches!(action, Action::Lock);
            pin(id, |pin| {
                pin.locked = locked;
                pin.catching = !locked;
            })?;
            window()?.set_ignore_cursor_events(locked).map_err(text)?;
            let _ = app.emit_to(label(id), "pin:state", State { locked });
            if locked {
                watch(app);
            }
        }
        Action::Close => window()?.destroy().map_err(text)?,
        Action::CloseAll => {
            for window in windows(app) {
                let _ = window.destroy();
            }
        }
        Action::Menu => {
            let cursor = app.cursor_position().map_err(text)?;
            surfaces::open_menu(app, cursor, &format!("menu&pin={id}"), MENU_HEIGHT)
                .map_err(text)?;
        }
    }
    Ok(())
}

/// Whether `point` (physical pixels) is over the lock badge of a window at `position`, `size` and `scale`.
fn over_badge(point: (f64, f64), position: (f64, f64), size: (f64, f64), scale: f64) -> bool {
    let right = position.0 + size.0 - BADGE_INSET * scale;
    let top = position.1 + BADGE_INSET * scale;
    (right - BADGE * scale..right).contains(&point.0)
        && (top..top + BADGE * scale).contains(&point.1)
}

/// While a pin is locked, the pointer goes through it, except over its lock badge, which unlocks it on a
/// click. Windows lets a whole window through or none of it, so the badge's area is watched.
// ponytail: a 40 ms poll while a pin is locked; a mouse hook if this ever shows in a profile.
fn watch(app: &AppHandle) {
    if with(|board| std::mem::replace(&mut board.watching, true)) {
        return;
    }
    let app = app.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(40));
        // Checked and given up under the same lock as a new lock: no locked pin goes unwatched.
        let locked = with(|board| {
            let locked: Vec<_> = board
                .pins
                .iter()
                .filter(|pin| pin.locked)
                .map(|pin| (pin.id, pin.catching))
                .collect();
            board.watching = !locked.is_empty();
            locked
        });
        if locked.is_empty() {
            return;
        }
        let Ok(cursor) = app.cursor_position() else {
            continue;
        };
        for (id, catching) in locked {
            let Some(window) = app.get_webview_window(&label(id)) else {
                continue;
            };
            let (Ok(position), Ok(size), Ok(scale)) = (
                window.outer_position(),
                window.outer_size(),
                window.scale_factor(),
            ) else {
                continue;
            };
            let over = over_badge(
                (cursor.x, cursor.y),
                (position.x as f64, position.y as f64),
                (size.width as f64, size.height as f64),
                scale,
            );
            if over != catching && window.set_ignore_cursor_events(!over).is_ok() {
                let _ = pin(id, |pin| pin.catching = over);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_badge_of_a_locked_pin_takes_the_pointer() {
        // A pin of 300 × 200 physical pixels at (1000, 500) on a screen at 150 %: the badge is 33 px wide,
        // 21 px from the top and right edges.
        let at = |x, y| over_badge((x, y), (1000.0, 500.0), (300.0, 200.0), 1.5);
        assert!(at(1270.0, 530.0), "inside the badge");
        assert!(!at(1290.0, 530.0), "in the margin right of it");
        assert!(!at(1150.0, 600.0), "in the middle of the image");
        assert!(!at(1270.0, 560.0), "below it");
    }

    #[test]
    fn a_dragged_corner_keeps_the_opposite_one_and_the_proportions() {
        // An image of 400 × 200 shown at 200 × 100, at (1000, 500).
        let frame = (1000.0, 500.0, 200.0, 100.0);
        let drag = |corner, to: (f64, f64)| stretched(frame, corner, (0.0, 0.0), to, (400, 200));
        assert_eq!(
            drag(Corner::Se, (100.0, 0.0)),
            (1000, 500, 300, 150),
            "the right corner grows across"
        );
        assert_eq!(
            drag(Corner::Se, (10.0, 40.0)),
            (1000, 500, 280, 140),
            "the larger move, down, sets the size"
        );
        assert_eq!(
            drag(Corner::Nw, (50.0, 0.0)),
            (1050, 525, 150, 75),
            "the top left corner shrinks, the bottom right stays"
        );
        assert_eq!(
            drag(Corner::Ne, (0.0, -50.0)),
            (1000, 450, 300, 150),
            "up from the top right corner grows it"
        );
        assert_eq!(
            drag(Corner::Sw, (-5000.0, 0.0)),
            (-800, 500, 2000, 1000),
            "at most 500 %"
        );
        assert_eq!(
            drag(Corner::Se, (-5000.0, 0.0)),
            (1000, 500, 40, 20),
            "at least 10 %"
        );
    }
}
