//! Commands the UI may call. Keep in sync with `src/commands.ts`, the typed side of this contract.

use std::path::PathBuf;
use std::sync::PoisonError;

use serde::Serialize;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::modes::{self, Mode};
use crate::record::studio;
use crate::settings::{self, Settings};
use crate::thumbs::{self, Action, View};
use crate::{
    audio, editor, glass, history, library, output, pick, pins, record, retouch, shortcuts,
    surfaces,
};

/// A header of a raw request, empty when it is missing.
fn header<'a>(request: &'a Request, name: &str) -> &'a str {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
}

/// The image of a raw request: its RGBA pixels, as many across as the `width` header says.
fn pixels(request: &Request, rgba: &[u8]) -> Result<image::RgbaImage, String> {
    let width: u32 = header(request, "width")
        .parse()
        .map_err(|_| "the image has no width")?;
    let height = rgba.len() as u32 / 4 / width.max(1);
    image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or("the image does not match its size".into())
}

/// The capture the thumbnails' window is asked to dress: width and height as little-endian `u32`, then RGBA.
#[tauri::command(async)]
pub fn style_source(id: u64) -> Result<Response, String> {
    crate::style::source(id).map(Response::new)
}

/// The dressed capture, raw RGBA in the body, `width` pixels across, and its look in the `style` header;
/// an empty body when it could not be dressed. The `id` header names the capture.
#[tauri::command(async)]
pub fn style_result(request: Request) -> Result<(), String> {
    let id = header(&request, "id")
        .parse()
        .map_err(|_| "the capture has no id")?;
    let result = match request.body() {
        InvokeBody::Raw(rgba) if !rgba.is_empty() => Some((
            pixels(&request, rgba)?,
            header(&request, "style").to_string(),
        )),
        _ => None,
    };
    crate::style::answer(id, result);
    Ok(())
}

/// The desktop's wallpaper, for a background: width and height as little-endian `u32`, then RGBA.
#[tauri::command(async)]
pub fn wallpaper_image() -> Response {
    Response::new(crate::style::wallpaper())
}

/// Changes when the wallpaper does, so a background reads it again only then.
#[tauri::command(async)]
pub fn wallpaper_stamp() -> String {
    crate::shell::wallpaper_stamp()
}

/// Debug builds print each surface call, so a run can be checked from the terminal.
pub fn trace(message: std::fmt::Arguments) {
    if cfg!(debug_assertions) {
        eprintln!("{message}");
    }
}

#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

/// The button of a message (`Toast.tsx`).
#[tauri::command]
pub fn toast_act(app: AppHandle, key: String) -> Result<(), String> {
    surfaces::toast_act(&app, &key)
}

/// "Check now" in the preferences, which show the outcome.
#[tauri::command(async)]
pub fn updates_check(app: AppHandle) -> Result<crate::updates::State, String> {
    crate::updates::check(&app, true)
}

/// The version running and the newer one found, if any.
#[tauri::command]
pub fn updates_state(app: AppHandle) -> crate::updates::State {
    crate::updates::state(&app)
}

/// Downloads the installer of the newer version in the browser.
#[tauri::command]
pub fn updates_get() -> Result<(), String> {
    crate::updates::get()
}

#[tauri::command(async)]
pub fn preferences_open(app: AppHandle) -> tauri::Result<()> {
    #[cfg(test)]
    let result = app.emit_to("preferences", "preferences:page", "after");
    #[cfg(not(test))]
    let result = surfaces::open_preferences_on(&app, None);
    result
}

/// Starts an area selection: dims every screen. For the bar, it shows on the pointer's screen. Its capture does `then`,
/// what the settings want without it.
#[tauri::command]
pub fn selection_start(
    app: AppHandle,
    start: surfaces::Start,
    then: Option<modes::Then>,
) -> tauri::Result<()> {
    surfaces::hide_menu(&app);
    surfaces::show_overlays_on(
        &app,
        start,
        None,
        None,
        then.unwrap_or(modes::Then::Settings),
    )
    .map(drop)
}

/// The bar's Text switch: the capture of the selection copies its text, or does what the settings want.
#[tauri::command]
pub fn overlay_text(on: bool) {
    modes::expect(if on {
        modes::Then::Text
    } else {
        modes::Then::Settings
    });
}

/// The annotations an editor copied last (their JSON) and the clipboard's number then: in memory only, for Ctrl+V in
/// any editor, until something else is copied or KeenShot quits.
static COPIED: std::sync::Mutex<Option<(u32, String)>> = std::sync::Mutex::new(None);

/// Keeps the annotations an editor copies, `items` as JSON, for Ctrl+V in any editor.
#[tauri::command(async)]
pub fn annotations_copy(items: String) {
    let sequence = crate::shell::clipboard_sequence();
    *COPIED.lock().unwrap_or_else(PoisonError::into_inner) = Some((sequence, items));
}

/// The annotations copied last, unless something was copied since, in KeenShot or elsewhere: then they are forgotten.
#[tauri::command(async)]
pub fn annotations_paste() -> Option<String> {
    let mut copied = COPIED.lock().unwrap_or_else(PoisonError::into_inner);
    match copied.take() {
        Some((sequence, items)) if sequence == crate::shell::clipboard_sequence() => {
            *copied = Some((sequence, items.clone()));
            Some(items)
        }
        _ => None,
    }
}

/// The OCR languages installed in Windows, as tags (`fr-FR`).
#[tauri::command(async)]
pub fn ocr_languages() -> Result<Vec<String>, String> {
    crate::ocr::languages()
}

#[tauri::command(async)]
pub fn project_probe(
    window: WebviewWindow,
    probe: studio::Probe,
) -> Result<studio::Levels, String> {
    studio::probe(window, probe)
}

