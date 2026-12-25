//! Captures for AI agents (`keenshot-cli` and its MCP server), asked over the agents' channel (`pipe.rs`). A screen, an area
//! or a window is shot without any of a capture's effects on the user: no clipboard, thumbnail, editor, captures folder
//! or previous area. The file goes to `<app_data>/agent`, the history marks its copy, and a message says an agent took
//! it. An interactive capture is the user's: the bar opens, and whatever its mode, `modes::deliver` hands the image here.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use bridge::Code;
use image::RgbaImage;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    MonitorFromWindow, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::capture::{self, Notice, Target, WHOLE};
use crate::links::{self, Problem};
use crate::modes::{self, Then};
use crate::record::{self, Action};
use crate::sensitive::{self, Kind};
use crate::surfaces::{self, Start};
use crate::{history, output, pick, settings, shell};

/// What an agent is told when a request fails: a code of `bridge` and a stable English message.
pub type Failure = (Code, String);

const FOLDER: &str = "agent";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const BUSY: &str = "a selection, a recording, a scrolling capture or a countdown is in progress";
const NO_OCR: &str = "KeenShot hides sensitive values from agents but Windows has no OCR language to find them: \
the user can add one in Windows (Settings > Time & language > Language & region, with Optical character \
recognition), or turn off hiding them in KeenShot's Preferences";

type Delivery = Result<(RgbaImage, Option<Notice>), Failure>;

/// Where the image of the interactive capture in progress goes, and the token that names it for its MCP server; one
/// at a time.
static WAITING: Mutex<Option<(Option<String>, mpsc::Sender<Delivery>)>> = Mutex::new(None);

/// What an agent asks to capture. An argument of another capture is refused, never ignored: a window's `id` read as
/// nothing would leave a screen to capture.
#[derive(Deserialize)]
#[serde(tag = "target", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    /// Screen `screen` (1, the main one, by default).
    Screen { screen: Option<u32> },
    /// A window by its handle or by a part of its title, even covered.
    Window {
        id: Option<isize>,
        title: Option<String>,
    },
    /// An area of screen `screen`, in its physical pixels.
    Area {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        screen: Option<u32>,
    },
    /// The user takes it with the bar, or cancels. `token` names it, so that a cancel ends this one alone.
    Interactive { token: Option<String> },
}

/// Which image to read the text of, and optionally which part of it.
#[derive(Deserialize)]
struct Read {
    file: Option<PathBuf>,
    capture: Option<u64>,
    #[serde(flatten)]
    area: Area,
}

pub(crate) fn failed(error: impl ToString) -> Failure {
    (Code::Failed, error.to_string())
}

pub(crate) fn invalid(why: impl Into<String>) -> Failure {
    (Code::Invalid, why.into())
}

fn problem(problem: Problem) -> Failure {
    match problem {
        Problem::Invalid(why) => invalid(why),
        Problem::Unknown => invalid("unknown"),
    }
}

/// Asked again just before a request writes something: agents may have been turned off since it began.
pub(crate) fn still_allowed(app: &AppHandle) -> Result<(), Failure> {
    match settings::get(app).agents {
        true => Ok(()),
        false => Err((Code::Disabled, crate::feedback::REVOKED.into())),
    }
}

pub fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(crate::data_dir(app)?.join(FOLDER))
}

/// True while an interactive capture of an agent is in progress.
pub fn waiting() -> bool {
    WAITING.lock().unwrap().is_some()
}

/// The window picker is open: its pick would go to whatever its opener asked.
fn picker_open(app: &AppHandle) -> bool {
    app.webview_windows()
        .keys()
        .any(|label| label.starts_with("windows-"))
}

/// What the user is busy with, if anything: an agent's capture changes nothing then and is told `busy`.
pub fn busy(app: &AppHandle) -> Option<&'static str> {
    let doing = [
        (surfaces::selecting(), "selection"),
        (crate::record::busy(), "recording"),
        (crate::scroll::busy(), "scrolling capture"),
        (modes::counting(), "countdown"),
        (waiting(), "interactive capture"),
        (picker_open(app), "window picker"),
    ];
    doing.into_iter().find(|(on, _)| *on).map(|(_, what)| what)
}

/// `capture`: takes what `args` asks and answers with the file and what it shows, and with `preview`, the image as a
/// model sees it, made from the pixels taken rather than from the file read back. An interactive capture whose caller
/// hangs up (`gone`) closes its bar.
pub fn capture(
    app: &AppHandle,
    mut args: Value,
    gone: crate::pipe::Gone,
) -> Result<Value, Failure> {
    let preview = args
        .as_object_mut()
        .and_then(|args| args.remove("preview"))
        .is_some_and(|preview| preview == true);
    let request: Request = serde_json::from_value(args).map_err(invalid_args)?;
    if busy(app).is_some() {
        return Err((Code::Busy, BUSY.into()));
    }
    let method = settings::get(app).method;
    match request {
        Request::Interactive { token } => interactive(app, token, gone, preview),
        Request::Screen { screen } => {
            let (on, number) = screen_of(app, screen)?;
            shoot(app, &on, WHOLE, number, preview)
        }
        Request::Area {
            x,
            y,
            width,
            height,
            screen,
        } => {
            if width == 0 || height == 0 {
                return Err(invalid("the area is empty"));
            }
            let (on, number) = screen_of(app, screen)?;
            let rect = links::rect(&on, Some((x, y, width, height))).map_err(problem)?;
            shoot(app, &on, rect, number, preview)
        }
        Request::Window { id, title } => {
            let window = find_window(id, title)?;
            let source = shell::window_source(window.id);
            let (mut image, notice) =
                capture::shot(Target::Window(window.id), false, method).map_err(failed)?;
            let boxes = redact(app, &mut image)?;
            // SAFETY: takes a window handle by value; with MONITOR_DEFAULTTONEAREST it returns a monitor even for a stale one.
            let monitor =
                unsafe { MonitorFromWindow(HWND(window.id as *mut _), MONITOR_DEFAULTTONEAREST) }.0
                    as isize;
            let kept = keep(
                app,
                image,
                boxes,
                notice,
                source,
                number_of(app, monitor),
                preview,
            );
            if kept.is_ok() {
                surfaces::toast(app, "agentCapture");
            }
            kept
        }
    }
}

