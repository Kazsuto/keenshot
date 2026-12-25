//! KeenShot's windows ("surfaces"). Each one loads the UI route `index.html?surface=<name>`.
//!
//! Every surface is excluded from screen captures, so it shows neither in another tool's
//! capture nor in the backdrop of a surface's glass. KeenShot's screen shots let the menu and
//! the application's windows in while they are taken, for every capture (`with_surfaces_shown`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use image::RgbaImage;

use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, IsWindow, WM_DISPLAYCHANGE,
};

use crate::capture::{self, Notice, Target, WHOLE};
use crate::{modes, settings};

/// Transparent ring around a glass window, for its shadow. Same value as `--gc-margin` in the UI.
const MARGIN: f64 = 60.0;

/// Width of a menu in logical pixels, without its margin, and height of the tray menu:
/// that of the rows of `Menu.tsx`, 5 + 28 + 11 (separator) + 8 × 28 + 11 + 2 × 28 + 11 + 4 × 28 + 11 + 2 × 28 + 11 + 28 + 11 + 3 × 28 + 5.
const MENU_WIDTH: f64 = 268.0;
pub const TRAY_MENU: f64 = 664.0;
/// The recording's control bar, its glass in logical pixels, and its distance to the recorded area.
const RECORD_BAR: (f64, f64) = (196.0, 40.0);
const RECORD_BAR_GAP: f64 = 12.0;
/// The scrolling capture's control bar, its glass in logical pixels.
const SCROLL_BAR: (f64, f64) = (420.0, 40.0);
/// The history band's glass, in logical pixels, and its distance to the top of the work area.
const HISTORY: (f64, f64) = (
    968.0,
    if cfg!(all(debug_assertions, feature = "studio")) {
        248.0
    } else {
        206.0
    },
);
const HISTORY_TOP: f64 = 12.0;

/// True between `show_overlays` and `dismiss_overlays`.
static SELECTING: AtomicBool = AtomicBool::new(false);
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
static MANUAL: Mutex<Option<String>> = Mutex::new(None);

#[cfg(all(not(test), debug_assertions, feature = "studio"))]
pub fn manual_overlay(label: &str) -> bool {
    selecting()
        && MANUAL
            .lock()
            .is_ok_and(|host| host.as_deref() == Some(label))
}
/// The selection in progress sends its capture to the editor.
static TO_EDITOR: AtomicBool = AtomicBool::new(false);
/// The selection in progress ends in a picture, which shows KeenShot's windows (`with_surfaces_shown`).
/// A recording or a scrolling capture never shows them, and neither does what their overlays show.
static PICTURE: AtomicBool = AtomicBool::new(true);

/// What a selection is for: an area capture, the all-in-one bar, an area for the editor, the bar opened
/// in its Video mode for a recording, or the area of a scrolling capture.
#[derive(serde::Deserialize, serde::Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    Area,
    Bar,
    Editor,
    Record,
    Scroll,
}

/// What the overlays show: a selection, and which one has the bar.
#[derive(serde::Serialize, Clone)]
struct Showing {
    start: Start,
    /// The overlay under the pointer, or of the screen a link named.
    host: Option<String>,
    /// The area the bar opens with (x, y, width, height in physical pixels), from a link.
    area: Option<(u32, u32, u32, u32)>,
    /// A `keenshot://` link opened it: Enter starts nothing until the user clicks in the selection.
    link: bool,
}

/// An area being recorded, for the overlays: `host` dims around it, or only frames it when `dim` is off;
/// the others dim whole unless `only`.
#[derive(serde::Serialize, Clone)]
struct Recording {
    host: Option<String>,
    area: (u32, u32, u32, u32),
    dim: bool,
    only: bool,
    /// Drawn as the settings of the projects say (`ProjectLook`).
    project: bool,
}
/// The application in front, and its window title, when the last capture started.
static SOURCE: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));
/// With the screen frozen, the shot of each overlay's screen taken before it showed, by overlay label.
type Shot = (Arc<RgbaImage>, Option<Notice>);
static FROZEN: Mutex<Vec<(String, Shot)>> = Mutex::new(Vec::new());

pub fn selecting() -> bool {
    SELECTING.load(Ordering::SeqCst)
}

#[cfg(test)]
pub fn trial_selection(active: bool) {
    SELECTING.store(active, Ordering::SeqCst);
}

/// The last selection was started for the editor.
pub fn to_editor() -> bool {
    TO_EDITOR.load(Ordering::SeqCst)
}

/// The application and window the last capture was started from, for `{app}` and `{title}`.
pub fn source() -> (String, String) {
    SOURCE.lock().unwrap().clone()
}

pub fn set_source(source: (String, String)) {
    *SOURCE.lock().unwrap() = source;
}

/// The monitor (`HMONITOR`) a window is on.
pub fn monitor_of(window: &WebviewWindow) -> Result<isize, String> {
    let handle = window.hwnd().map_err(crate::text)?;
    // SAFETY: takes a window handle by value; with MONITOR_DEFAULTTONEAREST it returns a monitor even for a stale one.
    Ok(unsafe { MonitorFromWindow(HWND(handle.0), MONITOR_DEFAULTTONEAREST) }.0 as isize)
}

/// Debug builds only: KEENSHOT_DEV_CAPTURABLE lets screenshot tools see the surfaces.
fn capturable() -> bool {
    cfg!(debug_assertions) && std::env::var_os("KEENSHOT_DEV_CAPTURABLE").is_some()
}

/// The surfaces a KeenShot capture shows, when open: the menu and the windows of the application. The
/// selection, the messages, the bars, the countdown, the thumbnails and the pins stay out of every capture.
fn shown_in_captures(label: &str) -> bool {
    matches!(
        label,
        "menu" | "preferences" | "library" | "history" | "welcome"
    ) || label.starts_with("editor-")
        || label.starts_with("retouch-")
}

/// The labels of the surfaces let into captures, once per shot in progress that let them in.
/// Only the main thread touches it, and it also applies the protection, so the end of one shot
/// never shuts out a window that another shot still shows.
static SHOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Counts `label` in `SHOWN` (`shown`) or out of it, and tells whether it is still let in.
fn count_shown(counted: &mut Vec<String>, label: &str, shown: bool) -> bool {
    if shown {
        counted.push(label.to_string());
    } else if let Some(index) = counted.iter().position(|one| one == label) {
        counted.swap_remove(index);
    }
    counted.iter().any(|one| one == label)
}

/// Lets `labels` into captures, or out again, on the main thread, and returns once it is applied: from
/// another thread, a protection change is only a message to the event loop.
fn let_in(app: &AppHandle, labels: Vec<String>, shown: bool) {
    if labels.is_empty() {
        return;
    }
    let (done, applied) = std::sync::mpsc::channel();
    let windows = app.clone();
    let queued = app.run_on_main_thread(move || {
        let mut counted = SHOWN.lock().unwrap();
        for label in labels {
            let still = count_shown(&mut counted, &label, shown);
            if let Some(window) = windows.get_webview_window(&label) {
                let _ = window.set_content_protected(!still && !capturable());
            }
        }
        let _ = done.send(());
    });
    if queued.is_ok() {
        let _ = applied.recv();
    }
}

/// The surfaces in the way of a shot of `screens`: open, of `shown_in_captures`, and over one of them.
/// A minimized window sits far outside every screen.
fn in_the_shot(app: &AppHandle, screens: &[RECT]) -> Vec<String> {
    let over = |window: &WebviewWindow| {
        let (Ok(position), Ok(size)) = (window.outer_position(), window.outer_size()) else {
            return false;
        };
        let (right, bottom) = (
            position.x + size.width as i32,
            position.y + size.height as i32,
        );
        screens.iter().any(|screen| {
            position.x < screen.right
                && screen.left < right
                && position.y < screen.bottom
                && screen.top < bottom
        })
    };
    app.webview_windows()
        .into_iter()
        .filter(|(label, window)| {
            shown_in_captures(label) && window.is_visible().unwrap_or(false) && over(window)
        })
        .map(|(label, _)| label)
        .collect()
}

/// Runs `shoot` with the open surfaces of `shown_in_captures` over the `monitors` it shoots let into
/// captures, and shut out again after, even if it panics. Meanwhile, any other capture running sees
/// them too: the protection is the window's, not the capturer's. So while a recording or a scrolling
/// capture runs, nothing is let in and `shoot` runs as is.
pub fn with_surfaces_shown<T>(app: &AppHandle, monitors: &[isize], shoot: impl FnOnce() -> T) -> T {
    struct Shown<'a>(&'a AppHandle, Vec<String>);
    impl Drop for Shown<'_> {
        fn drop(&mut self) {
            let_in(self.0, std::mem::take(&mut self.1), false);
        }
    }
    if crate::record::busy() || crate::scroll::busy() {
        crate::commands::trace(format_args!("shot without the surfaces: a recording runs"));
        return shoot();
    }
    let screens: Vec<RECT> = monitors
        .iter()
        .filter_map(|&monitor| capture::monitor_rect(monitor).ok())
        .collect();
    let labels = in_the_shot(app, &screens);
    let lifted = !labels.is_empty();
    let _shown = Shown(app, labels.clone());
    if lifted {
        let_in(app, labels, true);
        // ponytail: a fixed wait for DWM to compose the windows let in; poll the affinity if a shot still misses one.
        thread::sleep(Duration::from_millis(60));
    }
    shoot()
}