#[tauri::command(async)]
pub fn project_start(window: WebviewWindow, plan: studio::Plan) -> Result<(), String> {
    studio::start(window, plan)
}

#[tauri::command(async)]
pub fn project_control(window: WebviewWindow, action: studio::Control) -> Result<(), String> {
    studio::control(window, action)
}

/// What the page over the film of a take shows now, or the keyboard it needs for a text.
#[tauri::command(async)]
pub fn project_draw(window: WebviewWindow, change: studio::Drawn) -> Result<(), String> {
    studio::draw(window, change)
}

/// Keeps a drawing (`FORMAT.md`), raw in the body, in the take or in the project of the calling window. Returns its
/// name.
#[tauri::command(async)]
pub fn project_drawing(window: WebviewWindow, request: Request) -> Result<String, String> {
    let InvokeBody::Raw(record) = request.body() else {
        return Err("the drawing is missing".into());
    };
    studio::keep(&window, record)
}

/// The picture on the clipboard, for a drawing: its name in the project, then its PNG.
#[tauri::command(async)]
pub fn project_paste(window: WebviewWindow) -> Result<Response, String> {
    studio::paste(&window)
}

/// The text of the prompter, kept in memory alone. The capture bar also changes it; the prompter only reads it.
#[tauri::command(async)]
pub fn project_prompter(window: WebviewWindow, text: Option<String>) -> Result<String, String> {
    studio::prompter(window, text)
}

#[tauri::command(async)]
pub fn project_list(app: AppHandle) -> Result<Vec<retouch::studio::Entry>, String> {
    retouch::studio::list(&app)
}

#[tauri::command(async)]
pub fn project_open(window: WebviewWindow, request: retouch::studio::Open) -> Result<(), String> {
    retouch::studio::open(&window, request)
}

#[tauri::command(async)]
pub fn project_document(
    window: WebviewWindow,
    action: retouch::studio::Action,
) -> Result<Option<retouch::studio::View>, String> {
    retouch::studio::document(&window, action)
}

#[tauri::command]
pub fn project_player(
    window: WebviewWindow,
    preview: String,
    id: u64,
    order: retouch::studio::Order,
    events: Option<tauri::ipc::JavaScriptChannelId>,
) -> Result<(i64, i64), String> {
    retouch::studio::control(window, preview, id, order, events)
}

/// Starts recording the area chosen on the overlay `window`, in physical pixels of its screen, after `delay`
/// seconds if the bar asks for them.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn record_start(
    app: AppHandle,
    window: WebviewWindow,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    gif: bool,
    mic: bool,
    system: bool,
    delay: Option<u8>,
) -> Result<(), String> {
    let monitor = surfaces::monitor_of(&window)?;
    let scale = window.scale_factor().map_err(crate::text)?;
    let request = record::Request {
        monitor,
        rect: (x, y, x + width, y + height),
        scale,
        gif,
        mic,
        system,
        delay: delay.unwrap_or(0),
        agent: None,
    };
    record::start(&app, request, Some(window.label().to_string()))
}