/// A window by its handle, or the frontmost whose title holds `title`, in any case.
fn find_window(id: Option<isize>, title: Option<String>) -> Result<pick::Listed, Failure> {
    find_window_in(pick::list(), id, title)
}

pub(crate) fn find_window_in(
    listed: Vec<pick::Listed>,
    id: Option<isize>,
    title: Option<String>,
) -> Result<pick::Listed, Failure> {
    let found = match (id, title) {
        (Some(id), None) => listed.into_iter().find(|window| window.id == id),
        (None, Some(title)) if !title.trim().is_empty() => {
            let title = title.to_lowercase();
            // `list` runs front to back: the frontmost of the windows that match.
            listed
                .into_iter()
                .find(|window| window.title.to_lowercase().contains(&title))
        }
        _ => return Err(invalid("give the window's id or a part of its title")),
    };
    found.ok_or((Code::NotFound, "no such window".to_string()))
}

pub(crate) fn invalid_args(error: serde_json::Error) -> Failure {
    invalid(format!("invalid arguments: {error}"))
}

/// Screen `number`, the main one (1) when none is given.
fn screen_of(app: &AppHandle, number: Option<u32>) -> Result<(links::Screen, u32), Failure> {
    let number = number.unwrap_or(1);
    let count = app.available_monitors().map_err(failed)?.len();
    if number == 0 || number as usize > count {
        return Err((Code::NotFound, format!("no screen {number}")));
    }
    Ok((links::screen(app, Some(number)).map_err(problem)?, number))
}

/// The number of the screen of `monitor` (`HMONITOR`), as `screen_of` counts them.
fn number_of(app: &AppHandle, monitor: isize) -> Option<u32> {
    let count = app.available_monitors().ok()?.len() as u32;
    (1..=count).find(|&number| {
        links::screen(app, Some(number)).is_ok_and(|screen| screen.monitor == monitor)
    })
}

/// Shoots `rect` of a screen, without the pointer, KeenShot's open windows let in as for any capture of the user.
fn shoot(
    app: &AppHandle,
    on: &links::Screen,
    rect: capture::Rect,
    number: u32,
    preview: bool,
) -> Result<Value, Failure> {
    // The window in front names the shot only when it is on that screen: in front on another one, it is not in it.
    // SAFETY: no argument; returns a handle by value.
    let front = unsafe { GetForegroundWindow() };
    // SAFETY: takes a window handle by value; with MONITOR_DEFAULTTONULL it returns null for no window or a stale one.
    let source =
        match unsafe { MonitorFromWindow(front, MONITOR_DEFAULTTONULL) }.0 as isize == on.monitor {
            true => shell::window_source(front.0 as isize),
            false => Default::default(),
        };
    let settings = settings::get(app);
    // With values to hide, the whole screen is shot and read: the part of a value the area cuts is hidden too.
    let kinds = hidden(app);
    let (taken, kept) = match kinds.is_empty() {
        true => (rect, WHOLE),
        false => (WHOLE, rect),
    };
    let (image, notice) = surfaces::with_surfaces_shown(app, &[on.monitor], || {
        capture::shot_kept(
            Target::Monitor(on.monitor, taken),
            false,
            settings.method,
            kept,
        )
    })
    .map_err(failed)?;
    let (image, boxes) = match kinds.is_empty() {
        true => (image, None),
        false => {
            let (image, boxes) = area_of(image, rect, &kinds, settings.text_language.as_deref())?;
            (image, Some(boxes))
        }
    };
    let kept = keep(app, image, boxes, notice, source, Some(number), preview);
    if kept.is_ok() {
        surfaces::toast(app, "agentCapture");
    }
    kept
}

/// `rect` of `screen` with the values of `kinds` blacked out first over the whole screen, and the boxes of those in it,
/// in its pixels. With no kind, only the rectangle.
fn area_of(
    mut screen: RgbaImage,
    (left, top, right, bottom): capture::Rect,
    kinds: &[Kind],
    language: Option<&str>,
) -> Result<(RgbaImage, Vec<[f32; 4]>), Failure> {
    let boxes = match kinds.is_empty() {
        true => Vec::new(),
        false => blackout(&mut screen, kinds, language)?,
    };
    let (width, height) = (
        right.min(screen.width()).saturating_sub(left),
        bottom.min(screen.height()).saturating_sub(top),
    );
    if (left, top, width, height) == (0, 0, screen.width(), screen.height()) {
        return Ok((screen, boxes));
    }
    let area = [left as f32, top as f32, width as f32, height as f32];
    let boxes = boxes
        .into_iter()
        .filter(|&found| sensitive::overlap(found, area))
        .map(|[x, y, w, h]| [x - area[0], y - area[1], w, h])
        .collect();
    let part = image::imageops::crop_imm(&screen, left, top, width, height).to_image();
    Ok((part, boxes))
}

