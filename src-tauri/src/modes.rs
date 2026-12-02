//! The capture modes: area (once traced), full screen, previous area, window, timer; and the desktop
//! icons, hidden for a capture or on demand. Each one ends in `deliver`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use image::RgbaImage;
use serde::Deserialize;
use tauri::{AppHandle, Emitter, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};

use crate::capture::{self, Notice, Rect, Target, WHOLE};
use crate::settings::{self, Settings};
use crate::style::Dress;
use crate::{shell, surfaces, thumbs};

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Fullscreen,
    Previous,
    Window,
    Timer,
    /// Shows or hides the desktop icons.
    Icons,
}

/// Global shortcuts of the modes. The area has its own in `main.rs`.
// ponytail: fixed until the preferences let the user change them and report a conflict. Ctrl+Alt+Shift
// keeps clear of the shortcuts of other applications; the preferences offer none for these by default.
const SHORTCUTS: [(&str, Mode); 5] = [
    ("Ctrl+Shift+Digit3", Mode::Fullscreen),
    ("Ctrl+Shift+Digit4", Mode::Window),
    ("Ctrl+Alt+Shift+Digit1", Mode::Previous),
    ("Ctrl+Alt+Shift+Digit3", Mode::Timer),
    ("Ctrl+Alt+Shift+KeyD", Mode::Icons),
];

/// The monitor, rectangle and scale of the last area captured.
static LAST: Mutex<Option<(isize, Rect, f64)>> = Mutex::new(None);
/// The countdown running, 0 when none.
static COUNTDOWN: AtomicU64 = AtomicU64::new(0);
static COUNTDOWNS: AtomicU64 = AtomicU64::new(0);
/// True while KeenShot hides the desktop icons for a capture.
static ICONS_HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn init(app: &AppHandle) {
    for (keys, mode) in SHORTCUTS {
        // A shortcut another app already holds must not stop KeenShot from starting.
        let registered = app.global_shortcut().on_shortcut(keys, move |app, _, event| {
            if event.state() == ShortcutState::Pressed {
                spawn(app, mode, false);
            }
        });
        if let Err(error) = registered {
            eprintln!("capture shortcut {keys}: {error}");
        }
    }
}

/// Runs a mode off the thread of a shortcut handler, which must not block and must not create windows.
/// `plain`: Shift was held, the capture leaves without the preset of every capture.
pub fn spawn(app: &AppHandle, mode: Mode, plain: bool) {
    let app = app.clone();
    thread::spawn(move || {
        if let Err(error) = run(&app, mode, plain) {
            eprintln!("{mode:?}: {error}");
        }
    });
}

fn run(app: &AppHandle, mode: Mode, plain: bool) -> Result<(), String> {
    crate::commands::trace(format_args!("mode {mode:?} plain={plain}"));
    match mode {
        Mode::Fullscreen => fullscreen(app, plain),
        Mode::Previous => previous(app, plain),
        Mode::Window => surfaces::open_windows(app).map_err(|error| error.to_string()),
        Mode::Timer => timer(app, plain),
        Mode::Icons => {
            shell::show_icons(!shell::icons_shown());
            Ok(())
        }
    }
}

/// The route of the tray menu, which shows the icons entry by what it will do and the timer's duration.
pub fn tray_route(app: &AppHandle) -> String {
    format!("menu&icons={}&timer={}", shell::icons_shown() as u8, settings::get(app).timer)
}

/// Hides the desktop icons for a capture when the settings ask for it. `settle` waits for the desktop
/// to repaint, for a shot taken at once.
pub fn hide_icons(settings: &Settings, settle: bool) {
    if !settings.hide_icons || !shell::icons_shown() {
        return;
    }
    shell::show_icons(false);
    ICONS_HIDDEN.store(true, Ordering::SeqCst);
    if settle {
        thread::sleep(Duration::from_millis(150));
    }
}

/// Shows the desktop icons again if a capture hid them.
pub fn restore_icons() {
    if ICONS_HIDDEN.swap(false, Ordering::SeqCst) {
        shell::show_icons(true);
    }
}

/// A shot leaves here: debug copy, message about a black shot, then dressed as `how` says and what the
/// settings want after a capture, or only a copy to the clipboard when `copy_only` (Ctrl held).
pub fn deliver(app: &AppHandle, image: RgbaImage, scale: f64, copy_only: bool, notice: Option<Notice>, how: Dress) {
    crate::commands::trace(format_args!("deliver {}x{} {notice:?} copy_only={copy_only} {how:?}", image.width(), image.height()));
    // Debug builds only: KEENSHOT_DEV_SAVE=<folder> also writes the shot there, to look at it.
    if cfg!(debug_assertions) {
        if let Some(folder) = std::env::var_os("KEENSHOT_DEV_SAVE") {
            if let Err(error) = image.save(std::path::Path::new(&folder).join("capture.png")) {
                eprintln!("dev save: {error}");
            }
        }
    }
    tell(app, notice);
    thumbs::push(app, image, scale, copy_only, how);
}

/// Says that a shot came out black.
fn tell(app: &AppHandle, notice: Option<Notice>) {
    match notice {
        Some(Notice::Retried) => surfaces::toast(app, "retried"),
        Some(Notice::Black) => surfaces::toast(app, "black"),
        None => {}
    }
}