/// Starts a scrolling capture of the area chosen on the overlay `window`, in physical pixels of its screen.
/// Its image does what the selection was opened for (a link's action), or what the settings want.
#[tauri::command(async)]
pub fn scroll_start(
    app: AppHandle,
    window: WebviewWindow,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> Result<(), String> {
    if width < 2 || height < 2 {
        return Err("the area is empty".into());
    }
    let monitor = surfaces::monitor_of(&window)?;
    let scale = window.scale_factor().map_err(crate::text)?;
    let rect = (x, y, x + width, y + height);
    // A scrolling capture is the user's own: an agent waiting for this selection is told it was cancelled.
    let then = match modes::then(false) {
        modes::Then::Agent => {
            crate::agent::abandoned(
                bridge::Code::Cancelled,
                "the selection became a scrolling capture",
            );
            modes::Then::Settings
        }
        then => then,
    };
    let request = crate::scroll::Request {
        monitor,
        rect,
        scale,
        then,
        auto: false,
    };
    crate::scroll::start(&app, request, Some(window.label().to_string()))
}

/// Ends, cancels, or starts and stops the automatic scroll of the scrolling capture in progress.
#[tauri::command]
pub fn scroll_do(order: crate::scroll::Order) {
    crate::scroll::act(order);
}

#[tauri::command]
pub fn scroll_state() -> crate::scroll::State {
    crate::scroll::state()
}

/// The scrolling capture's image so far, fit to its preview: width and height as little-endian `u32`, then RGBA.
#[tauri::command(async)]
pub fn scroll_preview() -> Response {
    Response::new(crate::scroll::preview())
}

/// Records the whole screen under the pointer, from the tray menu, hidden first so the video never shows it.
#[tauri::command(async)]
pub fn record_screen(app: AppHandle) {
    surfaces::hide_menu(&app);
    record::toggle_screen(&app);
}

/// Stops, pauses or resumes, restarts or abandons the recording in progress.
#[tauri::command]
pub fn record_do(app: AppHandle, action: record::Action) {
    record::act(&app, action);
}

#[tauri::command]
pub fn record_state() -> record::State {
    record::state()
}

/// The microphones plugged in, and the id of the one Windows uses by default.
#[tauri::command(async)]
pub fn record_microphones() -> Result<audio::Microphones, String> {
    audio::microphones()
}

/// Listens to a microphone for the level the capture bar shows in Video mode, or stops.
#[tauri::command(async)]
pub fn record_meter(on: bool, device: Option<String>) -> Result<(), String> {
    record::meter(on, device)
}

#[tauri::command]
pub fn record_level() -> f32 {
    record::level()
}

/// Recovers the recordings a crash interrupted, or puts them in the recycle bin.
#[tauri::command(async)]
pub fn record_recover(app: AppHandle, keep: bool) -> Result<(), String> {
    record::recover(&app, keep)
}

/// The windows of the overlay's screen, front to back, for a click that captures or records one.
#[tauri::command(async)]
pub fn overlay_windows(window: WebviewWindow) -> Result<Vec<pick::Aim>, String> {
    let screen = crate::capture::monitor_rect(surfaces::monitor_of(&window)?)?;
    Ok(pick::rects(screen))
}

/// Opens the editor on an image file the user picks, on the clipboard's image, or empty, to drop a file on.
#[tauri::command(async)]
pub fn editor_open(app: AppHandle, from: String) -> Result<(), String> {
    match from.as_str() {
        "file" => editor::open_file_dialog(&app),
        "clipboard" => editor::open_clipboard(&app),
        "empty" => editor::open_empty(&app),
        _ => Err(format!("cannot open the editor from {from}")),
    }
}

/// The empty editor opens an image file the user picks, or the clipboard's image, in its place.
#[tauri::command(async)]
pub fn editor_fill(app: AppHandle, window: WebviewWindow, from: String) -> Result<(), String> {
    editor::fill(&app, &window, &from)
}

#[tauri::command]
pub fn editor_info(window: WebviewWindow) -> Result<editor::Info, String> {
    editor::info(window.label())
}

/// The calling editor's image: width and height as little-endian `u32` then RGBA, or the bytes of its file.
#[tauri::command(async)]
pub fn editor_image(window: WebviewWindow) -> Result<Response, String> {
    editor::image(window.label()).map(Response::new)
}

/// The calling editor's flat image, as raw RGBA in the body, goes where the `action` header says;
/// the `width` header gives its width. The editor's project may follow the pixels, as many bytes as the `project`
/// header says, for the history. Returns the file written, if any.
#[tauri::command(async)]
pub fn editor_output(
    app: AppHandle,
    window: WebviewWindow,
    request: Request,
) -> Result<Option<PathBuf>, String> {
    let InvokeBody::Raw(body) = request.body() else {
        return Err("the image is missing".into());
    };
    let output = serde_json::from_value(header(&request, "action").into()).map_err(crate::text)?;
    let project = header(&request, "project").parse::<usize>().unwrap_or(0);
    let at = body
        .len()
        .checked_sub(project)
        .ok_or("the project is missing")?;
    let (rgba, project) = body.split_at(at);
    let project = (!project.is_empty()).then(|| project.to_vec());
    let close = header(&request, "close") == "true";
    let image = pixels(&request, rgba)?;
    editor::output(&app, &window, output, image, project, close)
}

/// The box and the text of each word of the editor's image, raw RGBA in the body with its `width` header, line by
/// line, in the OCR language of the settings: what the highlighter snaps to and the text selection copies.
#[tauri::command(async)]
pub fn editor_words(app: AppHandle, request: Request) -> Result<crate::ocr::Words, String> {
    let InvokeBody::Raw(rgba) = request.body() else {
        return Err("the image is missing".into());
    };
    crate::ocr::words(
        &pixels(&request, rgba)?,
        settings::get(&app).text_language.as_deref(),
    )
}

/// The box `[x, y, width, height]` to mask over each sensitive value of the editor's image, raw RGBA in the body with
/// its `width` header, of the kinds the settings check: what the editor's button masks. `no kinds` when none is.
#[tauri::command(async)]
pub fn editor_sensitive(app: AppHandle, request: Request) -> Result<Vec<[f32; 4]>, String> {
    let InvokeBody::Raw(rgba) = request.body() else {
        return Err("the image is missing".into());
    };
    let settings = settings::get(&app);
    // Rather than "nothing found", which the user would take for a clean image.
    if settings.redact_kinds.is_empty() {
        return Err("no kinds".into());
    }
    let lines = crate::ocr::read(&pixels(&request, rgba)?, settings.text_language.as_deref())?;
    Ok(crate::sensitive::find(&lines, &settings.redact_kinds)
        .into_iter()
        .map(crate::sensitive::padded)
        .collect())
}

/// Hides the calling editor and starts a selection whose capture comes back into it.
#[tauri::command(async)]
pub fn editor_capture(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    editor::capture_into(&app, &window)
}

/// The capture the calling editor asked for: width and height as little-endian `u32` then RGBA.
#[tauri::command(async)]
pub fn editor_added(window: WebviewWindow) -> Result<Response, String> {
    editor::added(window.label()).map(Response::new)
}

/// Saves the calling editor's project, the JSON of `FORMAT.md` in the body, where the user chooses.
/// Returns the file written, if any.
#[tauri::command(async)]
pub fn editor_project(
    app: AppHandle,
    window: WebviewWindow,
    request: Request,
) -> Result<Option<PathBuf>, String> {
    let InvokeBody::Raw(project) = request.body() else {
        return Err("the project is missing".into());
    };
    editor::save_project(&app, &window, project)
}

/// Sends the calling editor's notes to an agent (`feedback.rs`) and copies what to paste. The body holds, one after
/// the other: the annotated image and the original one, masked (raw RGBA, `width` by `height` each), the notes as
/// JSON (`notes` bytes), then the project. The `feedback` header names an earlier sending's folder, `0` for none;
/// `clicked` is when the user clicked Send to the agent, in ms since 1970, `0` when the button said Copy.
#[tauri::command(async)]
pub fn editor_feedback(
    app: AppHandle,
    window: WebviewWindow,
    request: Request,
) -> Result<crate::feedback::Sending, String> {
    let InvokeBody::Raw(body) = request.body() else {
        return Err("the feedback is missing".into());
    };
    let number = |name: &str| {
        header(&request, name)
            .parse::<u32>()
            .map_err(|_| format!("the feedback has no {name}"))
    };
    let (width, height, notes) = (number("width")?, number("height")?, number("notes")?);
    let size = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or("the image is too large")?;
    let (annotated, rest) = body.split_at_checked(size).ok_or("an image is missing")?;
    let (original, rest) = rest.split_at_checked(size).ok_or("an image is missing")?;
    let (notes, project) = rest
        .split_at_checked(notes as usize)
        .ok_or("the notes are missing")?;
    let image = |rgba: &[u8]| {
        image::RgbaImage::from_raw(width, height, rgba.to_vec())
            .ok_or("the image does not match its size")
    };
    crate::feedback::send(
        &app,
        window.label(),
        image(annotated)?,
        image(original)?,
        serde_json::from_slice(notes).map_err(crate::text)?,
        project,
        header(&request, "feedback").parse().unwrap_or(0),
        header(&request, "clicked")
            .parse()
            .ok()
            .filter(|&clicked| clicked > 0),
    )
}

/// What the agent and the user changed in the notes of feedback `feedback` since it was sent, for the calling editor,
/// which hears of the next replies; `null` once the feedback is no longer kept.
#[tauri::command(async)]
pub fn editor_feedback_state(
    app: AppHandle,
    window: WebviewWindow,
    feedback: u64,
) -> Result<Option<Vec<crate::feedback::Change>>, String> {
    crate::feedback::state(&app, window.label(), feedback)
}

/// The user marked note `note` (its id) of feedback `feedback` done or open again.
#[tauri::command(async)]
pub fn editor_feedback_mark(
    app: AppHandle,
    feedback: u64,
    note: u64,
    state: crate::feedback::State,
) -> Result<(), String> {
    crate::feedback::mark(&app, feedback, note, state)
}

/// PNG of capture `after`, which an agent joined to a note of feedback `feedback`: the note's "after".
#[tauri::command(async)]
pub fn editor_feedback_image(
    app: AppHandle,
    feedback: u64,
    after: u64,
) -> Result<Response, String> {
    crate::feedback::after_image(&app, feedback, after).map(Response::new)
}

/// How many agents wait for feedback: the editor's button sends to them instead of copying.
#[tauri::command]
pub fn agents_waiting() -> usize {
    crate::feedback::waiting()
}

/// The calling retouch's video: where it is, its size, length and sound.
#[tauri::command(async)]
pub fn retouch_info(window: WebviewWindow) -> Result<retouch::Info, String> {
    retouch::info(window.label())
}

/// The weight the calling retouch's result would have, in bytes.
#[tauri::command(async)]
pub fn retouch_estimate(
    app: AppHandle,
    window: WebviewWindow,
    request: retouch::Request,
) -> Result<u64, String> {
    retouch::estimate(&app, window.label(), request)
}

/// Makes the calling retouch's result, puts it in place of its video or next to it, and closes the window.
#[tauri::command(async)]
pub fn retouch_output(
    app: AppHandle,
    window: WebviewWindow,
    request: retouch::Request,
    place: retouch::Place,
) -> Result<PathBuf, String> {
    retouch::output(&app, &window, request, place)
}

/// Ends the selection and captures the rectangle traced on the calling overlay, given in physical
/// pixels from the top left corner of its screen. `copy`: Ctrl was held at the release; `plain`: Shift was,
/// and the preset of every capture is left out. `delay`: seconds counted down first, from the bar.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn selection_capture(
    app: AppHandle,
    window: WebviewWindow,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    copy: bool,
    plain: bool,
    delay: Option<u8>,
) -> Result<(), String> {
    modes::area(
        &app,
        &window,
        (x, y, x + width, y + height),
        copy,
        plain,
        delay.unwrap_or(0),
    )
    .inspect_err(|error| crate::agent::abandoned(bridge::Code::Failed, error))
}