/// Hides the tray menu at once, so a capture picked in it never shows it. Its page closes it later.
pub fn hide_menu(app: &AppHandle) {
    if let Some(menu) = app.get_webview_window("menu") {
        let _ = menu.hide();
    }
}

/// Waits, a few seconds at most, until no surface is let into a capture: a glass shot taken meanwhile
/// would show them, its own window among them.
pub fn wait_all_shut_out() {
    let start = Instant::now();
    while !SHOWN.lock().unwrap().is_empty() && start.elapsed() < Duration::from_secs(4) {
        thread::sleep(Duration::from_millis(10));
    }
}

/// The WebView2 switches of every surface: Tauri's own, and no component updates, which WebView2 would
/// otherwise fetch from Microsoft a minute after launch. KeenShot's only request is the update check.
const BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-component-update";

/// A surface's window. One a `keenshot://` link opens is built unfocusable, so showing it cannot take the
/// keyboard (`focused(false)` lasts only while it is built), and its page reads `link=1`: `shown` makes it
/// focusable once on screen, and a click then gives it the keyboard.
pub fn surface<'a>(
    app: &'a AppHandle,
    label: &str,
    route: &str,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let linked = crate::links::running();
    let link = if linked { "&link=1" } else { "" };
    let studio = if cfg!(all(debug_assertions, feature = "studio")) {
        "&studio=1"
    } else {
        ""
    };
    let url = WebviewUrl::App(format!("index.html?surface={route}{link}{studio}").into());
    WebviewWindowBuilder::new(app, label, url)
        .focusable(!linked)
        .additional_browser_args(BROWSER_ARGS)
        .title("KeenShot")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .content_protected(!capturable())
        .on_navigation(|url| {
            let own = own_page(url);
            if !own {
                crate::commands::trace(format_args!("navigation refused: {url}"));
            }
            own
        })
}

/// The window of a page made to be printed, never shown: `label` is the only folder it reads, and it stays there.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn unseen<'a>(
    app: &'a AppHandle,
    label: &str,
) -> Result<WebviewWindowBuilder<'a, tauri::Wry, AppHandle>, String> {
    let url = format!("asset://localhost/{label}/");
    let url = WebviewUrl::CustomProtocol(url.parse().map_err(|_| "invalid page")?);
    let home = format!("/{label}/");
    let window = WebviewWindowBuilder::new(app, label, url)
        .visible(false)
        .focused(false)
        .focusable(false)
        .skip_taskbar(true)
        .on_navigation(move |url| url.host_str() == Some("asset.localhost") && url.path() == home);
    // Windows refuses two sets of switches for one profile: the same as the other windows.
    #[cfg(not(test))]
    let window = window.additional_browser_args(BROWSER_ARGS);
    #[cfg(test)]
    let window = window.data_directory(app.state::<std::path::PathBuf>().join("profile"));
    Ok(window)
}

/// Whether a surface may go to `url`: the app's own pages only, and the dev server in a debug build. A link
/// dropped on a page before its own drop guard is ready would otherwise replace the page.
fn own_page(url: &tauri::Url) -> bool {
    let at = (url.scheme(), url.host_str(), url.port());
    let dev = cfg!(debug_assertions) && at == ("http", Some("localhost"), Some(1420));
    dev || matches!(
        at,
        ("http" | "https", Some("tauri.localhost"), None) | ("tauri", Some("localhost"), None)
    )
}

/// The glass windows that are open (label, handle), each with whether it takes the pointer now.
static RINGED: Mutex<Vec<(String, isize, bool)>> = Mutex::new(Vec::new());

/// Whether `point` is over the glass of a window: inside its `frame`, `margin` away from its edges
/// (physical pixels).
fn over_glass(point: POINT, frame: RECT, margin: i32) -> bool {
    (frame.left + margin..frame.right - margin).contains(&point.x)
        && (frame.top + margin..frame.bottom - margin).contains(&point.y)
}

/// Has the pointer go through the transparent margin of a glass window to what lies under it: without this,
/// a ring of `MARGIN` around the glass takes every click and shows nothing. Windows lets a whole window
/// through or none of it, so the pointer is watched while such a window is open.
// ponytail: a 40 ms poll while a glass window is open, as for a locked pin; a mouse hook if this ever shows in a profile.
fn through_margin(app: &AppHandle, window: &WebviewWindow) {
    let Ok(handle) = window.hwnd() else { return };
    let mut ringed = RINGED.lock().unwrap();
    // Checked under the same lock as the watcher gives up: no glass window goes unwatched.
    let watched = !ringed.is_empty();
    ringed.push((window.label().to_string(), handle.0 as isize, true));
    if watched {
        return;
    }
    let app = app.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(40));
        // Read from Windows, not from the windows themselves: asking them waits on the main thread, which
        // may be opening a glass window and waiting for this lock.
        let turned: Vec<(String, bool)> = {
            let mut ringed = RINGED.lock().unwrap();
            // SAFETY: IsWindow accepts any handle value, valid or not.
            ringed.retain(|(_, handle, _)| unsafe { IsWindow(Some(HWND(*handle as _))) }.as_bool());
            if ringed.is_empty() {
                return;
            }
            let mut pointer = POINT::default();
            // A drag begun on the glass (a slider, the title bar) goes on outside it.
            // SAFETY: reads a key state, no pointer.
            let dragging = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
            // SAFETY: `pointer` is a writable POINT.
            if dragging || unsafe { GetCursorPos(&mut pointer) }.is_err() {
                continue;
            }
            let turn = |(label, handle, catching): &mut (String, isize, bool)| {
                let (window, mut frame) = (HWND(*handle as _), RECT::default());
                // SAFETY: `frame` is a writable RECT; a window closed meanwhile only makes the call fail.
                unsafe { GetWindowRect(window, &mut frame) }.ok()?;
                // SAFETY: takes a handle by value; a closed window returns 0.
                let margin = (MARGIN * unsafe { GetDpiForWindow(window) } as f64 / 96.0) as i32;
                let over = over_glass(pointer, frame, margin);
                (over != std::mem::replace(catching, over)).then(|| (label.clone(), over))
            };
            ringed.iter_mut().filter_map(turn).collect()
        };
        for (label, over) in turned {
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.set_ignore_cursor_events(!over);
            }
        }
    });
}

/// The screen at a point, in physical pixels, or the main one.
pub fn monitor_at(app: &AppHandle, x: f64, y: f64) -> tauri::Result<tauri::Monitor> {
    match app.monitor_from_point(x, y)? {
        Some(monitor) => Ok(monitor),
        None => app.primary_monitor()?.ok_or(tauri::Error::WindowNotFound),
    }
}

/// The screen under the pointer, or the main one.
pub fn pointer_monitor(app: &AppHandle) -> tauri::Result<tauri::Monitor> {
    let cursor = app.cursor_position()?;
    monitor_at(app, cursor.x, cursor.y)
}

/// Opens a plain window, with the system's shadow and rounded corners, which the user moves, resizes and
/// maximizes, centred on the screen under the pointer. `size` gets that screen's scale and nine tenths of
/// its work area, and gives the window's, all in logical pixels. Install the empty editor's file target
/// before showing it. Other editors receive HTML drops. `closed` runs when the window is destroyed.
pub fn open_plain(
    app: &AppHandle,
    label: &str,
    route: &str,
    smallest: (f64, f64),
    file_target: bool,
    size: impl FnOnce(f64, (f64, f64)) -> (f64, f64),
    closed: fn(&AppHandle, &str),
) -> tauri::Result<()> {
    let monitor = pointer_monitor(app)?;
    let (scale, area) = (monitor.scale_factor(), monitor.work_area());
    let size = size(
        scale,
        (
            area.size.width as f64 / scale * 0.9,
            area.size.height as f64 / scale * 0.9,
        ),
    );
    let x = area.position.x as f64 + (area.size.width as f64 - size.0 * scale) / 2.0;
    let y = area.position.y as f64 + (area.size.height as f64 - size.1 * scale) / 2.0;
    let window = surface(app, label, route)
        // Neither the window nor the webview may grant asset access to dropped paths.
        .drag_and_drop(false)
        .disable_drag_drop_handler()
        .transparent(false)
        .shadow(true)
        .resizable(true)
        .min_inner_size(smallest.0, smallest.1)
        .visible(false)
        .build()?;
    if file_target {
        crate::editor::file_drop::install(&window).inspect_err(|_| {
            let _ = window.destroy();
        })?;
    }
    // A logical size after the position: see `open_menu`.
    window.set_position(PhysicalPosition::new(x, y))?;
    window.set_size(LogicalSize::new(size.0, size.1))?;
    let (app, label) = (app.clone(), label.to_string());
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            closed(&app, &label);
        }
    });
    window.show()?;
    shown(&window)
}

/// A surface just shown takes the keyboard, unless a link opened it: then it only becomes focusable (`surface`).
pub fn shown(window: &WebviewWindow) -> tauri::Result<()> {
    match crate::links::running() {
        true => window.set_focusable(true),
        false => window.set_focus(),
    }
}

fn overlays(app: &AppHandle) -> impl Iterator<Item = WebviewWindow> {
    app.webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with("overlay-"))
        .map(|(_, window)| window)
}

/// A screen as its overlay covers it: position and size in physical pixels, and scale.
#[derive(PartialEq, Clone, Copy, Debug)]
struct Screen {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    scale: f64,
}

/// The screens the overlays were placed on, in Windows' order: `overlay-<index>` covers the screen of that index.
static SCREENS: Mutex<Vec<Screen>> = Mutex::new(Vec::new());

