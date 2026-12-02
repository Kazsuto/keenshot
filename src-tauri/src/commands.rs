//! Commands the UI may call. Keep in sync with `src/commands.ts`, the typed side of this contract.

use serde::Serialize;
use tauri::ipc::Response;
use tauri::{AppHandle, State, WebviewWindow};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};

use crate::capture::{self, LastShot};
use crate::{glass, surfaces};

/// Debug builds print each surface call, so a run can be checked from the terminal.
fn trace(message: std::fmt::Arguments) {
    if cfg!(debug_assertions) {
        eprintln!("{message}");
    }
}

#[derive(Serialize)]
pub struct AppInfo {
    name: String,
    version: String,
}

#[tauri::command]
pub fn app_info(app: AppHandle) -> AppInfo {
    let package = app.package_info();
    AppInfo { name: package.name.clone(), version: package.version.to_string() }
}

#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

#[tauri::command(async)]
pub fn preferences_open(app: AppHandle) -> Result<(), String> {
    surfaces::open_preferences(&app).map_err(|error| error.to_string())
}

/// Starts an area selection: dims every screen.
#[tauri::command]
pub fn selection_start(app: AppHandle) -> Result<(), String> {
    surfaces::show_overlays(&app).map_err(|error| error.to_string())
}

/// Ends the selection and captures the rectangle traced on the calling overlay,
/// given in physical pixels from the top left corner of its screen. The image stays in memory.
#[tauri::command(async)]
pub fn selection_capture(
    app: AppHandle,
    window: WebviewWindow,
    last: State<LastShot>,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> Result<(), String> {
    // The overlays are excluded from captures: no need to wait for them to hide.
    surfaces::dismiss_overlays(&app).map_err(|error| error.to_string())?;
    let handle = window.hwnd().map_err(|error| error.to_string())?;
    let monitor = unsafe { MonitorFromWindow(HWND(handle.0), MONITOR_DEFAULTTONEAREST) };
    let start = std::time::Instant::now();
    let shot = capture::area(monitor.0, x, y, width, height)?;
    trace(format_args!(
        "selection_capture {} {}x{} {:.1} ms",
        window.label(),
        shot.width,
        shot.height,
        start.elapsed().as_secs_f64() * 1000.0
    ));
    // Debug builds only: KEENSHOT_DEV_SAVE=<folder> also writes the shot there, to look at it.
    if cfg!(debug_assertions) {
        if let Some(folder) = std::env::var_os("KEENSHOT_DEV_SAVE") {
            let file = glass::bmp(shot.width as i32, shot.height as i32, 32, &shot.bgra);
            std::fs::write(std::path::Path::new(&folder).join("capture.bmp"), file).map_err(|error| error.to_string())?;
        }
    }
    *last.0.lock().unwrap() = Some(shot);
    Ok(())
}

#[tauri::command(async)]
pub fn overlay_ready(window: WebviewWindow) -> Result<(), String> {
    trace(format_args!("overlay_ready {}", window.label()));
    surfaces::warm_overlay(&window).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn overlay_dismiss(app: AppHandle) -> Result<(), String> {
    surfaces::dismiss_overlays(&app).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn overlay_hide(window: WebviewWindow) -> Result<(), String> {
    trace(format_args!("overlay_hide {}", window.label()));
    surfaces::hide_overlay(&window).map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn glass_backdrop(window: WebviewWindow) -> Result<Response, String> {
    let origin = window.outer_position().map_err(|error| error.to_string())?;
    let size = window.outer_size().map_err(|error| error.to_string())?;
    let start = std::time::Instant::now();
    let shot = glass::backdrop(origin.x, origin.y, size.width as i32, size.height as i32);
    trace(format_args!("glass_backdrop {} {:.1} ms", window.label(), start.elapsed().as_secs_f64() * 1000.0));
    shot.map(Response::new)
}