/// Ends the selection and captures the whole screen of the calling overlay. `copy`: Ctrl was held at the click;
/// `plain`: Shift was, and the preset of every capture is left out. `delay`: seconds counted down first.
#[tauri::command(async)]
pub fn screen_capture(
    app: AppHandle,
    window: WebviewWindow,
    copy: bool,
    plain: bool,
    delay: Option<u8>,
) -> Result<(), String> {
    modes::screen(&app, &window, copy, plain, delay.unwrap_or(0))
        .inspect_err(|error| crate::agent::abandoned(bridge::Code::Failed, error))
}

/// What the calling overlay shows behind the selection: width and height as little-endian `u32`, then RGBA.
#[tauri::command(async)]
pub fn overlay_shot(app: AppHandle, window: WebviewWindow) -> Result<Response, String> {
    let start = std::time::Instant::now();
    let bytes = surfaces::overlay_shot(&app, &window)?;
    trace(format_args!(
        "overlay_shot {} {:.1} ms",
        window.label(),
        start.elapsed().as_secs_f64() * 1000.0
    ));
    Ok(Response::new(bytes))
}

/// Moves the pointer by one physical pixel or more, for aiming with the arrow keys.
#[tauri::command]
pub fn cursor_nudge(dx: i32, dy: i32) {
    crate::shell::nudge(dx, dy);
}

/// Starts a capture mode of the tray menu: full screen, previous area, window, timer, desktop icons.
/// Hides the menu first, so the shot never shows it, and returns at once, so it closes during the timer's countdown.
/// `plain`: Shift was held, the capture leaves without the preset of every capture.
/// `bar`: the selection bar switched to it; its window grid keeps an agent's pending capture, which any other ends.
#[tauri::command]
pub fn capture_mode(app: AppHandle, mode: Mode, plain: bool, bar: Option<bool>) {
    surfaces::hide_menu(&app);
    let then = match bar == Some(true) && matches!(mode, Mode::Window) && modes::for_agent() {
        true => modes::Then::Agent,
        false => modes::Then::Settings,
    };
    modes::spawn(&app, mode, plain, then);
}

/// Cancels the countdown of the timer.
#[tauri::command(async)]
pub fn timer_cancel(app: AppHandle) {
    modes::cancel_timer(&app);
}