/// Writes the agent's file, lets the history keep a copy marked as an agent's, and says what it holds, with the image
/// as a model sees it when `preview`. `boxes` are the values already blacked out in `image`, `None` when none is to be
/// hidden.
fn keep(
    app: &AppHandle,
    image: RgbaImage,
    boxes: Option<Vec<[f32; 4]>>,
    notice: Option<Notice>,
    (program, title): (String, String),
    screen: Option<u32>,
    preview: bool,
) -> Result<Value, Failure> {
    let id = history::now_id();
    let path = folder(app).map_err(failed)?.join(format!("{id}.png"));
    let png = output::encode(&image, output::Format::Png, 100).map_err(failed)?;
    still_allowed(app)?;
    crate::write_whole(&path, &png).map_err(failed)?;
    let name = output::name_for(&settings::get(app), (program.clone(), title.clone()));
    history::record_agent(app, id, path.clone(), name, program.clone());
    prune(app);
    let mut result = json!({
        "capture": id,
        "path": path,
        "width": image.width(),
        "height": image.height(),
        "app": program,
        "title": title,
    });
    if let Some(screen) = screen {
        result["screen"] = json!(screen);
    }
    if let Some(boxes) = boxes {
        result["redacted"] = json!(boxes.len());
    }
    // Content protected against capture comes out black whatever the method: trying again changes nothing.
    if notice == Some(Notice::Black) {
        result["notice"] = json!("black");
    }
    if preview {
        let (data, shown) = for_model(app, &image)?;
        result["image"] = json!(data);
        result["shown"] = shown;
    }
    Ok(result)
}

/// Opens the bar for the user and waits for its capture, whatever its mode, or for its end without one.
fn interactive(
    app: &AppHandle,
    token: Option<String>,
    gone: crate::pipe::Gone,
    preview: bool,
) -> Result<Value, Failure> {
    let (sender, inbox) = mpsc::channel();
    {
        let mut waiting = WAITING.lock().unwrap();
        if waiting.is_some() {
            return Err((Code::Busy, BUSY.into()));
        }
        *waiting = Some((token.clone(), sender));
    }
    match surfaces::show_overlays_on(app, Start::Bar, None, None, Then::Agent) {
        Ok(true) => {}
        // The screens were taken between `busy` and now.
        Ok(false) => {
            abandoned(Code::Busy, BUSY);
        }
        Err(error) => abandoned(Code::Failed, &error.to_string()),
    }
    let (mut image, notice) = wait(app, &inbox, token.as_deref(), gone)?;
    let boxes = redact(app, &mut image)?;
    keep(app, image, boxes, notice, surfaces::source(), None, preview)
}

/// The interactive capture's image, or why there is none. Escape, the selection shortcut, a selection that becomes
/// a recording, a window grid closed without a pick: the selection ends and nothing is left that could still deliver,
/// which this notices within about 2 s: the bar's Window mode ends the selection a moment before it captures, and
/// its grid of windows takes a moment to open. A caller that hangs up meanwhile closes the bar: nobody would get the
/// capture.
fn wait(
    app: &AppHandle,
    inbox: &mpsc::Receiver<Delivery>,
    token: Option<&str>,
    gone: crate::pipe::Gone,
) -> Delivery {
    let mut idle = 0;
    loop {
        match inbox.recv_timeout(Duration::from_millis(250)) {
            Ok(delivery) => return delivery,
            Err(RecvTimeoutError::Disconnected) => return Err(failed("the capture was lost")),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if gone() {
            end_interactive(
                app,
                token,
                Code::Cancelled,
                "the agent cancelled the capture",
            );
            continue;
        }
        // Once taken from `modes`, the capture is under way: it delivers, or its error ends the wait.
        let open =
            !modes::for_agent() || surfaces::selecting() || modes::counting() || picker_open(app);
        idle = if open { 0 } else { idle + 1 };
        if idle >= 8 {
            abandoned(Code::Cancelled, "the capture was cancelled");
        }
    }
}

/// The interactive capture's image, from `modes::deliver`.
pub fn delivered(image: RgbaImage, notice: Option<Notice>) {
    let waiting = WAITING.lock().unwrap().take();
    match waiting {
        Some((_, sender)) => {
            let _ = sender.send(Ok((image, notice)));
        }
        None => eprintln!("agent capture: no agent waits for it"),
    }
}

/// Ends the interactive capture in progress, if any, without an image.
pub fn abandoned(code: Code, message: &str) {
    // Taken before `modes` is touched: `modes::expect` reads `waiting` while it holds its own lock.
    let waiting = WAITING.lock().unwrap().take();
    if let Some((_, sender)) = waiting {
        modes::forget_agent();
        let _ = sender.send(Err((code, message.to_string())));
    }
}

/// The user's last capture still in the history: its id, file and name. An agent's are left out.
fn latest_file(app: &AppHandle) -> Result<(u64, PathBuf, String), Failure> {
    if settings::get(app).history_days == 0 {
        return Err((
            Code::NotFound,
            "history is off: KeenShot keeps no capture".into(),
        ));
    }
    history::latest(app).ok_or((
        Code::NotFound,
        "no capture of the user in the history".to_string(),
    ))
}

/// `latest`: the user's last capture, from the history.
pub fn latest(app: &AppHandle) -> Result<Value, Failure> {
    let (id, path, name) = latest_file(app)?;
    let (width, height) = image::image_dimensions(&path).map_err(failed)?;
    Ok(json!({ "capture": id, "path": path, "width": width, "height": height, "name": name }))
}

/// How many captures a page of `search` gives.
pub(crate) const PAGE: usize = 10;

/// `search`: the images the history keeps, newest first, `PAGE` from `offset`, whose text holds every word of
/// `query`, taken from program `app` (`chrome`, any case) when given: each one's id, for `image` and `text`, and the
/// line read where the first word is. While values are hidden from agents, the search looks in the masked text and
/// gives masked lines: a hidden value is never found, never shown. A video is left out: an agent cannot open one.
pub fn search(app: &AppHandle, args: Value) -> Result<Value, Failure> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Search {
        #[serde(default)]
        query: String,
        app: Option<String>,
        #[serde(default)]
        offset: usize,
    }
    let asked: Search = serde_json::from_value(args).map_err(invalid_args)?;
    // The history names a program without `.exe`, as `list_windows` and the capture tools do.
    let program = asked.app.as_deref().map(str::trim).map(|program| {
        let cut = program.len().saturating_sub(4);
        match program
            .get(cut..)
            .is_some_and(|end| end.eq_ignore_ascii_case(".exe"))
        {
            true => &program[..cut],
            false => program,
        }
    });
    let program = program.filter(|program| !program.is_empty());
    if asked.query.trim().is_empty() && program.is_none() {
        return Err(invalid("give a query, an app or both"));
    }
    if settings::get(app).history_days == 0 {
        return Err((
            Code::NotFound,
            "history is off: KeenShot keeps no capture".into(),
        ));
    }
    let hits = history::image_search(app, &asked.query, program, asked.offset);
    Ok(page(hits, asked.offset, utc))
}

