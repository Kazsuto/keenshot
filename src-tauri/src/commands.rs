//! Commands the UI may call. Keep in sync with `src/commands.ts`, the typed side of this contract.

use serde::Serialize;
use tauri::ipc::Response;
use tauri::{AppHandle, WebviewWindow};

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
