//! Captures for AI agents (`keenshot-cli` and its MCP server), asked over the agents' channel (`pipe.rs`). A screen, an area
//! or a window is shot without any of a capture's effects on the user: no clipboard, thumbnail, editor, captures folder
//! or previous area. The file goes to `<app_data>/agent`, the history marks its copy, and a message says an agent took
//! it. An interactive capture is the user's: the bar opens, and whatever its mode, `modes::deliver` hands the image here.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use bridge::Code;
use image::RgbaImage;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};

use crate::capture::{self, Notice, Target, WHOLE};
use crate::links::{self, Problem};
use crate::modes::{self, Then};
use crate::surfaces::{self, Start};
use crate::{history, output, pick, settings, shell};

/// What an agent is told when a request fails: a code of `bridge` and a stable English message.
pub type Failure = (Code, String);

const FOLDER: &str = "agent";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const BUSY: &str = "a selection, a recording, a scrolling capture or a countdown is in progress";

type Delivery = Result<(RgbaImage, Option<Notice>), Failure>;

/// Where the image of the interactive capture in progress goes; one at a time.
static WAITING: Mutex<Option<mpsc::Sender<Delivery>>> = Mutex::new(None);

/// What an agent asks to capture.
#[derive(Deserialize)]
#[serde(tag = "target", rename_all = "snake_case")]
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
    /// The user takes it with the bar, or cancels.
    Interactive,
}

/// Which image to read the text of, and optionally which part of it.
#[derive(Deserialize)]
struct Read {
    file: Option<PathBuf>,
    capture: Option<u64>,
    #[serde(flatten)]
    area: Area,
}

fn failed(error: impl ToString) -> Failure {
    (Code::Failed, error.to_string())
}

fn invalid(why: impl Into<String>) -> Failure {
    (Code::Invalid, why.into())
}

fn problem(problem: Problem) -> Failure {
    match problem {
        Problem::Invalid(why) => invalid(why),
        Problem::Unknown => invalid("unknown"),
    }
}

pub fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(crate::text)?.join(FOLDER))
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

/// `capture`: takes what `args` asks and answers with the file and what it shows. An interactive capture whose caller
/// hangs up (`gone`) closes its bar.
pub fn capture(app: &AppHandle, args: Value, gone: crate::pipe::Gone) -> Result<Value, Failure> {
    let request: Request = serde_json::from_value(args).map_err(invalid_args)?;
    if busy(app).is_some() {
        return Err((Code::Busy, BUSY.into()));
    }
    let method = settings::get(app).method;
    match request {
        Request::Interactive => interactive(app, gone),
        Request::Screen { screen } => {
            let (on, number) = screen_of(app, screen)?;
            shoot(app, &on, WHOLE, number)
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
            shoot(app, &on, rect, number)
        }
        Request::Window { id, title } => {
            let listed = pick::list();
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
            let window = found.ok_or((Code::NotFound, "no such window".to_string()))?;
            let source = shell::window_source(window.id);
            let (image, notice) =
                capture::shot(Target::Window(window.id), false, method).map_err(failed)?;
            // SAFETY: takes a window handle by value; with MONITOR_DEFAULTTONEAREST it returns a monitor even for a stale one.
            let monitor =
                unsafe { MonitorFromWindow(HWND(window.id as *mut _), MONITOR_DEFAULTTONEAREST) }.0
                    as isize;
            let kept = keep(app, image, notice, source, number_of(app, monitor));
            surfaces::toast(app, "agentCapture");
            kept
        }
    }
}

fn invalid_args(error: serde_json::Error) -> Failure {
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
) -> Result<Value, Failure> {
    let source = shell::foreground();
    let method = settings::get(app).method;
    let (image, notice) = surfaces::with_surfaces_shown(app, &[on.monitor], || {
        capture::shot(Target::Monitor(on.monitor, rect), false, method)
    })
    .map_err(failed)?;
    let kept = keep(app, image, notice, source, Some(number));
    surfaces::toast(app, "agentCapture");
    kept
}

/// Writes the agent's file, lets the history keep a copy marked as an agent's, and says what it holds.
fn keep(
    app: &AppHandle,
    image: RgbaImage,
    notice: Option<Notice>,
    (program, title): (String, String),
    screen: Option<u32>,
) -> Result<Value, Failure> {
    let id = history::now_id();
    let path = folder(app).map_err(failed)?.join(format!("{id}.png"));
    let png = output::encode(&image, output::Format::Png, 100).map_err(failed)?;
    crate::write_whole(&path, &png).map_err(failed)?;
    let name = output::name_for(&settings::get(app), (program.clone(), title.clone()));
    history::record_agent(app, id, path.clone(), name);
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
    // Content protected against capture comes out black whatever the method: trying again changes nothing.
    if notice == Some(Notice::Black) {
        result["notice"] = json!("black");
    }
    Ok(result)
}