/// The indexes of the screens of `now` whose overlay must be placed again, or made: a screen plugged in,
/// or one whose position, resolution or scale changed since `made`.
fn changed(made: &[Screen], now: &[Screen]) -> Vec<usize> {
    (0..now.len())
        .filter(|&index| made.get(index) != Some(&now[index]))
        .collect()
}

/// Gives each screen its hidden selection overlay, and closes the overlays of screens unplugged: at launch,
/// and each time Windows says the screens changed. The overlays are kept between selections: creating
/// one on demand would cost far more than the 150 ms allowed before the selection shows. Never call it
/// from an event handler of the main thread, where creating a window deadlocks.
// ponytail: a change of scale alone sends no WM_DISPLAYCHANGE; the overlays follow it at the next change of screens.
pub fn sync_overlays(app: &AppHandle) -> tauri::Result<()> {
    let now: Vec<Screen> = app
        .available_monitors()?
        .iter()
        .map(|monitor| Screen {
            position: *monitor.position(),
            size: *monitor.size(),
            scale: monitor.scale_factor(),
        })
        .collect();
    let mut made = SCREENS.lock().unwrap();
    // An overlay closed by anything else than this function is made again.
    let lost = |index: &usize| {
        app.get_webview_window(&format!("overlay-{index}"))
            .is_none()
    };
    let changed = changed(&made, &now);
    let fix: Vec<usize> = (0..now.len())
        .filter(|index| changed.contains(index) || lost(index))
        .collect();
    for &index in &fix {
        let label = format!("overlay-{index}");
        let window = match app.get_webview_window(&label) {
            Some(window) => window,
            // Focusable even when a link remade it: the overlays last, and take Escape.
            None => surface(app, &label, "overlay")
                .skip_taskbar(true)
                .always_on_top(true)
                .visible(false)
                .focusable(true)
                .focused(false)
                .build()?,
        };
        window.set_position(now[index].position)?;
        window.set_size(now[index].size)?;
    }
    for index in now.len()..made.len() {
        if let Some(window) = app.get_webview_window(&format!("overlay-{index}")) {
            window.destroy()?;
        }
    }
    if !fix.is_empty() || made.len() > now.len() {
        crate::commands::trace(format_args!(
            "overlays placed {fix:?} of {} screens, was {}",
            now.len(),
            made.len()
        ));
    }
    *made = now;
    Ok(())
}

/// Places the overlays again on a thread of their own, as `sync_overlays` asks.
fn resync(app: AppHandle) {
    thread::spawn(move || {
        if let Err(error) = sync_overlays(&app) {
            eprintln!("overlays: {error}");
        }
        // Windows moves the windows of a screen that left, some time after it said so.
        #[cfg(all(not(test), debug_assertions, feature = "studio"))]
        for _ in 0..5 {
            if crate::record::state().project.is_none() {
                break;
            }
            if let Err(error) = reach_tools(&app) {
                eprintln!("tools of the take: {error}");
            }
            thread::sleep(Duration::from_millis(400));
        }
    });
}