fn page(
    hits: Vec<(history::Entry, String)>,
    offset: usize,
    taken: impl Fn(u64) -> String,
) -> Value {
    let more = hits.len() > PAGE;
    let captures: Vec<Value> = hits
        .into_iter()
        .take(PAGE)
        .map(|(entry, line)| {
            json!({
                "capture": entry.id,
                "name": entry.name,
                "taken": taken(entry.id),
                "app": entry.app,
                "agent": entry.agent,
                "line": line,
            })
        })
        .collect();
    let mut result = json!({ "captures": captures });
    if more {
        result["next_offset"] = json!(offset + PAGE);
    }
    result
}

/// `ms` milliseconds since 1970 as a time in UTC, `2026-12-09T10:12:00Z`.
fn utc(ms: u64) -> String {
    let (days, seconds) = (ms / 1000 / 86_400, ms / 1000 % 86_400);
    // Days to a date in the proleptic Gregorian calendar, in eras of 400 years from March 1st, year 0.
    let day = days + 719_468;
    let (era, of_era) = (day / 146_097, day % 146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let date = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// An area of an image, in its pixels.
#[derive(Deserialize, Clone, Copy)]
struct Area {
    x: Option<u32>,
    y: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
}

impl Area {
    /// Its left, top, width and height, `None` when it names no area.
    fn given(self) -> Result<Option<(u32, u32, u32, u32)>, Failure> {
        match (self.x, self.y, self.width, self.height) {
            (None, None, None, None) => Ok(None),
            (Some(x), Some(y), Some(width), Some(height)) => Ok(Some((x, y, width, height))),
            _ => Err(invalid("an area needs x, y, width and height")),
        }
    }

    /// `given`, checked to lie in an image of `width` by `height`.
    fn within(self, width: u32, height: u32) -> Result<Option<(u32, u32, u32, u32)>, Failure> {
        let given = self.given()?;
        if let Some((x, y, w, h)) = given {
            if !fits(x, w, width) || !fits(y, h, height) {
                return Err(invalid(format!(
                    "the area leaves the image of {width} x {height}"
                )));
            }
        }
        Ok(given)
    }
}

/// Whether `length` pixels from `at` are not empty and end within `most`.
pub(crate) fn fits(at: u32, length: u32, most: u32) -> bool {
    length > 0 && at.checked_add(length).is_some_and(|end| end <= most)
}

/// Which capture to show a model, and optionally which part of it.
#[derive(Deserialize)]
struct Show {
    capture: Option<u64>,
    #[serde(flatten)]
    area: Area,
}

/// `image`: a capture (the user's last one by default), or an area of it, as a PNG for a model: in base64, shrunk
/// to `agent_image_max` on its longest side. `scale` is the image's pixels per pixel of the file, so a point read on
/// the image is at `area + point / scale` in the file.
pub fn image(app: &AppHandle, args: Value) -> Result<Value, Failure> {
    let show: Show = serde_json::from_value(args).map_err(invalid_args)?;
    let (id, path) = match show.capture {
        Some(id) => (id, capture_file(app, id)?),
        None => latest_file(app).map(|(id, path, _)| (id, path))?,
    };
    let whole = history::decode(&path).map_err(failed)?;
    let (width, height) = whole.dimensions();
    // Checked before the OCR reads anything.
    let rect = match show.area.within(width, height)? {
        Some((x, y, w, h)) => (x, y, x + w, y + h),
        None => WHOLE,
    };
    // The whole image is read, so that a value the area cuts is hidden too. The user's file is left as it is.
    let kinds = hidden(app);
    let language = settings::get(app).text_language;
    let (part, boxes) = area_of(whole, rect, &kinds, language.as_deref())?;
    let (image, shown) = for_model(app, &part)?;
    let mut result = json!({
        "capture": id,
        "path": path,
        "width": width,
        "height": height,
        "image": image,
        "shown": shown,
    });
    if !kinds.is_empty() {
        result["redacted"] = json!(boxes.len());
    }
    if let Area {
        x: Some(x),
        y: Some(y),
        ..
    } = show.area
    {
        result["area"] = json!({ "x": x, "y": y, "width": part.width(), "height": part.height() });
    }
    Ok(result)
}

/// `image` as a model sees it: a PNG in base64, shrunk to `agent_image_max` on its longest side, and its `shown` size
/// and scale (its pixels per pixel of `image`).
pub fn for_model(app: &AppHandle, image: &RgbaImage) -> Result<(String, Value), Failure> {
    let longest = f64::from(settings::get(app).agent_image_max);
    let shown = crate::thumbs::fitted(image, (longest, longest));
    let png = output::encode(&shown, output::Format::Png, 100).map_err(failed)?;
    let scale = (f64::from(shown.width()) / f64::from(image.width()) * 10_000.0).round() / 10_000.0;
    let size = json!({ "width": shown.width(), "height": shown.height(), "scale": scale });
    Ok((bridge::base64(&png), size))
}

/// `screens`: each screen as `capture` numbers it, in physical pixels.
pub fn screens(app: &AppHandle) -> Result<Value, Failure> {
    let count = app.available_monitors().map_err(failed)?.len() as u32;
    let screens: Vec<Value> = (1..=count)
        .filter_map(|number| {
            let screen = links::screen(app, Some(number)).ok()?;
            Some(json!({
                "screen": number,
                "width": screen.size.0,
                "height": screen.size.1,
                "scale": screen.scale,
                "main": number == 1,
            }))
        })
        .collect();
    Ok(json!({ "screens": screens }))
}

/// `windows`: the windows `capture` can take, front to back, with their application.
pub fn windows() -> Value {
    let windows: Vec<Value> = pick::list()
        .into_iter()
        .map(|window| {
            let (program, _) = shell::window_source(window.id);
            json!({ "id": window.id, "app": program, "title": window.title })
        })
        .collect();
    json!({ "windows": windows })
}

/// `cancel`: the agent gave up on its interactive capture, the one its `token` names; the bar closes. Nothing to do
/// when none is waiting, or when the one waiting is another agent's.
pub fn cancel(app: &AppHandle, args: &Value) -> Value {
    let token = args.get("token").and_then(Value::as_str);
    end_interactive(
        app,
        token,
        Code::Cancelled,
        "the agent cancelled the capture",
    );
    json!({})
}

/// Ends the interactive capture named `token`, if it is the one in progress, and closes its bar.
fn end_interactive(app: &AppHandle, token: Option<&str>, code: Code, message: &str) {
    let ended = {
        let mut waiting = WAITING.lock().unwrap();
        match waiting.as_ref() {
            Some((owner, _)) if owner.as_deref() == token => waiting.take(),
            _ => None,
        }
    };
    if let Some((_, sender)) = ended {
        // Forgotten first: the bar closing below no longer delivers anything.
        modes::forget_agent();
        let _ = sender.send(Err((code, message.to_string())));
        let _ = surfaces::dismiss_overlays(app);
    }
}

/// Agents were just turned off: nothing they had under way goes on, neither an interactive capture, a recording,
/// which is thrown away, nor a wait for feedback.
pub fn revoke(app: &AppHandle) {
    if waiting() {
        let _ = surfaces::dismiss_overlays(app);
        abandoned(Code::Disabled, crate::feedback::REVOKED);
    }
    if record::agents().is_some() {
        record::act(app, Action::Abandon);
    }
    crate::feedback::revoke(app);
}

/// `text`: the text of an image file or of a capture, all of it or of an area: a QR code's, else what OCR reads.
pub fn text(app: &AppHandle, args: Value) -> Result<Value, Failure> {
    let read: Read = serde_json::from_value(args).map_err(invalid_args)?;
    let path = match (read.file, read.capture) {
        (Some(file), None) => links::local_file(file, shell::is_image).map_err(problem)?,
        (None, Some(id)) => capture_file(app, id)?,
        _ => return Err(invalid("give a file or a capture")),
    };
    let image = history::decode(&path).map_err(failed)?;
    let kinds = hidden(app);
    let language = settings::get(app).text_language;
    let (lines, qr, redacted) = read_area(image, read.area, &kinds, language.as_deref())?;
    let mut result = json!({ "text": lines.join("\n"), "lines": lines, "qr": qr });
    if !kinds.is_empty() {
        result["redacted"] = json!(redacted);
    }
    Ok(result)
}

/// The lines of text of `area` of `image`: a QR code's, else what OCR reads, with the values of `kinds` replaced by
/// `[redacted]`; whether it was a QR code, and how many values were replaced.
fn read_area(
    image: RgbaImage,
    area: Area,
    kinds: &[Kind],
    language: Option<&str>,
) -> Result<(Vec<String>, bool, usize), Failure> {
    let given = area.within(image.width(), image.height())?;
    let part = given.map(|(x, y, w, h)| image::imageops::crop_imm(&image, x, y, w, h).to_image());
    if let Some(code) = crate::ocr::qr(part.as_ref().unwrap_or(&image)) {
        // No value spans two lines: the lines stay as many.
        let (code, redacted) = sensitive::redact_text(&code, kinds);
        return Ok((code.lines().map(String::from).collect(), true, redacted));
    }
    // The whole image is read, once: a value the area cuts is found whole, and the area keeps the words whose middle
    // lies in it.
    let read = crate::ocr::read(&image, language).map_err(failed)?;
    let (lines, covered) = match given {
        Some(area) => (
            read.iter()
                .filter_map(|line| words_in(line, area))
                .collect(),
            sensitive::find(&read, kinds),
        ),
        None => (read, Vec::new()),
    };
    let mut redacted = 0;
    let lines = lines
        .iter()
        .map(|line| {
            // From the words read, which finds a value the OCR cut apart.
            let (line, found) = sensitive::redact_line(line, kinds, &covered);
            redacted += found;
            line
        })
        .collect();
    Ok((lines, false, redacted))
}

/// The words of `line` whose middle lies in `(x, y, width, height)`, `None` when none does.
fn words_in(
    line: &crate::ocr::Line,
    (x, y, w, h): (u32, u32, u32, u32),
) -> Option<crate::ocr::Line> {
    let inside = |[left, top, width, height]: [f32; 4]| {
        let (across, down) = (left + width / 2.0, top + height / 2.0);
        (x as f32..(x + w) as f32).contains(&across) && (y as f32..(y + h) as f32).contains(&down)
    };
    let (texts, words): (Vec<String>, Vec<[f32; 4]>) = (line.texts.iter().zip(&line.words))
        .filter(|(_, &bounds)| inside(bounds))
        .map(|(text, &bounds)| (text.clone(), bounds))
        .unzip();
    (!texts.is_empty()).then(|| crate::ocr::Line {
        text: texts.join(" "),
        texts,
        words,
    })
}

/// The kinds of sensitive value an agent must not get, none when the user lets agents get them all.
fn hidden(app: &AppHandle) -> Vec<Kind> {
    let settings = settings::get(app);
    match settings.redact_agents {
        true => settings.redact_kinds,
        false => Vec::new(),
    }
}

/// Blacks out the sensitive values of `image` an agent must not get: their boxes, `None` when none is to be hidden.
fn redact(app: &AppHandle, image: &mut RgbaImage) -> Result<Option<Vec<[f32; 4]>>, Failure> {
    let kinds = hidden(app);
    if kinds.is_empty() {
        return Ok(None);
    }
    let language = settings::get(app).text_language;
    blackout(image, &kinds, language.as_deref()).map(Some)
}

/// Blacks out the values of `kinds` the OCR reads in `image`, and gives their boxes. Without OCR, nothing could be
/// found: the image is refused rather than sent in clear.
fn blackout(
    image: &mut RgbaImage,
    kinds: &[Kind],
    language: Option<&str>,
) -> Result<Vec<[f32; 4]>, Failure> {
    let lines = crate::ocr::read(image, language).map_err(|error| match error.as_str() {
        crate::ocr::NO_LANGUAGE => (Code::Failed, NO_OCR.to_string()),
        _ => failed(format!("sensitive values could not be looked for: {error}")),
    })?;
    let boxes = sensitive::find(&lines, kinds);
    sensitive::redact_image(image, &boxes);
    Ok(boxes)
}

/// The file of capture `id`: an agent's, or a copy the history keeps. One the retention no longer keeps is not read,
/// even when its file would not go; with the history off, an agent's file stays readable until KeenShot quits.
fn capture_file(app: &AppHandle, id: u64) -> Result<PathBuf, Failure> {
    prune(app);
    let gone = || (Code::NotFound, format!("no capture {id}"));
    let own = folder(app).map_err(failed)?.join(format!("{id}.png"));
    if own.is_file() {
        let off = settings::get(app).history_days == 0;
        return match off || !history::outlived(app, id) {
            true => Ok(own),
            false => Err(gone()),
        };
    }
    history::copy_of(app, id).map_err(|_| gone())
}

/// Drops the agents' files older than the history keeps captures. With the history off they stay until KeenShot
/// starts or quits (`clean`): an agent reads its file after the answer.
pub fn prune(app: &AppHandle) {
    let days = settings::get(app).history_days;
    let (Ok(folder), Some(oldest)) = (
        folder(app),
        SystemTime::now().checked_sub(DAY * days as u32),
    ) else {
        return;
    };
    if days == 0 {
        return;
    }
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let changed = entry.metadata().and_then(|meta| meta.modified());
        if changed.is_ok_and(|time| time < oldest) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// At launch and at exit: the retention, and with the history off, no file left.
pub fn clean(app: &AppHandle) {
    match settings::get(app).history_days {
        0 => {
            if let Err(error) = clear(app) {
                eprintln!("{error}");
            }
        }
        _ => prune(app),
    }
}

/// Removes every agent's file, with the history.
pub fn clear(app: &AppHandle) -> Result<(), String> {
    match fs::remove_dir_all(folder(app)?) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("agent files: {error}"))
        }
        _ => Ok(()),
    }
}