/// Opens the bar for the user and waits for its capture, whatever its mode, or for its end without one.
fn interactive(app: &AppHandle, gone: crate::pipe::Gone) -> Result<Value, Failure> {
    let (sender, inbox) = mpsc::channel();
    {
        let mut waiting = WAITING.lock().unwrap();
        if waiting.is_some() {
            return Err((Code::Busy, BUSY.into()));
        }
        *waiting = Some(sender);
    }
    match surfaces::show_overlays_on(app, Start::Bar, None, None, Then::Agent) {
        Ok(true) => {}
        // The screens were taken between `busy` and now.
        Ok(false) => {
            abandoned(Code::Busy, BUSY);
        }
        Err(error) => abandoned(Code::Failed, &error.to_string()),
    }
    let (image, notice) = wait(app, &inbox, gone)?;
    keep(app, image, notice, surfaces::source(), None)
}

/// The interactive capture's image, or why there is none. Escape, the selection shortcut, a selection that becomes
/// a recording, a window grid closed without a pick: the selection ends and nothing is left that could still deliver,
/// which this notices within about 2 s: the bar's Window mode ends the selection a moment before it captures, and
/// its grid of windows takes a moment to open. A caller that hangs up meanwhile closes the bar: nobody would get the
/// capture.
fn wait(app: &AppHandle, inbox: &mpsc::Receiver<Delivery>, gone: crate::pipe::Gone) -> Delivery {
    let mut idle = 0;
    loop {
        match inbox.recv_timeout(Duration::from_millis(250)) {
            Ok(delivery) => return delivery,
            Err(RecvTimeoutError::Disconnected) => return Err(failed("the capture was lost")),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if gone() {
            cancel(app);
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
        Some(sender) => {
            let _ = sender.send(Ok((image, notice)));
        }
        None => eprintln!("agent capture: no agent waits for it"),
    }
}

/// Ends the interactive capture in progress, if any, without an image.
pub fn abandoned(code: Code, message: &str) {
    // Taken before `modes` is touched: `modes::expect` reads `waiting` while it holds its own lock.
    let waiting = WAITING.lock().unwrap().take();
    if let Some(sender) = waiting {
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

/// An area of an image, in its pixels.
#[derive(Deserialize, Clone, Copy)]
struct Area {
    x: Option<u32>,
    y: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
}

impl Area {
    /// The part of `image` it names, the whole image when it names none.
    fn of(self, image: RgbaImage) -> Result<RgbaImage, Failure> {
        match (self.x, self.y, self.width, self.height) {
            (None, None, None, None) => Ok(image),
            (Some(x), Some(y), Some(width), Some(height)) => {
                let inside = |start: u32, length: u32, size: u32| {
                    length > 0 && start.checked_add(length).is_some_and(|end| end <= size)
                };
                if !inside(x, width, image.width()) || !inside(y, height, image.height()) {
                    return Err(invalid(format!(
                        "the area leaves the image of {} x {}",
                        image.width(),
                        image.height()
                    )));
                }
                Ok(image::imageops::crop_imm(&image, x, y, width, height).to_image())
            }
            _ => Err(invalid("an area needs x, y, width and height")),
        }
    }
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
    let part = show.area.of(whole)?;
    let (image, shown) = for_model(app, &part)?;
    let mut result = json!({
        "capture": id,
        "path": path,
        "width": width,
        "height": height,
        "image": image,
        "shown": shown,
    });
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

/// `cancel`: the agent gave up on its interactive capture; the bar closes. Nothing to do when none is waiting.
pub fn cancel(app: &AppHandle) -> Value {
    if waiting() {
        let _ = surfaces::dismiss_overlays(app);
        abandoned(Code::Cancelled, "the agent cancelled the capture");
    }
    json!({})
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
    let image = read.area.of(image)?;
    let (lines, qr) = match crate::ocr::qr(&image) {
        Some(code) => (code.lines().map(String::from).collect(), true),
        None => {
            let language = settings::get(app).text_language;
            let lines = crate::ocr::lines(&image, language.as_deref()).map_err(failed)?;
            (lines, false)
        }
    };
    Ok(json!({ "text": lines.join("\n"), "lines": lines, "qr": qr }))
}

/// The file of capture `id`: an agent's, or a copy the history keeps.
fn capture_file(app: &AppHandle, id: u64) -> Result<PathBuf, Failure> {
    let own = folder(app).map_err(failed)?.join(format!("{id}.png"));
    if own.is_file() {
        return Ok(own);
    }
    history::copy_of(app, id).map_err(|_| (Code::NotFound, format!("no capture {id}")))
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
        0 => clear(app),
        _ => prune(app),
    }
}

/// Removes every agent's file, with the history.
pub fn clear(app: &AppHandle) {
    let Ok(folder) = folder(app) else {
        return;
    };
    if let Err(error) = fs::remove_dir_all(folder) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!("agent files: {error}");
        }
    }
}