/// Places the overlays again each time Windows says the screens changed (plugged in, unplugged, another
/// resolution), as told to `window`, a window kept for the whole session. Call it on the main thread.
pub fn watch_screens(app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    static APP: OnceLock<AppHandle> = OnceLock::new();
    unsafe extern "system" fn on_message(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        #[cfg(all(not(test), debug_assertions, feature = "studio"))]
        crate::record::project::live::system_event(message, wparam.0 as u32);
        if message == WM_DISPLAYCHANGE {
            if let Some(app) = APP.get().cloned() {
                // Off the main thread, which is in an event handler here.
                resync(app);
            }
        }
        // SAFETY: passes this subclass procedure's own arguments on, as Windows expects.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }
    let _ = APP.set(app.clone());
    let handle = window.hwnd().map_err(crate::text)?;
    // SAFETY: `handle` is the window this session keeps open, subclassed on its own (main) thread as the API requires; `on_message` matches SUBCLASSPROC.
    match unsafe { SetWindowSubclass(HWND(handle.0), Some(on_message), 1, 0) }.as_bool() {
        true => {
            #[cfg(all(not(test), debug_assertions, feature = "studio"))]
            crate::record::project::live::watch_session(window, HWND(handle.0))?;
            Ok(())
        }
        false => Err("cannot watch the screens".into()),
    }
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

/// Dims every screen and gives the keyboard to the overlay under the pointer. To freeze the screen,
/// each one is shot before any overlay shows, while a menu or a hover state is still there.
/// For the bar, that overlay shows the all-in-one bar and the others stay inert.
pub fn show_overlays(app: &AppHandle, start: Start) -> tauri::Result<()> {
    show_overlays_on(app, start, None, None, modes::Then::Settings).map(drop)
}

/// `show_overlays` as a link asks: the keyboard and the bar on the overlay `screen`
/// rather than the one under the pointer, opening with `area`; the capture of the selection does `then`.
/// False when the screens are taken and no selection opened.
pub fn show_overlays_on(
    app: &AppHandle,
    start: Start,
    screen: Option<&str>,
    area: Option<(u32, u32, u32, u32)>,
    then: modes::Then,
) -> tauri::Result<bool> {
    // A recording or a scrolling capture owns the screens until it ends, and an open selection keeps its
    // action, mode and area: a link or the taskbar never takes it over (the selection shortcuts dismiss it first).
    if crate::record::busy() || crate::scroll::busy() || selecting() {
        crate::commands::trace(format_args!("selection refused: the screens are taken"));
        return Ok(false);
    }
    // An overlay closed by something else (a WM_CLOSE from another program) is made again for the next
    // selection, off this thread as `sync_overlays` asks.
    if overlays(app).count() < SCREENS.lock().unwrap().len() {
        resync(app.clone());
    }
    // Any other selection ends an agent's wait for an interactive capture.
    if then != modes::Then::Agent {
        crate::agent::abandoned(bridge::Code::Cancelled, "another selection started");
    }
    modes::expect(then);
    TO_EDITOR.store(start == Start::Editor, Ordering::SeqCst);
    PICTURE.store(
        !matches!(start, Start::Record | Start::Scroll),
        Ordering::SeqCst,
    );
    // Read before an overlay takes the focus.
    set_source(crate::shell::foreground());
    let settings = settings::get(app);
    modes::hide_icons(&settings, settings.freeze);
    if settings.freeze {
        freeze(app, settings.method);
    }
    SELECTING.store(true, Ordering::SeqCst);
    crate::thumbs::refresh(app); // the stack steps aside for the selection
    let cursor = app.cursor_position()?;
    let mut host = None;
    for window in overlays(app) {
        window.show()?;
        let (origin, size) = (window.outer_position()?, window.outer_size()?);
        let (x, y) = (cursor.x - origin.x as f64, cursor.y - origin.y as f64);
        let here = match screen {
            Some(screen) => window.label() == screen,
            None => x >= 0.0 && y >= 0.0 && x < size.width as f64 && y < size.height as f64,
        };
        if here {
            window.set_focus()?;
            host = Some(window.label().to_string());
        }
    }
    let link = crate::links::running();
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    {
        *MANUAL.lock().unwrap() = host.clone().filter(|_| {
            !link && then != modes::Then::Agent && matches!(start, Start::Record | Start::Bar)
        });
    }
    app.emit(
        "overlay:show",
        Showing {
            start,
            host,
            area,
            link,
        },
    )?;
    Ok(true)
}

/// The selection becomes the recording: the overlays let the pointer through and dim the screens around
/// the area of `monitor` (or only frame it), and the control bar opens under the area. `overlay` is the one
/// the area was chosen on, if any. Fails when the settings want the bar and it could not open.
pub fn start_recording(
    app: &AppHandle,
    monitor: isize,
    rect: capture::Rect,
    overlay: Option<String>,
    settings: &settings::Settings,
) -> Result<(), String> {
    let host = let_through(app, monitor, overlay);
    let (x, y, right, bottom) = rect;
    let showing = Recording {
        host,
        area: (x, y, right - x, bottom - y),
        dim: settings.rec_dim,
        only: settings.rec_dim_only,
        project: crate::record::state().project.is_some(),
    };
    let _ = app.emit("overlay:record", showing);
    *RECORDED.lock().unwrap() = Some((monitor, rect));
    if settings.rec_bar {
        open_bar_under(app, monitor, rect, "recbar", record_bar_size())
            .map_err(|error| format!("record bar: {error}"))?;
    }
    Ok(())
}

/// As `start_recording`, for a window filmed alone: it can move anywhere, so no overlay dims or frames the screen.
/// `rect` is where it stands now, for the control bar.
#[cfg(all(not(test), debug_assertions, feature = "studio"))]
pub fn start_window_recording(
    app: &AppHandle,
    monitor: isize,
    rect: capture::Rect,
) -> Result<(), String> {
    end_selection(app).map_err(crate::text)?;
    *RECORDED.lock().unwrap() = Some((monitor, rect));
    open_bar_under(app, monitor, rect, "recbar", record_bar_size())
        .map_err(|error| format!("record bar: {error}"))
}

/// The selection ends and every overlay lets the pointer and the wheel through to the applications under it.
/// Returns the overlay of `monitor`: `overlay` if given, the one the area was chosen on.
fn let_through(app: &AppHandle, monitor: isize, overlay: Option<String>) -> Option<String> {
    leave_selection(app);
    FROZEN.lock().unwrap().clear();
    crate::thumbs::refresh(app);
    let host = overlay.or_else(|| {
        overlays(app)
            .find(|window| monitor_of(window).ok() == Some(monitor))
            .map(|window| window.label().to_string())
    });
    for window in overlays(app) {
        let _ = window.set_ignore_cursor_events(true);
        let _ = window.show();
    }
    host
}

/// The selection becomes a scrolling capture: the screens dim around the area of `monitor` and let the wheel
/// through to it, its overlay shows the preview, and the control bar opens under the area.
pub fn start_scrolling(
    app: &AppHandle,
    monitor: isize,
    rect: capture::Rect,
    overlay: Option<String>,
) {
    let host = let_through(app, monitor, overlay);
    let (x, y, right, bottom) = rect;
    let _ = app.emit(
        "overlay:scroll",
        Recording {
            host,
            area: (x, y, right - x, bottom - y),
            dim: true,
            only: false,
            project: false,
        },
    );
    if let Err(error) = open_bar_under(app, monitor, rect, "scrollbar", SCROLL_BAR) {
        eprintln!("scroll bar: {error}");
    }
}

/// The scrolling capture is over: the screens come back and its control bar closes.
pub fn end_scrolling(app: &AppHandle) {
    undim(app);
    close(app, "scrollbar");
    modes::restore_icons();
}

/// The screens come back from a recording: the overlays empty themselves and hide.
pub fn undim(app: &AppHandle) {
    for window in overlays(app) {
        let _ = window.set_ignore_cursor_events(false);
    }
    let _ = app.emit("overlay:reset", ());
}

/// The recording is over: the screens come back and the control bar closes.
pub fn end_recording(app: &AppHandle) {
    *RECORDED.lock().unwrap() = None;
    undim(app);
    close(app, "recbar");
    close(app, "prompter");
    close(app, "draw");
}

/// The screen and area of the recording in progress, for `show_record_bar`.
static RECORDED: Mutex<Option<(isize, capture::Rect)>> = Mutex::new(None);

fn record_bar_size() -> (f64, f64) {
    crate::record::state()
        .project
        .map_or(RECORD_BAR, |project| project.bar())
}

/// Opens the recording's control bar, if it is not open already (the settings can leave it out).
pub fn show_record_bar(app: &AppHandle) -> tauri::Result<()> {
    if app
        .webview_windows()
        .keys()
        .any(|label| label.starts_with("recbar-"))
    {
        return Ok(());
    }
    let Some((monitor, rect)) = *RECORDED.lock().unwrap() else {
        return Ok(());
    };
    open_bar_under(app, monitor, rect, "recbar", record_bar_size())?;
    // The recording ended while the bar was built: `end_recording` could not close it.
    if RECORDED.lock().unwrap().is_none() {
        close(app, "recbar");
    }
    Ok(())
}

/// Left, top, right and bottom.
type Sides = [f64; 4];

/// An area of `monitor`, the work area around it, and their scale, in physical pixels of the desktop.
fn around(
    app: &AppHandle,
    monitor: isize,
    rect: capture::Rect,
) -> tauri::Result<(Sides, Sides, f64)> {
    let screen = capture::monitor_rect(monitor).map_err(|_| tauri::Error::WindowNotFound)?;
    let (left, top) = (f64::from(screen.left), f64::from(screen.top));
    let area = [
        left + f64::from(rect.0),
        top + f64::from(rect.1),
        left + f64::from(rect.2),
        top + f64::from(rect.3),
    ];
    let found = app
        .monitor_from_point((area[0] + area[2]) / 2., (area[1] + area[3]) / 2.)?
        .ok_or(tauri::Error::WindowNotFound)?;
    Ok((area, work_of(&found), found.scale_factor()))
}

fn work_of(monitor: &tauri::Monitor) -> Sides {
    let work = monitor.work_area();
    let (left, top) = (f64::from(work.position.x), f64::from(work.position.y));
    [
        left,
        top,
        left + f64::from(work.size.width),
        top + f64::from(work.size.height),
    ]
}

/// Under the area, above it when the screen ends first, inside its bottom when neither fits.
fn bar_spot(area: Sides, work: Sides, (width, height): (f64, f64), gap: f64) -> (f64, f64) {
    let [left, top, right, bottom] = area;
    let y = if bottom + gap + height <= work[3] {
        bottom + gap
    } else if top - gap - height >= work[1] {
        top - gap - height
    } else {
        bottom.min(work[3]) - 2.0 * gap - height
    };
    let x = ((left + right) / 2.0 - width / 2.0)
        .clamp(work[0] + gap, (work[2] - width - gap).max(work[0] + gap));
    (x, y)
}

/// Where the user wants the bar of a project, whole on the screen.
fn project_bar_spot(
    area: Sides,
    work: Sides,
    size: (f64, f64),
    gap: f64,
    place: settings::BarPlace,
    vertical: bool,
) -> (f64, f64) {
    use settings::BarPlace;
    let (width, height) = size;
    let middle = (
        (work[0] + work[2] - width) / 2.,
        (work[1] + work[3] - height) / 2.,
    );
    let (far_x, far_y) = (work[2] - gap - width, work[3] - gap - height);
    let (x, y) = match place {
        BarPlace::Area if vertical => {
            let x = if area[2] + gap + width <= work[2] {
                area[2] + gap
            } else if area[0] - gap - width >= work[0] {
                area[0] - gap - width
            } else {
                area[2] - 2. * gap - width
            };
            (x, (area[1] + area[3] - height) / 2.)
        }
        BarPlace::Area => bar_spot(area, work, size, gap),
        BarPlace::Top => (middle.0, work[1] + gap),
        BarPlace::Bottom => (middle.0, far_y),
        BarPlace::Left => (work[0] + gap, middle.1),
        BarPlace::Right => (far_x, middle.1),
    };
    within(work, [x, y, x + width, y + height])
}

/// The place of `glass`, moved as little as it takes to be whole in `work`; its top left, where the stop button is,
/// when it is too large.
fn within(work: Sides, glass: Sides) -> (f64, f64) {
    let along = |from: usize| {
        let size = glass[from + 2] - glass[from];
        glass[from].min(work[from + 2] - size).max(work[from])
    };
    (along(0), along(1))
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn overlap(a: Sides, b: Sides) -> f64 {
    let side = |from: usize| (a[from + 2].min(b[from + 2]) - a[from].max(b[from])).max(0.);
    side(0) * side(1)
}

/// Where a tool of a take goes once the screens changed: nowhere while one of them shows it whole, else onto the
/// one that shows most of it, or the closest.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn brought_back(glass: Sides, works: &[Sides]) -> Option<(f64, f64)> {
    let moved = |work: &Sides| {
        let (x, y) = within(*work, glass);
        ((x - glass[0]).abs() + (y - glass[1]).abs(), (x, y))
    };
    let (far, spot) = works.iter().map(moved).min_by(|a, b| a.0.total_cmp(&b.0))?;
    (far > 0.).then_some(spot)
}

/// The prompter, in logical pixels.
#[cfg(all(not(test), debug_assertions, feature = "studio"))]
const PROMPTER: (f64, f64) = (560., 260.);

/// Beside the area and off the bar where the screen has room, else at the top of the screen, or at its bottom.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn prompter_spot(
    area: Sides,
    work: Sides,
    (width, height): (f64, f64),
    gap: f64,
    bar: Option<Sides>,
) -> (f64, f64) {
    let middle = (work[0] + work[2] - width) / 2.;
    let x = (area[0] + area[2] - width) / 2.;
    let y = (area[1] + area[3] - height) / 2.;
    let spots = [
        (x, area[1] - gap - height),
        (area[2] + gap, y),
        (area[0] - gap - width, y),
        (x, area[3] + gap),
        (middle, work[1] + gap),
        (middle, work[3] - gap - height),
    ];
    let glass = |(x, y): (f64, f64)| [x, y, x + width, y + height];
    let free = |spot: &(f64, f64)| {
        within(work, glass(*spot)) == *spot
            && bar.is_none_or(|bar| overlap(bar, glass(*spot)) == 0.)
    };
    let spot = spots.into_iter().find(free).unwrap_or(spots[4]);
    within(work, glass(spot))
}

/// Opens the prompter of a project's take. It never shows where a capture would show it.
#[cfg(all(not(test), debug_assertions, feature = "studio"))]
pub fn open_prompter(app: &AppHandle, monitor: isize, rect: capture::Rect) -> Result<(), String> {
    let (area, work, scale) = around(app, monitor, rect).map_err(crate::text)?;
    let bar = tools(app).find(|window| window.label().starts_with("recbar-"));
    let spot = prompter_spot(
        area,
        work,
        (PROMPTER.0 * scale, PROMPTER.1 * scale),
        RECORD_BAR_GAP * scale,
        bar.and_then(|bar| glass_of(&bar).ok())
            .map(|(glass, _)| glass),
    );
    let label = format!("prompter-{}", crate::history::now_id());
    let window = surface(app, &label, "prompter")
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .focused(false)
        .build()
        .map_err(crate::text)?;
    let placed = || {
        window.set_position(PhysicalPosition::new(spot.0, spot.1))?;
        window.set_size(LogicalSize::new(PROMPTER.0, PROMPTER.1))
    };
    let ready = placed()
        .map_err(crate::text)
        .and_then(|()| match kept_out(&window) {
            true => window.show().map_err(crate::text),
            false => Err(crate::record::project::live::EXPOSED.into()),
        });
    if ready.is_err() {
        let _ = window.close();
    }
    ready
}

/// Opens the window of the drawings of a project's take, hidden. It never takes the keyboard until the tools say so.
#[cfg(all(not(test), debug_assertions, feature = "studio"))]
pub fn open_board(app: &AppHandle) -> Result<WebviewWindow, String> {
    let label = format!("draw-{}", crate::history::now_id());
    let window = surface(app, &label, "draw")
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .focused(false)
        .focusable(false)
        .build()
        .map_err(crate::text)?;
    if !kept_out(&window) {
        // The film would show each drawing twice.
        let _ = window.close();
        return Err(crate::record::project::live::EXPOSED.into());
    }
    Ok(window)
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn boards(app: &AppHandle) -> impl Iterator<Item = WebviewWindow> {
    app.webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with("draw-"))
        .map(|(_, window)| window)
}

/// Keeps the bar and the prompter over the drawings: the bar is the way out of them.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn raise_tools(app: &AppHandle) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };
    let mut tools: Vec<_> = tools(app).collect();
    // The bar last, over everything.
    tools.sort_by_key(|window| window.label().starts_with("recbar-"));
    for window in tools {
        let Ok(handle) = window.hwnd() else { continue };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: a handle of this app; a stale one only makes the call fail.
        if let Err(error) = unsafe { SetWindowPos(handle, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) } {
            eprintln!("bar over the drawings: {error}");
        }
    }
}