/// Captures the area traced on `overlay`, in physical pixels of its screen. `copy_only` (Ctrl held at
/// the release) only copies the shot; `plain` (Shift held) leaves it without the preset of every capture.
/// With the screen frozen, the shot is cut from what the overlay showed.
pub fn area(app: &AppHandle, overlay: &WebviewWindow, rect: Rect, copy_only: bool, plain: bool) -> Result<(), String> {
    let (x, y, width, height) = (rect.0, rect.1, rect.2 - rect.0, rect.3 - rect.1);
    let frozen = surfaces::take_frozen(overlay.label());
    // The overlays are excluded from captures: no need to wait for them to hide.
    surfaces::end_selection(app).map_err(|error| error.to_string())?;
    let monitor = surfaces::monitor_of(overlay)?;
    let scale = overlay.scale_factor().map_err(|error| error.to_string())?;
    let start = std::time::Instant::now();
    let shot = match frozen {
        Some((image, notice)) => {
            let (w, h) = (width.min(image.width().saturating_sub(x)), height.min(image.height().saturating_sub(y)));
            Ok((image::imageops::crop_imm(&*image, x, y, w, h).to_image(), notice))
        }
        None => capture::shot(Target::Monitor(monitor, rect), false, settings::get(app).method),
    };
    restore_icons();
    let (image, notice) = shot?;
    crate::commands::trace(format_args!(
        "selection_capture {} {}x{} {:.1} ms",
        overlay.label(),
        image.width(),
        image.height(),
        start.elapsed().as_secs_f64() * 1000.0
    ));
    *LAST.lock().unwrap() = Some((monitor, rect, scale));
    if surfaces::to_editor() {
        tell(app, notice);
        return crate::editor::open_capture(app, image, scale, plain);
    }
    let how = Dress::of(&settings::get(app), plain, false);
    deliver(app, image, scale, copy_only, notice, how);
    Ok(())
}

/// Captures the whole screen under the pointer, with the pointer if the settings want it.
fn fullscreen(app: &AppHandle, plain: bool) -> Result<(), String> {
    let settings = settings::get(app);
    let cursor = app.cursor_position().map_err(|error| error.to_string())?;
    let point = POINT { x: cursor.x as i32, y: cursor.y as i32 };
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) }.0 as isize;
    let scale = app.monitor_from_point(cursor.x, cursor.y).ok().flatten().map_or(1.0, |monitor| monitor.scale_factor());
    surfaces::set_source(shell::foreground());
    hide_icons(&settings, true);
    let shot = capture::shot(Target::Monitor(monitor, WHOLE), settings.cursor, settings.method);
    restore_icons();
    let (image, notice) = shot?;
    deliver(app, image, scale, false, notice, Dress::of(&settings, plain, false));
    Ok(())
}

/// Captures the last area again, without a selection; says so when there is none yet.
// ponytail: kept in memory only; write it to the settings if it should outlive a restart.
fn previous(app: &AppHandle, plain: bool) -> Result<(), String> {
    let Some((monitor, rect, scale)) = *LAST.lock().unwrap() else {
        surfaces::toast(app, "noPrevious");
        return Ok(());
    };
    let settings = settings::get(app);
    surfaces::set_source(shell::foreground());
    hide_icons(&settings, true);
    let shot = capture::shot(Target::Monitor(monitor, rect), false, settings.method);
    restore_icons();
    let (image, notice) = shot?;
    deliver(app, image, scale, false, notice, Dress::of(&settings, plain, false));
    Ok(())
}

/// Counts down the seconds of the settings on screen, then captures the screen under the pointer.
/// Escape, a click on the countdown or the timer again cancels it.
fn timer(app: &AppHandle, plain: bool) -> Result<(), String> {
    if cancel_timer(app) {
        return Ok(());
    }
    let id = COUNTDOWNS.fetch_add(1, Ordering::SeqCst) + 1;
    COUNTDOWN.store(id, Ordering::SeqCst);
    let seconds = settings::get(app).timer;
    surfaces::open_countdown(app, seconds).map_err(|error| error.to_string())?;
    let escape = app.global_shortcut().on_shortcut("Escape", |app, _, event| {
        if event.state() == ShortcutState::Pressed {
            let app = app.clone();
            thread::spawn(move || cancel_timer(&app));
        }
    });
    if let Err(error) = escape {
        eprintln!("timer escape: {error}");
    }
    for left in (1..=seconds).rev() {
        let _ = app.emit("countdown:tick", left);
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(50));
            if COUNTDOWN.load(Ordering::SeqCst) != id {
                return Ok(());
            }
        }
    }
    if COUNTDOWN.compare_exchange(id, 0, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return Ok(());
    }
    end_countdown(app);
    fullscreen(app, plain)
}

/// Stops the countdown running, if any; true when there was one.
pub fn cancel_timer(app: &AppHandle) -> bool {
    let running = COUNTDOWN.swap(0, Ordering::SeqCst) != 0;
    if running {
        end_countdown(app);
    }
    running
}

fn end_countdown(app: &AppHandle) {
    let _ = app.global_shortcut().unregister("Escape");
    surfaces::close(app, "countdown");
}