const NO_RECORDING: &str = "no recording of an agent is in progress";

/// The session (an MCP server) that started the last agent's recording, `None` for a command: only it controls the
/// recording and reads how it ended. The user's bar controls it all the same.
static OWNER: Mutex<Option<String>> = Mutex::new(None);

/// Whether `session` started the last agent's recording.
fn owns(session: &Option<String>) -> bool {
    *OWNER.lock().unwrap_or_else(PoisonError::into_inner) == *session
}

/// What an agent asks to record: a screen (the main one by default), an area of it, or the rectangle of a window.
/// An unknown argument is refused: a window's `id` taken for nothing would film the whole screen.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    screen: Option<u32>,
    x: Option<u32>,
    y: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
    window: Option<isize>,
    title: Option<String>,
    max_seconds: u32,
    #[serde(default)]
    gif: bool,
    #[serde(default)]
    system_sound: bool,
    session: Option<String>,
}

/// `record_start`: records a screen, an area of one or the rectangle a window has now, for `max_seconds` at most,
/// never with the microphone. The control bar shows whatever the settings say: the user can stop or discard the
/// recording at any time, which `record_get` tells.
pub fn record_start(app: &AppHandle, args: Value) -> Result<Value, Failure> {
    let asked: Recording = serde_json::from_value(args).map_err(invalid_args)?;
    if !(1..=3600).contains(&asked.max_seconds) {
        return Err(invalid("max_seconds goes from 1 to 3600"));
    }
    let (x, y, width, height) = (asked.x, asked.y, asked.width, asked.height);
    let area = Area {
        x,
        y,
        width,
        height,
    }
    .given()?;
    if busy(app).is_some() {
        return Err((Code::Busy, BUSY.into()));
    }
    let (on, number, rect) = match (asked.window, asked.title) {
        (None, None) => {
            let (on, number) = screen_of(app, asked.screen)?;
            let rect = match links::rect(&on, area).map_err(problem)? {
                WHOLE => (0, 0, on.size.0, on.size.1),
                rect => rect,
            };
            (on, number, rect)
        }
        _ if asked.screen.is_some() || area.is_some() => {
            return Err(invalid("a window takes no screen or area"))
        }
        (id, title) => window_rect(app, find_window(id, title)?.id)?,
    };
    let (left, top, right, bottom) = rect;
    // H.264 needs sides of 2 pixels at least.
    if right - left < 2 || bottom - top < 2 {
        return Err(invalid("the area is too small to record"));
    }
    let request = record::Request {
        monitor: on.monitor,
        rect,
        scale: on.scale,
        gif: asked.gif,
        mic: false,
        system: asked.system_sound,
        delay: 0,
        agent: Some(asked.max_seconds),
    };
    // The overlay of the screen is found by its monitor, and the window in front names the file. The owner changes
    // only once the recording has started: a start refused leaves the one in progress to its own session.
    // Not poisoned for good by a panic while starting: agents could record no more until a restart.
    let mut owner = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
    record::start(app, request, None).map_err(|error| match error.as_str() {
        record::NO_BAR => failed(error),
        _ => (Code::Busy, error),
    })?;
    *owner = asked.session;
    drop(owner);
    Ok(json!({
        "state": "recording",
        "screen": number,
        "x": left,
        "y": top,
        "width": right - left,
        "height": bottom - top,
        "max_seconds": asked.max_seconds,
    }))
}