/// The bar has more or less to show: it keeps its place, as far as its screen allows.
#[cfg(all(not(test), debug_assertions, feature = "studio"))]
pub fn fit_bar(app: &AppHandle, (width, height): (f64, f64)) {
    for window in tools(app).filter(|window| window.label().starts_with("recbar-")) {
        let size = LogicalSize::new(width + 2.0 * MARGIN, height + 2.0 * MARGIN);
        crate::report("bar size", window.set_size(size));
    }
    crate::report("bar place", reach_tools(app));
}

/// Whether Windows keeps `window` out of every capture. Asking it to is not enough: it can refuse.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn excluded(window: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };
    let mut affinity = 0;
    // SAFETY: `affinity` is a writable local; any handle is accepted, valid or not.
    unsafe { GetWindowDisplayAffinity(window, &mut affinity) }.is_ok()
        && affinity == WDA_EXCLUDEFROMCAPTURE.0
}

#[cfg(all(not(test), debug_assertions, feature = "studio"))]
fn kept_out(window: &WebviewWindow) -> bool {
    capturable() || window.hwnd().is_ok_and(excluded)
}

/// The bar and the prompter of the take in progress.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn tools(app: &AppHandle) -> impl Iterator<Item = WebviewWindow> {
    app.webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with("recbar-") || label.starts_with("prompter-"))
        .map(|(_, window)| window)
}

/// What such a window shows, without the ring around a glass, and the width of that ring.
#[cfg(all(not(test), debug_assertions, feature = "studio"))]
fn glass_of(window: &WebviewWindow) -> tauri::Result<(Sides, f64)> {
    let (at, size) = (window.outer_position()?, window.outer_size()?);
    let ring = match window.label().starts_with("prompter-") {
        true => 0.,
        false => MARGIN * window.scale_factor()?,
    };
    let (left, top) = (f64::from(at.x), f64::from(at.y));
    let glass = [
        left + ring,
        top + ring,
        left + f64::from(size.width) - ring,
        top + f64::from(size.height) - ring,
    ];
    Ok((glass, ring))
}

/// Brings the tools of a project's take back on a screen: one that held them may be gone, and the take waits for its
/// stop button.
#[cfg(all(not(test), debug_assertions, feature = "studio"))]
fn reach_tools(app: &AppHandle) -> tauri::Result<()> {
    let works: Vec<Sides> = app.available_monitors()?.iter().map(work_of).collect();
    for window in tools(app) {
        let (glass, ring) = glass_of(&window)?;
        if let Some((x, y)) = brought_back(glass, &works) {
            window.set_position(PhysicalPosition::new(x - ring, y - ring))?;
        }
    }
    Ok(())
}

/// A control bar (`RecordBar.tsx`, `ScrollBar.tsx`: `route`, its glass `bar` in logical pixels) under the area,
/// above it when the screen ends first, inside its bottom when neither fits. It never takes the keyboard from
/// the application under the area.
fn open_bar_under(
    app: &AppHandle,
    monitor: isize,
    rect: capture::Rect,
    route: &str,
    bar: (f64, f64),
) -> tauri::Result<()> {
    let (area, work, scale) = around(app, monitor, rect)?;
    let size = (bar.0 * scale, bar.1 * scale);
    let (gap, margin) = (RECORD_BAR_GAP * scale, MARGIN * scale);
    let project = (route == "recbar")
        .then(|| crate::record::state().project)
        .flatten();
    let (glass_x, glass_y) = match &project {
        Some(project) => {
            let place = settings::get(app).project_look.bar_place;
            project_bar_spot(area, work, size, gap, place, project.vertical())
        }
        None => bar_spot(area, work, size, gap),
    };
    let label = format!("{route}-{}", crate::history::now_id());
    let window = surface(app, &label, route)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .focused(false)
        .focusable(project.is_some())
        .build()?;
    #[cfg(all(not(test), debug_assertions, feature = "studio"))]
    if let Some(project) = project {
        // A window filmed alone never shows what lies over it.
        if !project.isolated && !kept_out(&window) {
            let _ = window.close();
            return Err(std::io::Error::other(crate::record::project::live::EXPOSED).into());
        }
        crate::record::project::live::watch_bar(&window);
    }
    through_margin(app, &window);
    // A logical size after the position: see `open_menu`.
    window.set_position(PhysicalPosition::new(glass_x - margin, glass_y - margin))?;
    window.set_size(LogicalSize::new(bar.0 + 2.0 * MARGIN, bar.1 + 2.0 * MARGIN))?;
    window.show()
}

/// Shoots the screen of every overlay at once and keeps the shots for the selection.
fn freeze(app: &AppHandle, method: capture::Method) {
    let screens: Vec<(String, isize)> = overlays(app)
        .filter_map(|window| Some((window.label().to_string(), monitor_of(&window).ok()?)))
        .collect();
    let monitors: Vec<isize> = match PICTURE.load(Ordering::SeqCst) {
        true => screens.iter().map(|(_, monitor)| *monitor).collect(),
        false => Vec::new(),
    };
    let shots = with_surfaces_shown(app, &monitors, || {
        let shooting: Vec<_> = screens
            .into_iter()
            .map(|(label, monitor)| {
                thread::spawn(move || {
                    (
                        label,
                        capture::shot(Target::Monitor(monitor, WHOLE), false, method),
                    )
                })
            })
            .collect();
        shooting
            .into_iter()
            .map(|shooting| shooting.join())
            .collect::<Vec<_>>()
    });
    let mut frozen = FROZEN.lock().unwrap();
    frozen.clear();
    for shot in shots {
        match shot {
            Ok((label, Ok((image, notice)))) => frozen.push((label, (Arc::new(image), notice))),
            Ok((label, Err(error))) => eprintln!("freeze {label}: {error}"),
            Err(_) => eprintln!("freeze: the shot panicked"),
        }
    }
}

/// The frozen shot of an overlay's screen, given away to the capture that ends the selection.
pub fn take_frozen(label: &str) -> Option<Shot> {
    let mut frozen = FROZEN.lock().unwrap();
    let index = frozen.iter().position(|(frozen, _)| frozen == label)?;
    Some(frozen.remove(index).1)
}

/// What an overlay shows behind the selection, for the loupe and the frozen screen: the frozen shot,
/// or a shot taken now. Width and height as little-endian `u32`, then the RGBA pixels.
pub fn overlay_shot(app: &AppHandle, window: &WebviewWindow) -> Result<Vec<u8>, String> {
    let stored = FROZEN
        .lock()
        .unwrap()
        .iter()
        .find(|(label, _)| label == window.label())
        .map(|(_, shot)| shot.0.clone());
    let image = match stored {
        Some(image) => image,
        // Shot as the capture of the selection will be, so the loupe shows what it will hold.
        None => {
            let monitor = monitor_of(window)?;
            let shown: &[isize] = if PICTURE.load(Ordering::SeqCst) {
                &[monitor]
            } else {
                &[]
            };
            let method = settings::get(app).method;
            Arc::new(
                with_surfaces_shown(app, shown, || {
                    capture::shot(Target::Monitor(monitor, WHOLE), false, method)
                })?
                .0,
            )
        }
    };
    Ok(crate::style::raw(&image))
}

/// Asks every overlay page to empty itself; each one then hides its window (`hide_overlay`).
/// The desktop icons come back, unlike with `end_selection`, which a capture follows.
pub fn dismiss_overlays(app: &AppHandle) -> tauri::Result<()> {
    end_selection(app)?;
    modes::restore_icons();
    crate::editor::selection_over(app);
    Ok(())
}

