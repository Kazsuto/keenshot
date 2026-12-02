//! KeenShot's windows ("surfaces"). Each one loads the UI route `index.html?surface=<name>`.
//!
//! Every surface is excluded from screen captures, so it shows neither in a
//! capture nor in the backdrop of another surface's glass.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

/// Transparent ring around a glass window, for its shadow. Same value as `--gc-margin` in the UI.
const MARGIN: f64 = 60.0;

/// Width of a menu in logical pixels, without its margin, and height of the tray menu:
/// that of the rows of `Menu.tsx`, 5 + 28 + 11 (separator) + 28 + 28 + 5.
const MENU_WIDTH: f64 = 268.0;
pub const TRAY_MENU: f64 = 105.0;

/// True between `show_overlays` and `dismiss_overlays`.
static SELECTING: AtomicBool = AtomicBool::new(false);
/// The application in front, and its window title, when the last selection started.
static SOURCE: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

pub fn selecting() -> bool {
    SELECTING.load(Ordering::SeqCst)
}

/// The application and window the last selection was started from, for `{app}` and `{title}`.
pub fn source() -> (String, String) {
    SOURCE.lock().unwrap().clone()
}

/// Debug builds only: KEENSHOT_DEV_CAPTURABLE lets screenshot tools see the surfaces.
fn capturable() -> bool {
    cfg!(debug_assertions) && std::env::var_os("KEENSHOT_DEV_CAPTURABLE").is_some()
}

pub fn surface<'a>(app: &'a AppHandle, label: &str, route: &str) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let url = WebviewUrl::App(format!("index.html?surface={route}").into());
    WebviewWindowBuilder::new(app, label, url)
        .title("KeenShot")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .content_protected(!capturable())
}

fn overlays(app: &AppHandle) -> impl Iterator<Item = WebviewWindow> {
    app.webview_windows().into_iter().filter(|(label, _)| label.starts_with("overlay-")).map(|(_, window)| window)
}

/// Creates one hidden selection overlay per monitor. Kept for the whole session:
/// creating one on demand would cost far more than the 150 ms allowed before the selection shows.
// ponytail: monitors are read once at launch; rebuild the overlays on a display change when that is needed.
pub fn init_overlays(app: &AppHandle) -> tauri::Result<()> {
    for (index, monitor) in app.available_monitors()?.iter().enumerate() {
        let window = surface(app, &format!("overlay-{index}"), "overlay")
            .skip_taskbar(true)
            .always_on_top(true)
            .visible(false)
            .focused(false)
            .build()?;
        window.set_position(*monitor.position())?;
        window.set_size(*monitor.size())?;
    }
    Ok(())
}

/// Shows an overlay once while its page is empty: the first show of a window is several
/// times slower than the next ones, so it is paid at launch instead of on the first capture.
pub fn warm_overlay(window: &WebviewWindow) -> tauri::Result<()> {
    window.set_ignore_cursor_events(true)?;
    window.show()?;
    thread::sleep(Duration::from_millis(300));
    if !SELECTING.load(Ordering::SeqCst) {
        window.hide()?;
    }
    window.set_ignore_cursor_events(false)
}

/// Dims every screen and gives the keyboard to the overlay under the pointer.
pub fn show_overlays(app: &AppHandle) -> tauri::Result<()> {
    // Read before an overlay takes the focus.
    *SOURCE.lock().unwrap() = crate::shell::foreground();
    SELECTING.store(true, Ordering::SeqCst);
    crate::thumbs::refresh(app); // the stack steps aside for the selection
    let cursor = app.cursor_position()?;
    for window in overlays(app) {
        window.show()?;
        let (origin, size) = (window.outer_position()?, window.outer_size()?);
        let (x, y) = (cursor.x - origin.x as f64, cursor.y - origin.y as f64);
        if x >= 0.0 && y >= 0.0 && x < size.width as f64 && y < size.height as f64 {
            window.set_focus()?;
        }
    }
    app.emit("overlay:show", ())
}

/// Asks every overlay page to empty itself; each one then hides its window (`hide_overlay`).
pub fn dismiss_overlays(app: &AppHandle) -> tauri::Result<()> {
    SELECTING.store(false, Ordering::SeqCst);
    crate::thumbs::refresh(app);
    app.emit("overlay:reset", ())
}

/// The area shortcut: starts a selection, or cancels the one in progress.
pub fn toggle_overlays(app: &AppHandle) -> tauri::Result<()> {
    if SELECTING.load(Ordering::SeqCst) {
        dismiss_overlays(app)
    } else {
        show_overlays(app)
    }
}

pub fn hide_overlay(window: &WebviewWindow) -> tauri::Result<()> {
    if SELECTING.load(Ordering::SeqCst) {
        return Ok(()); // a new selection started before the page finished resetting
    }
    window.hide()
}

/// Opens the preferences window, or brings it forward. Destroyed when closed.
pub fn open_preferences(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("preferences") {
        return window.set_focus();
    }
    surface(app, "preferences", "preferences")
        .inner_size(860.0 + 2.0 * MARGIN, 660.0 + 2.0 * MARGIN)
        .center()
        .build()?;
    Ok(())
}

/// Opens a menu above `anchor` (physical pixels), kept inside the work area of its screen. `route` names
/// the menu for `Menu.tsx` and `height` is that of its rows, in logical pixels.
/// It closes itself as soon as it loses the focus: a pick, a click elsewhere, another surface.
pub fn open_menu(app: &AppHandle, anchor: PhysicalPosition<f64>, route: &str, height: f64) -> tauri::Result<()> {
    if let Some(open) = app.get_webview_window("menu") {
        return open.close();
    }
    let Some(monitor) = app.monitor_from_point(anchor.x, anchor.y)? else {
        return Ok(());
    };
    let scale = monitor.scale_factor();
    let (width, height, margin) = (MENU_WIDTH * scale, height * scale, MARGIN * scale);
    let area = monitor.work_area();
    let (left, top) = (area.position.x as f64, area.position.y as f64);
    let gap = 8.0 * scale;
    let x = (anchor.x - width / 2.0).clamp(left + gap, (left + area.size.width as f64 - width - gap).max(left + gap));
    let y = (anchor.y - height).clamp(top + gap, (top + area.size.height as f64 - height - gap).max(top + gap));

    let window = surface(app, "menu", route).skip_taskbar(true).always_on_top(true).visible(false).build()?;
    // A logical size: when the window lands on a screen of another scale, Windows rescales it
    // after these calls return, and a size given in physical pixels would come out wrong.
    window.set_position(PhysicalPosition::new(x - margin, y - margin))?;
    window.set_size(LogicalSize::new((width + 2.0 * margin) / scale, (height + 2.0 * margin) / scale))?;
    let menu = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            crate::thumbs::menu_closed(menu.app_handle());
        }
        if let WindowEvent::Focused(false) = event {
            // The focus bounces while the web view takes it at opening: close only if it stays lost.
            let menu = menu.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(100));
                if !menu.is_focused().unwrap_or(false) {
                    let _ = menu.close();
                }
            });
        }
    });
    window.show()?;
    // Showing is not enough after a click on the taskbar, which keeps the focus: take it, or the menu never closes.
    window.set_focus()
}
