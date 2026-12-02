//! Commands the UI may call. Keep in sync with `src/commands.ts`, the typed side of this contract.

use std::path::PathBuf;

use serde::Serialize;
use tauri::ipc::Response;
use tauri::{AppHandle, WebviewWindow};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};

use crate::settings::{self, Settings};
use crate::thumbs::{self, Action, View};
use crate::{capture, glass, output, surfaces};

/// Debug builds print each surface call, so a run can be checked from the terminal.
pub fn trace(message: std::fmt::Arguments) {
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
pub fn preferences_open(app: AppHandle) -> tauri::Result<()> {
    surfaces::open_preferences(&app)
}

/// Starts an area selection: dims every screen.
#[tauri::command]
pub fn selection_start(app: AppHandle) -> tauri::Result<()> {
    surfaces::show_overlays(&app)
}

/// Ends the selection and captures the rectangle traced on the calling overlay,
/// given in physical pixels from the top left corner of its screen. The image becomes a thumbnail.
#[tauri::command(async)]
pub fn selection_capture(
    app: AppHandle,
    window: WebviewWindow,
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
        shot.width(),
        shot.height(),
        start.elapsed().as_secs_f64() * 1000.0
    ));
    // Debug builds only: KEENSHOT_DEV_SAVE=<folder> also writes the shot there, to look at it.
    if cfg!(debug_assertions) {
        if let Some(folder) = std::env::var_os("KEENSHOT_DEV_SAVE") {
            shot.save(std::path::Path::new(&folder).join("capture.png")).map_err(|error| error.to_string())?;
        }
    }
    thumbs::push(&app, shot, window.scale_factor().map_err(|error| error.to_string())?);
    Ok(())
}

#[tauri::command]
pub fn settings_get(app: AppHandle) -> Settings {
    settings::get(&app)
}

/// Replaces the settings the preferences change. The folder and the counter stay as they are:
/// only `folder_pick` and the captures change them.
#[tauri::command]
pub fn settings_set(app: AppHandle, settings: Settings) -> Result<Settings, String> {
    settings::update(&app, |current| {
        *current = Settings { folder: current.folder.clone(), counter: current.counter, ..settings }
    })
}

/// The file name `template` would give a capture taken now from the window in front.
#[tauri::command]
pub fn name_preview(app: AppHandle, template: String) -> String {
    let current = settings::get(&app);
    let (app_name, title) = crate::shell::foreground();
    output::name(&template, &crate::shell::moment(app_name, title), current.counter, current.format)
}

#[derive(Serialize)]
pub struct Folder {
    path: PathBuf,
    usable: bool,
}

/// The captures folder, and whether KeenShot can write to it.
#[tauri::command(async)]
pub fn folder_info(app: AppHandle) -> Result<Folder, String> {
    let path = settings::folder(&app, &settings::get(&app))?;
    let usable = settings::usable(&path).inspect_err(|error| eprintln!("folder {path:?}: {error}")).is_ok();
    Ok(Folder { path, usable })
}

/// Asks for a new captures folder. A folder KeenShot cannot write to is refused and returned unusable;
/// the captures keep going to the previous one. `None` when the user cancels.
#[tauri::command(async)]
pub fn folder_pick(app: AppHandle, window: WebviewWindow) -> Result<Option<Folder>, String> {
    let start = settings::folder(&app, &settings::get(&app))?;
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
    let Some(path) = crate::shell::pick_folder(owner, start)? else {
        return Ok(None);
    };
    if let Err(error) = settings::usable(&path) {
        eprintln!("folder {path:?}: {error}");
        return Ok(Some(Folder { path, usable: false }));
    }
    settings::update(&app, |settings| settings.folder = Some(path.clone()))?;
    Ok(Some(Folder { path, usable: true }))
}

#[tauri::command]
pub fn thumbs_state(app: AppHandle) -> View {
    thumbs::view(&app)
}

/// PNG of a thumbnail's image, at the size its box shows.
#[tauri::command(async)]
pub fn thumb_image(app: AppHandle, id: u64) -> Result<Response, String> {
    thumbs::preview(&app, id).map(Response::new)
}

/// Runs an action on one thumbnail (`id`) or on the whole stack.
#[tauri::command(async)]
pub fn thumb_do(app: AppHandle, action: Action, id: Option<u64>) -> Result<(), String> {
    thumbs::act(&app, action, id)
}

/// The pointer entered thumbnail `id`, or left the one it was on.
// Not async: an enter and a leave must run in the order the pointer made them.
#[tauri::command]
pub fn thumb_hover(app: AppHandle, id: Option<u64>) {
    thumbs::hover(&app, id);
}

/// Drags the file of a thumbnail out of KeenShot; returns once the mouse button is released.
#[tauri::command(async)]
pub fn thumb_drag(app: AppHandle, id: u64) -> Result<(), String> {
    let result = thumbs::drag(&app, id);
    trace(format_args!("thumb_drag {id} {result:?}"));
    result
}

#[tauri::command(async)]
pub fn overlay_ready(window: WebviewWindow) -> tauri::Result<()> {
    trace(format_args!("overlay_ready {}", window.label()));
    surfaces::warm_overlay(&window)
}

#[tauri::command]
pub fn overlay_dismiss(app: AppHandle) -> tauri::Result<()> {
    surfaces::dismiss_overlays(&app)
}

#[tauri::command]
pub fn overlay_hide(window: WebviewWindow) -> tauri::Result<()> {
    trace(format_args!("overlay_hide {}", window.label()));
    surfaces::hide_overlay(&window)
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