fn leave_selection(app: &AppHandle) {
    SELECTING.store(false, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("preferences") {
        let _ = window.set_always_on_top(false);
    }
}

pub fn end_selection(app: &AppHandle) -> tauri::Result<()> {
    leave_selection(app);
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    crate::record::project::live::close_probe();
    FROZEN.lock().unwrap().clear();
    crate::thumbs::refresh(app);
    app.emit("overlay:reset", ())
}

/// The selection shortcuts: start a selection whose capture does `then`, or cancel the one in progress.
pub fn toggle_overlays(app: &AppHandle, start: Start, then: modes::Then) -> tauri::Result<()> {
    if crate::record::busy() || crate::scroll::busy() {
        return Ok(());
    }
    if SELECTING.load(Ordering::SeqCst) {
        dismiss_overlays(app)
    } else {
        show_overlays_on(app, start, None, None, then).map(drop)
    }
}

pub fn hide_overlay(window: &WebviewWindow) -> tauri::Result<()> {
    if SELECTING.load(Ordering::SeqCst) {
        return Ok(()); // a new selection started before the page finished resetting
    }
    window.hide()
}

/// Opens the preferences, or brings them forward, on `page` (a name of `PAGES` in `Preferences.tsx`) if given.
/// The window is destroyed when closed.
pub fn open_preferences_on(app: &AppHandle, page: Option<&str>) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("preferences") {
        window.set_always_on_top(selecting())?;
        if let Some(page) = page {
            window.emit("preferences:page", page)?;
        }
        return shown(&window);
    }
    let route = match page {
        Some(page) => format!("preferences&page={page}"),
        None => "preferences".into(),
    };
    let window = surface(app, "preferences", &route)
        .always_on_top(selecting())
        .inner_size(920.0 + 2.0 * MARGIN, 660.0 + 2.0 * MARGIN)
        .center()
        .visible(false)
        .build()?;
    through_margin(app, &window);
    window.show()?;
    shown(&window)?;
    // Closed while a shortcut field listened: the shortcuts it gave back come back.
    let app = app.clone();
    window.on_window_event(move |event| {
        // Off the main thread: `apply` waits on it while it holds its lock.
        if let tauri::WindowEvent::Destroyed = event {
            let app = app.clone();
            std::thread::spawn(move || crate::shortcuts::apply(&app));
        }
    });
    Ok(())
}

/// Opens the surface `label` centred, `width` by `height` logical pixels inside its margins, or brings it forward.
fn open_centered(app: &AppHandle, label: &str, width: f64, height: f64) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(label) {
        return window.set_focus();
    }
    let window = surface(app, label, label)
        .inner_size(width + 2.0 * MARGIN, height + 2.0 * MARGIN)
        .center()
        .build()?;
    through_margin(app, &window);
    Ok(())
}

/// Opens the first-launch steps, or brings them forward.
pub fn open_welcome(app: &AppHandle) -> tauri::Result<()> {
    open_centered(app, "welcome", 600.0, 460.0)
}

/// Opens the history band at the top of the screen under the pointer, or brings it forward. The rest of the
/// screen stays usable: it keeps its place until it is closed, so several captures can be restored.
/// A `keenshot://` link opens it without the keyboard (`shown`): keys typed for the application in use must
/// not reach the band, where `Delete` removes a copy for good.
pub fn open_history(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("history") {
        return shown(&window);
    }
    let monitor = pointer_monitor(app)?;
    let (scale, area) = (monitor.scale_factor(), monitor.work_area());
    let width = HISTORY
        .0
        .min(area.size.width as f64 / scale - 2.0 * HISTORY_TOP);
    let x =
        area.position.x as f64 + (area.size.width as f64 - (width + 2.0 * MARGIN) * scale) / 2.0;
    let y = area.position.y as f64 + (HISTORY_TOP - MARGIN) * scale;
    let builder = surface(app, "history", "history");
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    let builder = builder.drag_and_drop(false).disable_drag_drop_handler();
    let window = builder
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .build()?;
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    crate::editor::file_drop::install(&window).inspect_err(|_| {
        let _ = window.destroy();
    })?;
    through_margin(app, &window);
    // A logical size after the position: see `open_menu`.
    window.set_position(PhysicalPosition::new(x, y))?;
    window.set_size(LogicalSize::new(
        width + 2.0 * MARGIN,
        HISTORY.1 + 2.0 * MARGIN,
    ))?;
    window.show()?;
    shown(&window)
}

/// Opens the library window, or brings it forward. Destroyed when closed.
pub fn open_library(app: &AppHandle) -> tauri::Result<()> {
    open_centered(app, "library", 1040.0, 640.0)
}

/// Opens a menu above `anchor` (physical pixels), kept inside the work area of its screen. `route` names
/// the menu for `Menu.tsx` and `height` is that of its rows, in logical pixels.
/// It closes itself as soon as it loses the focus: a pick, a click elsewhere, another surface.
pub fn open_menu(
    app: &AppHandle,
    anchor: PhysicalPosition<f64>,
    route: &str,
    height: f64,
) -> tauri::Result<()> {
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
    let x = (anchor.x - width / 2.0).clamp(
        left + gap,
        (left + area.size.width as f64 - width - gap).max(left + gap),
    );
    let y = (anchor.y - height).clamp(
        top + gap,
        (top + area.size.height as f64 - height - gap).max(top + gap),
    );

    let window = surface(app, "menu", route)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .build()?;
    through_margin(app, &window);
    // A logical size: when the window lands on a screen of another scale, Windows rescales it
    // after these calls return, and a size given in physical pixels would come out wrong.
    window.set_position(PhysicalPosition::new(x - margin, y - margin))?;
    window.set_size(LogicalSize::new(
        (width + 2.0 * margin) / scale,
        (height + 2.0 * margin) / scale,
    ))?;
    let app = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            crate::thumbs::menu_closed(&app);
        }
    });
    close_on_blur(&window);
    window.show()?;
    // Showing is not enough after a click on the taskbar, which keeps the focus: take it, or the menu never closes.
    window.set_focus()
}

/// Closes `window` as soon as it loses the focus: a pick, a click elsewhere, another surface.
fn close_on_blur(window: &WebviewWindow) {
    let blurred = window.clone();
    // A window a link opened shows without the keyboard (`shown`), yet its web view still reports a focus that
    // comes and goes: it closes only once it has really been the active window.
    let had = Arc::new(AtomicBool::new(false));
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(_) = event {
            // The focus bounces while the web view takes it at opening: judge it once it settles.
            let window = blurred.clone();
            let had = had.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(100));
                if window.is_focused().unwrap_or(false) {
                    had.store(true, Ordering::Relaxed);
                } else if had.load(Ordering::Relaxed) {
                    let _ = window.close();
                }
            });
        }
    });
}

/// Closes the floating surfaces of a kind (`floating`).
pub fn close(app: &AppHandle, kind: &str) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(&format!("{kind}-")) {
            let _ = window.close();
        }
    }
}

/// Where a floating surface opens: in the middle of the screen under the pointer, at the bottom of it, or in the
/// bottom right corner of the main screen, by the clock, where Windows shows its notifications.
#[derive(Clone, Copy)]
enum At {
    Center,
    Bottom,
    Corner,
}

/// Opens a glass surface of a `kind` (one at a time) of `size` logical pixels, its margin added, where `at` says.
/// Only a `focus` surface takes the keyboard. Each one gets a label of its own: the one it replaces may still be
/// closing.
fn floating(
    app: &AppHandle,
    kind: &str,
    route: &str,
    size: (f64, f64),
    at: At,
    focus: bool,
) -> tauri::Result<()> {
    static OPENED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    close(app, kind);
    let label = format!("{kind}-{}", OPENED.fetch_add(1, Ordering::SeqCst));
    let monitor = match (at, app.primary_monitor()?) {
        (At::Corner, Some(primary)) => primary,
        _ => pointer_monitor(app)?,
    };
    let (scale, area) = (monitor.scale_factor(), monitor.work_area());
    let (width, height) = (size.0 + 2.0 * MARGIN, size.1 + 2.0 * MARGIN);
    let (left, top) = (area.position.x as f64, area.position.y as f64);
    let x = match at {
        // The glass, not the window, sits 12 px from the right edge of the work area.
        At::Corner => left + area.size.width as f64 - (width - MARGIN + 12.0) * scale,
        _ => left + (area.size.width as f64 - width * scale) / 2.0,
    };
    let y = match at {
        // The glass sits 24 px above the bottom of the work area, 12 in the corner.
        At::Bottom => top + area.size.height as f64 - (height - MARGIN + 24.0) * scale,
        At::Corner => top + area.size.height as f64 - (height - MARGIN + 12.0) * scale,
        At::Center => top + (area.size.height as f64 - height * scale) / 2.0,
    };
    let window = surface(app, &label, route)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .focusable(focus && !crate::links::running())
        .build()?;
    through_margin(app, &window);
    // A logical size after the position: see `open_menu`.
    window.set_position(PhysicalPosition::new(x, y))?;
    window.set_size(LogicalSize::new(width, height))?;
    if focus {
        close_on_blur(&window);
    }
    window.show()?;
    match focus {
        true => shown(&window),
        false => Ok(()),
    }
}

/// The window picker (`Windows.tsx`), whose capture does `then`: it takes the keyboard for Escape (unless a link
/// opened it, `shown`) and closes when it loses it. Asked again while it is open, it only comes forward and keeps
/// its action. Never over an open selection, whose pending action it would replace.
pub fn open_windows(app: &AppHandle, then: modes::Then) -> tauri::Result<()> {
    if selecting() {
        crate::commands::trace(format_args!("window picker refused: a selection is open"));
        return Ok(());
    }
    if let Some((_, open)) = app
        .webview_windows()
        .into_iter()
        .find(|(label, _)| label.starts_with("windows-"))
    {
        return shown(&open);
    }
    // Only the bar of an agent's capture opens a grid for it: any other ends its wait.
    if then != modes::Then::Agent {
        crate::agent::abandoned(bridge::Code::Cancelled, "another selection started");
    }
    modes::expect(then);
    floating(app, "windows", "windows", (560.0, 452.0), At::Center, true)
}