/// The rectangle window `id` has now on its screen, in that screen's physical pixels, cut to it.
fn window_rect(app: &AppHandle, id: isize) -> Result<(links::Screen, u32, capture::Rect), Failure> {
    let hwnd = HWND(id as *mut _);
    let frame = capture::frame_bounds(hwnd).ok_or_else(|| failed("the window has no frame"))?;
    // SAFETY: takes a window handle by value; with MONITOR_DEFAULTTONEAREST it returns a monitor even for a stale one.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as isize;
    let number = number_of(app, monitor).ok_or_else(|| failed("the window's screen is unknown"))?;
    let (on, _) = screen_of(app, Some(number))?;
    let screen = capture::monitor_rect(monitor).map_err(failed)?;
    let (left, top) = (frame.left.max(screen.left), frame.top.max(screen.top));
    let (right, bottom) = (
        frame.right.min(screen.right),
        frame.bottom.min(screen.bottom),
    );
    if right <= left || bottom <= top {
        return Err(invalid("the window is off its screen"));
    }
    let (x, y) = (screen.left, screen.top);
    let rect = (
        (left - x) as u32,
        (top - y) as u32,
        (right - x) as u32,
        (bottom - y) as u32,
    );
    Ok((on, number, rect))
}

/// An order of an agent to its recording.
#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Control {
    Pause,
    Resume,
    Stop,
    Abandon,
}

