//! KeenShot's windows ("surfaces"). Each one loads the UI route `index.html?surface=<name>`.
//!
//! Every surface is excluded from screen captures, so it shows neither in a
//! capture nor in the backdrop of another surface's glass.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Transparent ring around a glass window, for its shadow. Same value as `--gc-margin` in the UI.
const MARGIN: f64 = 60.0;

/// True between `show_overlays` and `dismiss_overlays`.
static SELECTING: AtomicBool = AtomicBool::new(false);

/// Debug builds only: KEENSHOT_DEV_CAPTURABLE lets screenshot tools see the surfaces.
fn capturable() -> bool {
    cfg!(debug_assertions) && std::env::var_os("KEENSHOT_DEV_CAPTURABLE").is_some()
}

fn surface<'a>(app: &'a AppHandle, label: &str, route: &str) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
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
    SELECTING.store(true, Ordering::SeqCst);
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
    app.emit("overlay:reset", ())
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