#[tauri::command(async)]
pub fn windows_list() -> Vec<pick::Listed> {
    pick::list()
}

/// PNG of a window, for the picker's grid.
#[tauri::command(async)]
pub fn window_image(app: AppHandle, id: isize) -> Result<Response, String> {
    pick::thumbnail(&app, id).map(Response::new)
}

/// Captures the window picked in the grid or in the bar, with the modifier keys held at the click; from the
/// bar, after `delay` seconds if it asks for them.
#[tauri::command(async)]
pub fn window_capture(
    app: AppHandle,
    id: isize,
    held: pick::Held,
    delay: Option<u8>,
) -> Result<(), String> {
    let capture = pick::capture(id, held);
    if let Some(seconds @ 1..) = delay {
        modes::delayed(&app, seconds, capture);
        return Ok(());
    }
    let result = capture(&app);
    trace(format_args!("window_capture {id} {result:?}"));
    result.inspect_err(|error| crate::agent::abandoned(bridge::Code::Failed, error))
}

#[tauri::command]
pub fn settings_get(app: AppHandle) -> Settings {
    settings::get(&app)
}

// A later save must not re-enable history while disabling it still has copies to delete.
static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn save_and_prune<T>(save: impl FnOnce() -> T) -> T {
    let _guard = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
    save()
}

/// Replaces the settings the preferences change. The folder, the counter, the shortcuts and the editor's letters
/// stay as they are: only `folder_pick`, the captures, `shortcut_set` and `editor_key_set` change them. Every other page changes only the
/// fields it shows; whatever else it sends is ignored.
#[tauri::command(async)]
pub fn settings_set(
    app: AppHandle,
    window: WebviewWindow,
    settings: Settings,
) -> Result<Settings, String> {
    let saved = save_and_prune(|| {
        let before = settings::get(&app);
        let saved = settings::update(&app, |current| accept(window.label(), current, settings))
            .inspect_err(|_| not_saved(&app))?;
        if saved.hide_icons != before.hide_icons {
            modes::selection_icons(saved.hide_icons);
        }
        if saved.history_days != before.history_days {
            if let Err(error) = crate::history::retention_changed(&app, saved.history_days) {
                eprintln!("history retention: {error}");
                crate::surfaces::toast(&app, "historyDeleteFailed");
            }
            crate::feedback::prune(&app);
            crate::agent::prune(&app);
        }
        Ok::<_, String>(saved)
    })?;
    // Open thumbnails take the new corner and size at once.
    thumbs::refresh(&app);
    if let Some(tray) = app.tray_by_id(crate::TRAY) {
        tray.set_visible(saved.tray_icon).map_err(crate::text)?;
    }
    Ok(saved)
}

/// Says that a change of the user's could not be written: the switch they turned shows what is in force again, not
/// what they asked.
fn not_saved(app: &AppHandle) {
    #[cfg(test)]
    let _ = app.emit("fixture:settingsFailed", ());
    #[cfg(not(test))]
    {
        let app = app.clone();
        std::thread::spawn(move || crate::surfaces::toast(&app, "settingsFailed"));
    }
}

/// Takes from `sent` what page `label` may change: the preferences everything but the folder, the counter, the
/// shortcuts, the editor's letters and the start at sign-in; any other page only the fields it shows.
fn accept(label: &str, current: &mut Settings, sent: Settings) {
    #[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
    let sent = Settings {
        edit_project: current.edit_project,
        demo: current.demo.clone(),
        project_look: current.project_look.clone(),
        ..sent
    };
    match label {
        "preferences" => {
            *current = Settings {
                folder: current.folder.clone(),
                project_folder: current.project_folder.clone(),
                export_folder: current.export_folder.clone(),
                counter: current.counter,
                shortcuts: current.shortcuts.clone(),
                editor_keys: current.editor_keys.clone(),
                autostart: current.autostart,
                image_action: current.image_action,
                image_close: current.image_close,
                video_action: current.video_action,
                video_close: current.video_close,
                ..sent
            }
        }
        // The window grid's background and shadow.
        _ if label.starts_with("windows-") => {
            current.window_wallpaper = sent.window_wallpaper;
            current.window_shadow = sent.window_shadow;
        }
        // The style panel forgets a preset it deleted.
        _ if label.starts_with("editor-") => current.style_preset = sent.style_preset,
        // Only the capture bar's switches and quick settings.
        _ if label.starts_with("overlay-") => {
            current.rec_countdown = sent.rec_countdown;
            current.rec_countdown_seconds = sent.rec_countdown_seconds;
            current.hide_icons = sent.hide_icons;
            current.rec_cursor = sent.rec_cursor;
            current.cursor = sent.cursor;
            current.after = sent.after;
            current.after_recording = sent.after_recording;
            current.edit_project = sent.edit_project;
            current.demo = sent.demo;
            current.rec_mic = sent.rec_mic;
            current.rec_mic_device = sent.rec_mic_device;
            current.rec_system = sent.rec_system;
            current.rec_gif = sent.rec_gif;
            current.rec_clicks = sent.rec_clicks;
            current.rec_keys = sent.rec_keys;
        }
        // The prompter's own controls.
        _ if label.starts_with("prompter-") => {
            current.demo.prompter_size = sent.demo.prompter_size;
            current.demo.prompter_speed = sent.demo.prompter_speed;
        }
        _ => {}
    }
}

/// Each action's shortcut, and whether Windows keeps Print Screen for its own tool.
#[tauri::command(async)]
pub fn shortcuts_get(app: AppHandle) -> shortcuts::View {
    shortcuts::view(&app)
}