#[derive(Deserialize)]
struct Order {
    action: Control,
    session: Option<String>,
}

/// `record_control`: pauses or resumes the agent's recording, or stops it and answers with the file once it is made,
/// or throws it away. The user's own recording takes no order from an agent.
pub fn record_control(
    app: &AppHandle,
    args: Value,
    gone: crate::pipe::Gone,
) -> Result<Value, Failure> {
    let Order { action, session } = serde_json::from_value(args).map_err(invalid_args)?;
    // Another session's recording is none of this one's.
    if !owns(&session) {
        return Err((Code::NotFound, NO_RECORDING.into()));
    }
    // A discard is taken while the recording starts or its file is being made too: it is kept until the end.
    if action == Control::Abandon && record::agents().is_some() {
        record::act(app, Action::Abandon);
        return ended(gone);
    }
    // Stopped already, its file being made: a stop waits for it.
    let converting = record::agents().is_some_and(|(state, ..)| state.converting);
    if converting && action == Control::Stop {
        return ended(gone);
    }
    let (state, ..) = taking_orders()?;
    match action {
        Control::Pause | Control::Resume => {
            let pause = action == Control::Pause;
            if state.paused != pause {
                record::act(app, Action::Pause);
                // The recording answers within a frame: the next order reads the state it left.
                let since = Instant::now();
                while record::agents().is_some_and(|(state, ..)| state.paused != pause)
                    && since.elapsed() < Duration::from_secs(1)
                {
                    thread::sleep(Duration::from_millis(10));
                }
            }
            Ok(record_get(&json!({ "session": session })))
        }
        Control::Stop | Control::Abandon => {
            let order = match action {
                Control::Stop => Action::Stop,
                _ => Action::Abandon,
            };
            record::act(app, order);
            ended(gone)
        }
    }
}

/// How the agent's recording ended, once its file is made, a GIF's conversion included. A caller that hangs up stops
/// waiting, not the recording.
fn ended(gone: crate::pipe::Gone) -> Result<Value, Failure> {
    while record::agents().is_some() {
        if gone() {
            return Err(failed("the caller left"));
        }
        thread::sleep(Duration::from_millis(100));
    }
    let outcome = record::outcome().ok_or_else(|| failed("the recording was lost"))?;
    match outcome.error {
        Some(error) => Err(failed(error)),
        None => serde_json::to_value(outcome).map_err(failed),
    }
}