/// The countdown of the timer (`Countdown.tsx`), starting at `seconds`. It never takes the keyboard,
/// so a menu opened during the countdown stays open for the capture.
pub fn open_countdown(app: &AppHandle, seconds: u8) -> tauri::Result<()> {
    floating(
        app,
        "countdown",
        &format!("countdown&n={seconds}"),
        (112.0, 112.0),
        At::Center,
        false,
    )
}

/// The file the last "saved" message shows in File Explorer.
static SAVED: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The web address the last "link found" message opens.
static LINK: Mutex<Option<String>> = Mutex::new(None);

/// A short message at the bottom of the screen (`Toast.tsx`), named by its key in the UI's languages.
/// A confirmation closes itself; an error stays until it is closed. Never takes the keyboard.
// ponytail: one message at a time, the next replaces it; a queue if two at once ever hide one another.
pub fn toast(app: &AppHandle, key: &str) {
    toast_route(app, key, "");
}

/// Says that the text of a capture was copied, and how many lines.
pub fn toast_lines(app: &AppHandle, lines: usize) {
    toast_route(app, "textCopied", &format!("&n={lines}"));
}

/// How long a message of a video project waits to be read, once another covered it.
#[derive(PartialEq)]
enum Wait {
    /// While its take goes on.
    Take,
    /// While the desktop icons are not seen back.
    Icons,
    Read,
}

/// The messages that wait for the user, each by its name: the others follow one another.
fn wait_of(key: &str) -> Option<Wait> {
    Some(match key {
        "projectDrawExposed"
        | "projectDrawFailed"
        | "projectDrawFull"
        | "projectDrawLost"
        | "projectIconsKept"
        | "projectKeysTaken"
        | "projectMarkTaken"
        | "projectMarkUsed"
        | "projectPrompterEmpty"
        | "projectPrompterExposed"
        | "projectPrompterFailed" => Wait::Take,
        "projectIconsLeft" => Wait::Icons,
        "projectExposed" | "projectFailed" | "projectNoWindow" | "projectOpenFailed"
        | "projectUndeleted" | "projectUnfinished" => Wait::Read,
        _ => return None,
    })
}

/// Whether what a message says is still true.
fn holds(key: &str) -> bool {
    match wait_of(key) {
        Some(Wait::Take) => crate::record::state().project.is_some(),
        Some(Wait::Icons) => modes::icons_left(),
        _ => true,
    }
}

/// The message on screen, by the number of its opening, and those it covered that are still to be read.
#[derive(Default)]
struct Messages {
    opened: u64,
    shown: Option<String>,
    covered: Vec<String>,
}
static MESSAGES: Mutex<Messages> = Mutex::new(Messages {
    opened: 0,
    shown: None,
    covered: Vec::new(),
});

impl Messages {
    fn show(&mut self, key: &str) -> u64 {
        let old = self.shown.replace(key.into());
        self.covered.retain(|covered| covered != key);
        self.covered.extend(old.filter(|old| {
            // The offer to recover a recording also waits under a project's message.
            old != key && (wait_of(old).is_some() || old == "recovery" && wait_of(key).is_some())
        }));
        self.opened += 1;
        self.opened
    }

    /// Whether the message closed is the last one shown: one it covered can come back (`next`).
    fn closed(&mut self, opening: u64) -> bool {
        opening == self.opened && self.shown.take().is_some()
    }

    /// The message to show again, unless another took the place meanwhile.
    fn next(&mut self, opening: u64) -> Option<String> {
        (opening == self.opened)
            .then(|| self.covered.pop())
            .flatten()
    }

    /// Forgets the covered messages that are no longer true, and says whether the one on screen is among them.
    fn outdated(&mut self, stale: &[String]) -> bool {
        self.covered.retain(|covered| !stale.contains(covered));
        self.shown
            .as_ref()
            .is_some_and(|shown| stale.contains(shown))
    }
}

fn messages() -> std::sync::MutexGuard<'static, Messages> {
    MESSAGES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Drops the messages no longer true, and says whether the one on screen is among them. Asked without the lock of the
/// messages, and never on the thread of the windows: the answer can wait for File Explorer.
fn outdated() -> bool {
    let kept: Vec<String> = {
        let messages = messages();
        messages
            .covered
            .iter()
            .chain(&messages.shown)
            .cloned()
            .collect()
    };
    let stale: Vec<String> = kept.into_iter().filter(|key| !holds(key)).collect();
    messages().outdated(&stale)
}

/// Closes the message on screen if what it says is no longer true, and forgets those it covers likewise.
#[cfg(all(not(test), debug_assertions, feature = "studio"))]
pub fn check_toast(app: &AppHandle) {
    if outdated() {
        close(app, "toast");
    }
}

/// A message, `query` adding to its route what it shows.
fn toast_route(app: &AppHandle, key: &str, query: &str) {
    // A confirmation never hides an error just shown (a black shot, then "copied"): the error must be read.
    static ERROR_AT: Mutex<Option<Instant>> = Mutex::new(None);
    let mut error_at = ERROR_AT.lock().unwrap();
    if matches!(
        key,
        "copied" | "saved" | "retried" | "textCopied" | "linkFound" | "pathCopied"
    ) {
        if error_at.is_some_and(|at| at.elapsed() < Duration::from_secs(3)) {
            return;
        }
    } else if !matches!(
        key,
        "linksOff" | "linkUnknown" | "linkInvalid" | "agentCapture" | "agentReplied"
    ) {
        // A link's refusal never holds back a confirmation: any page can open a link. Neither does an agent's
        // capture or reply.
        *error_at = Some(Instant::now());
    }
    drop(error_at);
    let width = match key {
        "recovery" | "networkFile" | "channelFailed" => 460.0,
        _ if wait_of(key).is_some() => 460.0,
        "saved"
        | "noOcrLanguage"
        | "linkFound"
        | "agentReplied"
        | "historyDeleteFailed"
        | "settingsFailed" => 400.0,
        _ => 360.0,
    };
    let opening = messages().show(key);
    if let Err(error) = floating(
        app,
        "toast",
        &format!("toast&key={key}{query}"),
        (width, 56.0),
        At::Bottom,
        false,
    ) {
        eprintln!("toast {key}: {error}");
        return;
    }
    let last = app
        .webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with("toast-"))
        .max_by_key(|(label, _)| label[6..].parse::<u64>().ok());
    if let Some((_, window)) = last {
        let app = app.clone();
        window.on_window_event(move |event| {
            if !matches!(event, WindowEvent::Destroyed) {
                return;
            }
            if messages().closed(opening) {
                let app = app.clone();
                // Not on the thread of the events, which must neither create a window nor wait.
                thread::spawn(move || {
                    outdated();
                    let next = messages().next(opening);
                    if let Some(key) = next {
                        toast(&app, &key);
                    }
                });
            }
        });
    }
}

/// Says that the text copied holds one web address, with a button that opens it in the browser.
pub fn toast_link(app: &AppHandle, link: String) {
    // The message names the host the button opens, so that the reader judges it first.
    let host = tauri::Url::parse(&link)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default();
    *LINK.lock().unwrap() = Some(link);
    toast_route(app, "linkFound", &format!("&host={}", query_value(&host)));
}