/// Sets the keys and switch of one shortcut; keys another action has come back as `conflict:<action>`.
#[tauri::command(async)]
pub fn shortcut_set(
    app: AppHandle,
    action: shortcuts::Action,
    keys: String,
    on: bool,
) -> Result<shortcuts::View, String> {
    shortcuts::set(&app, action, shortcuts::Binding { keys, on })?;
    Ok(shortcuts::view(&app))
}

/// Puts editor tool `tool` on letter `key`; a letter another tool has comes back as `conflict:<tool>`.
#[tauri::command(async)]
pub fn editor_key_set(app: AppHandle, tool: String, key: String) -> Result<Settings, String> {
    let mut outcome = Ok(());
    let saved = settings::update(&app, |settings| {
        outcome = settings.set_editor_key(&tool, &key)
    })?;
    outcome.map(|()| saved)
}

/// Gives every shortcut back while a field of the preferences listens for keys (`on`), then takes them again.
#[tauri::command(async)]
pub fn shortcuts_suspend(app: AppHandle, on: bool) {
    match on {
        true => shortcuts::suspend(&app),
        false => shortcuts::apply(&app),
    }
}

#[tauri::command(async)]
pub fn autostart_get() -> bool {
    crate::shell::autostart()
}

#[tauri::command(async)]
pub fn autostart_set(app: AppHandle, on: bool) -> Result<bool, String> {
    let before = crate::shell::autostart_listed();
    crate::shell::set_autostart(on)?;
    // Windows and the setting agree, or neither changes: a setting left on would write the value again at launch.
    if let Err(error) = settings::update(&app, |settings| settings.autostart = on) {
        let _ = crate::shell::set_autostart(before);
        return Err(error);
    }
    // Turned on here, it is on in Windows too, even where Task Manager had turned it off.
    crate::shell::approve_autostart();
    Ok(crate::shell::autostart())
}

/// Allows AI agents or not: the switch of the tray menu, which has no settings of its own to send whole.
/// Refused from any other page than the menu and the preferences.
#[tauri::command(async)]
pub fn agents_set(app: AppHandle, window: WebviewWindow, on: bool) -> Result<(), String> {
    if !matches!(window.label(), "menu" | "preferences") {
        return Err(format!("agents_set refused from {}", window.label()));
    }
    settings::update(&app, |settings| settings.agents = on).inspect_err(|_| not_saved(&app))?;
    crate::pipe::tell(&app);
    Ok(())
}

/// Whether `keenshot-cli` is in the user's `Path`.
#[tauri::command(async)]
pub fn path_get() -> Result<bool, String> {
    if bridge::packaged() {
        return Err(bridge::PATH_PACKAGED.into());
    }
    bridge::path_has(&bridge::install_folder().map_err(crate::text)?).map_err(crate::text)
}

/// Adds `keenshot-cli`'s folder to the user's `Path`, or takes it out; returns whether it is listed.
#[tauri::command(async)]
pub fn path_set(on: bool) -> Result<bool, String> {
    if bridge::packaged() {
        return Err(bridge::PATH_PACKAGED.into());
    }
    bridge::path_set(&bridge::install_folder().map_err(crate::text)?, on).map_err(crate::text)
}

/// Opens Windows' keyboard settings, where Print Screen is given back to other applications.
#[tauri::command(async)]
pub fn keyboard_settings_open() -> Result<(), String> {
    crate::shell::open(std::path::Path::new("ms-settings:easeofaccess-keyboard"))
}

/// The first-launch steps are over: they do not come back.
#[tauri::command(async)]
pub fn welcome_done(app: AppHandle) -> Result<(), String> {
    settings::update(&app, |settings| settings.onboarded = true).map(|_| ())
}

/// The file name `template` would give a capture taken now from the window in front.
#[tauri::command]
pub fn name_preview(app: AppHandle, template: String) -> String {
    let current = settings::get(&app);
    let (app_name, title) = crate::shell::foreground();
    output::name(
        &template,
        &crate::shell::moment(app_name, title),
        current.counter,
        current.format,
    )
}

#[derive(Serialize)]
pub struct Folder {
    path: PathBuf,
    usable: bool,
}

#[derive(serde::Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum Destination {
    Projects,
    Exports,
}

fn configured(
    window: &WebviewWindow,
    destination: Option<Destination>,
) -> Result<Option<(PathBuf, bool)>, String> {
    let app = window.app_handle();
    let Some(destination) = destination else {
        return settings::captures(app).map(Some);
    };
    if window.label() != "preferences"
        || !cfg!(any(test, all(debug_assertions, feature = "studio")))
    {
        return Err("unavailable".into());
    }
    let settings = settings::get(app);
    Ok(match destination {
        Destination::Projects => settings.project_folder,
        Destination::Exports => settings.export_folder,
    }
    .map(|path| (path, false)))
}

/// A configured destination and whether KeenShot can write to it.
#[tauri::command(async)]
pub fn folder_info(
    window: WebviewWindow,
    destination: Option<Destination>,
) -> Result<Option<Folder>, String> {
    let roots = settings::roots(window.app_handle())?;
    Ok(configured(&window, destination)?
        .map(|(path, default)| folder_status(path, &roots, default)))
}

fn folder_status(path: PathBuf, (data, temp): &(PathBuf, PathBuf), default: bool) -> Folder {
    let usable = settings::check_folder(&path, data, temp, default)
        .and_then(|_guard| settings::probe(&path))
        .inspect_err(|error| eprintln!("folder {path:?}: {error}"))
        .is_ok();
    Folder { path, usable }
}