/// The agent's recording, once it has started and before it ends.
fn taking_orders() -> Result<(record::State, u32, bool), Failure> {
    match record::agents() {
        None => Err((Code::NotFound, NO_RECORDING.into())),
        Some((state, ..)) if state.converting => Err((
            Code::Busy,
            "the recording is being made into its file".into(),
        )),
        Some((_, _, false)) => Err((Code::Busy, "the recording is starting".into())),
        Some(live) => Ok(live),
    }
}

/// `record_get`: the agent's recording in progress (`starting`, `recording`, `paused`, `converting`), or how the last
/// one ended (`stopped`, `max_reached`, `abandoned`, `failed`), the user's stop or discard from the bar included;
/// `none` before any, and for another session than the one that started it.
pub fn record_get(args: &Value) -> Value {
    let session = args
        .get("session")
        .and_then(Value::as_str)
        .map(String::from);
    if !owns(&session) {
        return json!({ "state": "none" });
    }
    if let Some((state, max_seconds, _)) = record::agents() {
        let now = match state {
            _ if state.converting => "converting",
            _ if !state.recording => "starting",
            _ if state.paused => "paused",
            _ => "recording",
        };
        return json!({
            "state": now,
            "elapsed_ms": state.elapsed_ms,
            "max_seconds": max_seconds,
            "gif": state.gif,
        });
    }
    match record::outcome() {
        Some(outcome) => serde_json::to_value(outcome).unwrap_or_default(),
        None => json!({ "state": "none" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_only_the_requested_page_is_formatted() {
        let entries: Vec<history::Entry> = (1..=21)
            .rev()
            .map(|id| {
                serde_json::from_value(json!({
                    "id": id, "name": format!("{id}.png"), "kind": "image", "bytes": 1
                }))
                .unwrap()
            })
            .collect();
        let calls = std::cell::Cell::new(0);
        let taken = |id| {
            calls.set(calls.get() + 1);
            utc(id)
        };
        let get = |offset| {
            let hits = entries
                .iter()
                .skip(offset)
                .take(PAGE + 1)
                .map(|entry| (entry.clone(), "masked".into()))
                .collect();
            page(hits, offset, taken)
        };
        let first = get(0);
        assert_eq!(first["captures"][9]["capture"], 12);
        assert_eq!(first["next_offset"], 10);
        let second = get(10);
        assert_eq!(second["captures"][0]["capture"], 11);
        assert_eq!(second["captures"][0]["line"], "masked");
        assert!(get(20).get("next_offset").is_none());
        assert_eq!(calls.get(), 21);
    }

    #[test]
    fn a_capture_id_is_told_as_its_time_in_utc() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(951_782_400_000), "2000-02-29T00:00:00Z");
        assert_eq!(utc(1_797_329_520_999), "2026-12-15T10:12:00Z");
    }

    #[test]
    fn an_argument_of_another_target_is_refused_not_ignored() {
        // A window's `id` given to a recording would otherwise leave no window, and the whole screen filmed.
        let recording = |args| serde_json::from_value::<Recording>(args).is_ok();
        assert!(!recording(json!({ "id": 42, "max_seconds": 5 })));
        assert!(recording(
            json!({ "window": 42, "max_seconds": 5, "session": "1" })
        ));
        let request = |args| serde_json::from_value::<Request>(args).is_ok();
        assert!(!request(json!({ "target": "screen", "window": 42 })));
        assert!(request(json!({ "target": "window", "id": 42 })));
        assert!(request(json!({ "target": "interactive", "token": "1-2" })));
    }

    fn fixture(png: &[u8]) -> RgbaImage {
        image::load_from_memory(png).unwrap().to_rgba8()
    }

    #[test]
    fn an_image_with_nothing_to_hide_is_left_as_it_is() {
        let plain = fixture(include_bytes!("../fixtures/ocr.png"));
        let mut read = plain.clone();
        assert_eq!(blackout(&mut read, &Kind::ALL, None), Ok(Vec::new()));
        assert!(read == plain);
    }

    // The card number of the fixture runs from x 37 to 157, at y 30: these areas keep its first two groups.
    #[test]
    fn a_value_the_area_cuts_is_hidden_in_the_text_read() {
        let image = fixture(include_bytes!("../fixtures/sensitive.png"));
        let area = Area {
            x: Some(0),
            y: Some(25),
            width: Some(110),
            height: Some(20),
        };
        let (lines, _, redacted) = read_area(image, area, &Kind::ALL, None).unwrap();
        assert!(lines.iter().all(|line| !line.contains("4539")), "{lines:?}");
        assert_eq!(redacted, 1, "{lines:?}");
    }

    #[test]
    fn a_value_the_area_cuts_is_blacked_out_in_a_capture() {
        let screen = fixture(include_bytes!("../fixtures/sensitive.png"));
        let (part, boxes) = area_of(screen, (0, 25, 110, 45), &Kind::ALL, None).unwrap();
        assert_eq!(part.dimensions(), (110, 20));
        assert_eq!(boxes.len(), 1);
        let read = crate::ocr::read(&part, None).unwrap();
        let read: Vec<&String> = read.iter().map(|line| &line.text).collect();
        assert!(read.iter().all(|line| !line.contains("4539")), "{read:?}");
    }

    #[test]
    fn an_image_is_refused_when_nothing_can_be_looked_for() {
        // Zulu: an OCR language Windows does not ship.
        let mut image = fixture(include_bytes!("../fixtures/ocr.png"));
        assert_eq!(
            blackout(&mut image, &Kind::ALL, Some("zu-ZA")),
            Err((Code::Failed, NO_OCR.to_string()))
        );
    }
}