/// `value` for a query string: letters, digits, `.` and `-` as they are, every other byte as `%XX`.
fn query_value(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The card that says a new version is out (`Update.tsx`), in the corner by the clock, without the keyboard.
/// Its height follows its `notes`, each on one line or two.
pub fn open_update(app: &AppHandle, notes: &[String]) -> tauri::Result<()> {
    // ponytail: two lines past 46 characters, a guess for 13 px text 298 px wide; measure in the page if one clips.
    let lines: usize = notes
        .iter()
        .map(|note| if note.chars().count() > 46 { 2 } else { 1 })
        .sum();
    let height = 115.0
        + if notes.is_empty() {
            0.0
        } else {
            10.0 + 19.0 * lines as f64
        };
    floating(app, "update", "update", (380.0, height), At::Corner, false)
}

/// The height of the tray menu: `TRAY_MENU`, and the download of a new version on top when one is out.
pub fn tray_menu_height() -> f64 {
    TRAY_MENU
        + if crate::updates::available().is_some() {
            39.0
        } else {
            0.0
        }
}

/// Says that a capture was saved to `path`, with a button that shows the file.
pub fn toast_saved(app: &AppHandle, path: PathBuf) {
    *SAVED.lock().unwrap() = Some(path);
    toast(app, "saved");
}

/// The button of a message: shows the saved file, opens the link found in a text capture, the language settings
/// of Windows, or the feedback an agent answered.
pub fn toast_act(app: &AppHandle, key: &str) -> Result<(), String> {
    match key {
        "agentReplied" => crate::feedback::reopen(app),
        "saved" => crate::shell::reveal(SAVED.lock().unwrap().as_deref().ok_or("nothing saved")?),
        "linkFound" => crate::shell::open(std::path::Path::new(
            LINK.lock().unwrap().as_deref().ok_or("no link")?,
        )),
        "noOcrLanguage" => crate::shell::open(std::path::Path::new("ms-settings:regionlanguage")),
        _ => Err(format!("no action for {key}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_s_host_goes_into_the_toast_route_encoded() {
        assert_eq!(query_value("www.example-site.com"), "www.example-site.com");
        assert_eq!(query_value("a&key=x#y"), "a%26key%3Dx%23y");
        assert_eq!(query_value("[::1]"), "%5B%3A%3A1%5D");
    }

    #[test]
    fn a_message_of_a_project_comes_back_after_the_one_that_covered_it() {
        let mut messages = Messages::default();
        let close = |messages: &mut Messages, opening, stale: &[&str]| {
            let stale: Vec<String> = stale.iter().map(|key| key.to_string()).collect();
            messages.closed(opening).then(|| {
                messages.outdated(&stale);
                messages.next(opening)
            })?
        };
        let first = messages.show("projectIconsLeft");
        let second = messages.show("black");
        assert_eq!(
            close(&mut messages, first, &[]),
            None,
            "covered, not closed"
        );
        let next = close(&mut messages, second, &[]);
        assert_eq!(next.as_deref(), Some("projectIconsLeft"));
        let again = messages.show("projectIconsLeft");
        assert_eq!(close(&mut messages, again, &[]), None, "read and closed");
        // No longer true, it never comes back.
        messages.show("projectUndeleted");
        messages.show("projectMarkUsed");
        let over = messages.show("projectFailed");
        let next = close(&mut messages, over, &["projectMarkUsed"]);
        assert_eq!(next.as_deref(), Some("projectUndeleted"));
        for of_a_take in ["projectMarkUsed", "projectDrawFull", "projectDrawLost"] {
            assert!(!holds(of_a_take), "no take goes on");
        }
        // The end of a take forgets what it covered, before the next one makes it true again.
        messages.show("projectMarkUsed");
        let over = messages.show("projectFailed");
        assert!(!messages.outdated(&["projectMarkUsed".into()]));
        assert_eq!(close(&mut messages, over, &[]), None);
        let used = messages.show("projectMarkUsed");
        assert!(messages.outdated(&["projectMarkUsed".into()]));
        assert_eq!(close(&mut messages, used, &[]), None);
        // Another message shown before the covered one comes back keeps its place.
        messages.show("projectUndeleted");
        let over = messages.show("copied");
        assert!(messages.closed(over));
        let newer = messages.show("saved");
        assert_eq!(messages.next(over), None);
        let next = close(&mut messages, newer, &[]);
        assert_eq!(next.as_deref(), Some("projectUndeleted"));
        // A message a project covers comes back too; those of the photos follow one another as before.
        messages.show("recovery");
        let over = messages.show("projectNoWindow");
        assert_eq!(close(&mut messages, over, &[]).as_deref(), Some("recovery"));
        for photo in ["recovery", "historyDeleteFailed", "recordFailed"] {
            messages.show(photo);
            let over = messages.show("copied");
            assert_eq!(close(&mut messages, over, &[]), None);
        }
    }

    #[test]
    fn a_surface_stays_on_the_app_s_own_pages() {
        let own = |url: &str| own_page(&url.parse().unwrap());
        assert!(own("http://tauri.localhost/index.html?surface=editor"));
        assert!(own("tauri://localhost/index.html"));
        assert_eq!(
            own("http://localhost:1420/index.html"),
            cfg!(debug_assertions)
        );
        for url in [
            "https://example.com/",
            "http://tauri.localhost.example.com/",
            "http://tauri.localhost:8080/",
            "file:///C:/a.png",
            "http://asset.localhost/C%3A/a.png",
        ] {
            assert!(!own(url), "{url}");
        }
    }

    #[test]
    fn only_the_glass_of_a_window_takes_the_pointer() {
        // The preferences at 150 %: a window of 1560 × 1170 physical pixels at (1140, 459), a margin of 90.
        let frame = RECT {
            left: 1140,
            top: 459,
            right: 2700,
            bottom: 1629,
        };
        let at = |x, y| over_glass(POINT { x, y }, frame, 90);
        assert!(at(1840, 959), "the middle of the glass");
        assert!(at(1230, 549) && at(2609, 1538), "its first and last pixels");
        assert!(
            !at(1229, 959) && !at(2610, 959),
            "the margin left and right of it"
        );
        assert!(
            !at(1840, 548) && !at(1840, 1539),
            "the margin above and under it"
        );
        assert!(!at(1100, 959), "outside the window");
    }

    #[test]
    fn only_the_menu_and_the_application_windows_enter_captures() {
        for label in [
            "menu",
            "preferences",
            "library",
            "history",
            "welcome",
            "editor-0",
            "retouch-3",
        ] {
            assert!(shown_in_captures(label), "{label}");
        }
        for label in [
            "overlay-0",
            "toast-1",
            "countdown-0",
            "recbar-1",
            "scrollbar-1",
            "windows-0",
            "thumbs",
            "pin-2",
            "prompter-1",
        ] {
            assert!(!shown_in_captures(label), "{label}");
        }
    }

    /// Two screens side by side, each with its taskbar at the bottom.
    #[test]
    fn the_tools_of_a_take_stay_whole_and_within_reach() {
        use settings::BarPlace::{self, *};
        let works = [[0., 0., 1920., 1040.], [1920., 0., 3840., 1040.]];
        let (wide, tall) = ((360., 92.), (208., 216.));
        let whole = [1920., 0., 3840., 1080.];
        let small = [2300., 300., 2900., 700.];
        let spot = |area, size, place: BarPlace, vertical| {
            project_bar_spot(area, works[1], size, 12., place, vertical)
        };
        assert_eq!(spot(small, wide, Area, false), (2420., 712.), "under it");
        assert_eq!(spot(small, tall, Area, true), (2912., 392.), "beside it");
        for place in [Area, Top, Bottom, Left, Right] {
            for (size, vertical) in [(wide, false), (tall, true)] {
                for area in [whole, small, [1920., 0., 1960., 40.]] {
                    let (x, y) = spot(area, size, place, vertical);
                    let glass = [x, y, x + size.0, y + size.1];
                    assert_eq!(
                        overlap(glass, works[1]),
                        size.0 * size.1,
                        "{place:?} {area:?}"
                    );
                    // The prompter never lies over the stop button.
                    let (px, py) = prompter_spot(area, works[1], (560., 260.), 12., Some(glass));
                    let prompter = [px, py, px + 560., py + 260.];
                    assert_eq!(overlap(prompter, works[1]), 560. * 260.);
                    assert_eq!(overlap(prompter, glass), 0., "{place:?} {area:?}");
                }
            }
        }
        // Its screen is unplugged, or shrinks under it: back in sight, else left where the user put it.
        let glass = [3400., 900., 3760., 992.];
        assert_eq!(brought_back(glass, &works), None);
        assert_eq!(brought_back(glass, &works[..1]), Some((1560., 900.)));
        let shrunk = [works[0], [1920., 0., 3200., 680.]];
        assert_eq!(brought_back(glass, &shrunk), Some((2840., 588.)));
        // Larger than the screen left, it shows its top left, where the stop button is.
        assert_eq!(brought_back(glass, &[[0., 0., 300., 80.]]), Some((0., 0.)));
        assert_eq!(brought_back(glass, &[]), None);
    }

    /// What Windows says of a window, not what was asked of it. The window is never shown.
    #[test]
    fn a_tool_counts_as_hidden_only_once_windows_says_so() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
            WDA_MONITOR, WDA_NONE, WS_POPUP,
        };
        // SAFETY: a hidden window owned and destroyed by this thread.
        let seen = unsafe {
            let name = windows::core::w!("STATIC");
            let window = CreateWindowExW(
                Default::default(),
                name,
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            // Black in the film is no exclusion.
            let seen = [WDA_NONE, WDA_MONITOR, WDA_EXCLUDEFROMCAPTURE].map(|affinity| {
                SetWindowDisplayAffinity(window, affinity).unwrap();
                excluded(window)
            });
            DestroyWindow(window).unwrap();
            assert!(!excluded(window));
            seen
        };
        assert_eq!(seen, [false, false, true]);
    }

    #[test]
    fn a_window_stays_let_in_until_the_last_shot_that_showed_it_ends() {
        let mut counted = Vec::new();
        assert!(count_shown(&mut counted, "menu", true));
        assert!(count_shown(&mut counted, "menu", true));
        assert!(count_shown(&mut counted, "editor-1", true));
        assert!(count_shown(&mut counted, "menu", false));
        assert!(!count_shown(&mut counted, "menu", false));
        assert!(!count_shown(&mut counted, "menu", false));
        assert!(!count_shown(&mut counted, "editor-1", false));
        assert!(counted.is_empty());
    }

    #[test]
    fn overlays_follow_the_screens() {
        let screen = |x, width, scale| Screen {
            position: PhysicalPosition::new(x, 0),
            size: PhysicalSize::new(width, 1080),
            scale,
        };
        let made = [screen(0, 1920, 1.0), screen(1920, 2880, 1.5)];
        assert!(changed(&made, &made).is_empty(), "nothing changed");
        assert_eq!(
            changed(&made, &[made[0], screen(1920, 2560, 1.5)]),
            [1],
            "another resolution"
        );
        assert_eq!(
            changed(&made, &[made[0], screen(1920, 2880, 1.25)]),
            [1],
            "another scale"
        );
        assert_eq!(
            changed(&made, &[made[0], made[1], screen(4800, 1920, 1.0)]),
            [2],
            "a screen plugged in"
        );
        assert!(
            changed(&made, &made[..1]).is_empty(),
            "a screen unplugged leaves the others in place"
        );
        assert_eq!(changed(&made, &[made[1]]), [0], "the main screen unplugged");
        assert_eq!(changed(&[], &made), [0, 1], "at launch");
    }
}