/// Only a native choice can replace a destination. Cancellation and refusal keep the previous one.
#[tauri::command(async)]
pub fn folder_pick(
    app: AppHandle,
    window: WebviewWindow,
    destination: Option<Destination>,
) -> Result<Option<Folder>, String> {
    let roots = settings::roots(&app)?;
    let start = configured(&window, destination)?
        .filter(|(path, _)| settings::check_folder(path, &roots.0, &roots.1, false).is_ok())
        .map_or_else(
            || app.path().video_dir().map_err(crate::text),
            |(path, _)| Ok(path),
        )?;
    let Some(path) = crate::shell::pick_folder(&window, start)? else {
        return Ok(None);
    };
    let picked = folder_status(path, &roots, false);
    if picked.usable {
        settings::update(&app, |settings| {
            let slot = match destination {
                None => &mut settings.folder,
                Some(Destination::Projects) => &mut settings.project_folder,
                Some(Destination::Exports) => &mut settings.export_folder,
            };
            *slot = Some(picked.path.clone());
        })?;
    }
    Ok(Some(picked))
}

/// Pins an image file the user picks.
#[tauri::command(async)]
pub fn pin_open(app: AppHandle) -> Result<(), String> {
    pins::open_file_dialog(&app)
}

/// The pin a window shows, by its label `pin-<id>`.
fn pin_id(window: &WebviewWindow) -> Result<u64, String> {
    window
        .label()
        .strip_prefix("pin-")
        .and_then(|id| id.parse().ok())
        .ok_or("not a pin".into())
}

/// The calling pin's image: width and height as little-endian `u32` then RGBA, or the bytes of its file.
#[tauri::command(async)]
pub fn pin_image(window: WebviewWindow) -> Result<Response, String> {
    pins::image(pin_id(&window)?).map(Response::new)
}

/// The calling pin shows its image, `width` × `height` pixels (headers); the body holds the RGBA pixels it
/// decoded from a file, or nothing.
#[tauri::command(async)]
pub fn pin_ready(app: AppHandle, window: WebviewWindow, request: Request) -> Result<(), String> {
    let width: u32 = header(&request, "width")
        .parse()
        .map_err(|_| "the image has no width")?;
    let height: u32 = header(&request, "height")
        .parse()
        .map_err(|_| "the image has no height")?;
    let decoded = match request.body() {
        InvokeBody::Raw(rgba) if !rgba.is_empty() => Some(
            image::RgbaImage::from_raw(width, height, rgba.clone())
                .ok_or("the image does not match its size")?,
        ),
        _ => None,
    };
    pins::ready(&app, &window, pin_id(&window)?, (width, height), decoded)
}

/// Grows (positive) or shrinks the calling pin by tenths of its image's size.
#[tauri::command(async)]
pub fn pin_zoom(window: WebviewWindow, steps: i32) -> Result<(), String> {
    pins::zoom(&window, pin_id(&window)?, steps)
}

/// Starts (`begin`) or follows the drag of a corner of the calling pin, which keeps its proportions.
// Not async: the moves of a drag must run in the order the pointer made them.
#[tauri::command]
pub fn pin_resize(
    app: AppHandle,
    window: WebviewWindow,
    corner: pins::Corner,
    begin: bool,
) -> Result<(), String> {
    pins::resize(&app, &window, pin_id(&window)?, corner, begin)
}

/// Moves the calling pin by physical pixels.
#[tauri::command(async)]
pub fn pin_move(window: WebviewWindow, dx: i32, dy: i32) -> Result<(), String> {
    pins::nudge(&window, dx, dy)
}

/// Runs an action on pin `id`.
#[tauri::command(async)]
pub fn pin_do(app: AppHandle, action: pins::Action, id: u64) -> Result<(), String> {
    pins::act(&app, action, id)
}

#[tauri::command(async)]
pub fn history_open(app: AppHandle) -> tauri::Result<()> {
    surfaces::open_history(&app)
}

#[tauri::command(async)]
pub fn history_list(app: AppHandle) -> Result<history::View, String> {
    history::view(&app)
}

/// The history entries, newest first, of `program` (`chrome`) when given, whose text holds every word of `query`.
#[tauri::command(async)]
pub fn history_search(app: AppHandle, query: String, program: Option<String>) -> Vec<history::Hit> {
    history::search(&app, &query, program.as_deref())
}

/// Runs an action on history entry `id`.
#[tauri::command(async)]
pub fn history_do(app: AppHandle, action: history::Action, id: u64) -> Result<(), String> {
    history::act(&app, action, id)
}

/// Empties the history; the saved files stay. A copy that will not go stays listed and the error comes back:
/// clearing again tries it again.
#[tauri::command(async)]
pub fn history_clear(app: AppHandle) -> Result<(), String> {
    history::clear(&app)
}

#[tauri::command(async)]
pub fn library_open(app: AppHandle) -> tauri::Result<()> {
    surfaces::open_library(&app)
}

#[tauri::command(async)]
pub fn library_list(app: AppHandle) -> Result<library::Listing, String> {
    library::list(&app)
}

/// Runs an action on file `name` of the captures folder; a drag returns once the mouse button is released.
#[tauri::command(async)]
pub fn library_do(app: AppHandle, action: library::Action, name: String) -> Result<(), String> {
    let result = library::act(&app, action, &name);
    trace(format_args!("library_do {action:?} {result:?}"));
    result
}

/// The pixels of a library file the page decoded (raw RGBA in the body, `width` header) are copied with the
/// file (`action` copy) or written next to it in another `format` (`action` convert, returns the new name).
/// The `name` header is URI-encoded: headers carry ASCII only.
#[tauri::command(async)]
pub fn library_image(app: AppHandle, request: Request) -> Result<Option<String>, String> {
    let InvokeBody::Raw(rgba) = request.body() else {
        return Err("the image is missing".into());
    };
    let name = decode_uri(header(&request, "name")).ok_or("a bad file name")?;
    let image = pixels(&request, rgba)?;
    match header(&request, "action") {
        "copy" => library::copy(&app, &name, &image).map(|_| None),
        "convert" => {
            let format =
                serde_json::from_value(header(&request, "format").into()).map_err(crate::text)?;
            library::convert(&app, &name, &image, format).map(Some)
        }
        other => Err(format!("unknown library output {other}")),
    }
}

/// Undoes `encodeURIComponent`.
fn decode_uri(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                u8::from_str_radix(std::str::from_utf8(&[rest.next()?, rest.next()?]).ok()?, 16)
                    .ok()?
            }
            other => other,
        });
    }
    String::from_utf8(bytes).ok()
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

/// The bar's mode and delay, relayed to the overlays of the other screens: in Window or Screen mode, they light
/// up and capture the window or the screen under the pointer too.
#[tauri::command]
pub fn overlay_mode(app: AppHandle, mode: String, delay: u8) -> tauri::Result<()> {
    app.emit(
        "overlay:mode",
        serde_json::json!({ "mode": mode, "delay": delay }),
    )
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
    let origin = window.outer_position().map_err(crate::text)?;
    let size = window.outer_size().map_err(crate::text)?;
    surfaces::wait_all_shut_out();
    let start = std::time::Instant::now();
    let shot = glass::backdrop(origin.x, origin.y, size.width as i32, size.height as i32);
    trace(format_args!(
        "glass_backdrop {} {:.1} ms",
        window.label(),
        start.elapsed().as_secs_f64() * 1000.0
    ));
    shot.map(Response::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactivating_history_waits_for_the_previous_cleanup() {
        save_and_prune(|| {
            let blocked = std::thread::spawn(|| {
                matches!(SAVING.try_lock(), Err(std::sync::TryLockError::WouldBlock))
            });
            assert!(blocked.join().unwrap());
        });
        assert!(SAVING.try_lock().is_ok());
    }

    #[test]
    fn files_picker_rejects_private_folder_before_creating_it() {
        let root = std::env::temp_dir().join(format!("pick-{}", std::process::id()));
        let data = root.join("app.keenshot.dev");
        std::fs::create_dir(&root).unwrap();
        let roots = (data.clone(), root.join("temp"));
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&roots.1).unwrap();
        assert!(folder_status(root.join("pictures"), &roots, true).usable);
        let picked = folder_status(data.join("history"), &roots, true);
        assert!(
            !picked.usable && !picked.path.exists(),
            "internal destination accepted"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_page_changes_only_the_settings_it_shows() {
        let before = Settings::default();
        // Every field the test reads differs from what is there.
        let sent = Settings {
            history_days: before.history_days + 1,
            project_folder: Some("forged".into()),
            export_folder: Some("forged".into()),
            links: !before.links,
            agents: !before.agents,
            window_shadow: !before.window_shadow,
            style_preset: Some("mine".into()),
            rec_gif: !before.rec_gif,
            counter: before.counter + 1,
            image_close: !before.image_close,
            video_close: Some(true),
            ..Settings::default()
        };
        for label in ["windows-2", "editor-0", "overlay-1", "menu", "thumbs"] {
            let mut current = before.clone();
            accept(label, &mut current, sent.clone());
            assert_eq!(current.history_days, before.history_days, "{label}");
            assert_eq!(current.links, before.links, "{label}");
            assert_eq!(current.agents, before.agents, "{label}");
            assert_eq!(current.counter, before.counter, "{label}");
            assert_eq!(current.image_close, before.image_close, "{label}");
            let shows = |page: &str| label == page;
            assert_eq!(
                current.window_shadow != before.window_shadow,
                shows("windows-2"),
                "{label}"
            );
            assert_eq!(current.style_preset.is_some(), shows("editor-0"), "{label}");
            assert_eq!(
                current.rec_gif != before.rec_gif,
                shows("overlay-1"),
                "{label}"
            );
        }
        let mut current = before.clone();
        accept("preferences", &mut current, sent.clone());
        assert_eq!(
            (current.history_days, current.links, current.agents),
            (sent.history_days, sent.links, sent.agents)
        );
        assert_eq!(current.counter, before.counter);
        assert_eq!(current.project_folder, before.project_folder);
        assert_eq!(current.export_folder, before.export_folder);
        // Only an action that worked changes what is offered next.
        assert_eq!(current.image_close, before.image_close);
        assert_eq!(current.video_close, before.video_close);
    }

    #[test]
    fn quick_settings_are_scoped_to_the_capture_bar_and_preferences() {
        let sent = Settings {
            hide_icons: false,
            rec_cursor: false,
            cursor: false,
            rec_countdown: true,
            rec_countdown_seconds: 5,
            edit_project: false,
            demo: settings::Demo {
                on: true,
                prompter_size: 40,
                prompter_speed: 60,
                ..Default::default()
            },
            ..Default::default()
        };
        for label in [
            "overlay-0",
            "preferences",
            "recbar-0",
            "editor-0",
            "menu",
            "prompter-0",
        ] {
            let mut current = Settings::default();
            accept(label, &mut current, sent.clone());
            let allowed = matches!(label, "overlay-0" | "preferences");
            assert_eq!(current.hide_icons, !allowed);
            assert_eq!(current.rec_countdown, allowed);
            assert_eq!(current.rec_countdown_seconds, if allowed { 5 } else { 3 });
            assert_eq!(current.cursor, !allowed);
            assert_eq!(current.rec_cursor, !allowed);
            assert_eq!(current.edit_project, !allowed);
            // The prompter changes how its text reads, never the profile.
            assert_eq!(current.demo.on, allowed);
            assert_eq!(
                (current.demo.prompter_size, current.demo.prompter_speed) == (40, 60),
                allowed || label == "prompter-0",
                "{label}"
            );
        }
    }

    #[test]
    fn a_uri_encoded_name_decodes_and_a_broken_one_is_refused() {
        assert_eq!(
            super::decode_uri("%C3%89cran%20(2).png").as_deref(),
            Some("Écran (2).png")
        );
        assert_eq!(super::decode_uri("bad%2"), None);
    }
}
