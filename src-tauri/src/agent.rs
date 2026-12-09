//! Captures for AI agents (`keenshot-cli`, later MCP), asked over the agents' channel (`pipe.rs`). A screen, an area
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
    x: Option<u32>,
    y: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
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

fn folder(app: &AppHandle) -> Result<PathBuf, String> {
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

/// The user is busy with a capture of their own: an agent's request changes nothing and is told `busy`.
fn busy(app: &AppHandle) -> bool {
    surfaces::selecting()
        || crate::record::busy()
        || crate::scroll::busy()
        || modes::counting()
        || waiting()
        || picker_open(app)
}

/// `capture`: takes what `args` asks and answers with the file and what it shows.
pub fn capture(app: &AppHandle, args: Value) -> Result<Value, Failure> {
    let request: Request = serde_json::from_value(args).map_err(invalid_args)?;
    if busy(app) {
        return Err((Code::Busy, BUSY.into()));
    }
    let method = settings::get(app).method;
    match request {
        Request::Interactive => interactive(app),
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
fn interactive(app: &AppHandle) -> Result<Value, Failure> {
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
    let (image, notice) = wait(app, &inbox)?;
    keep(app, image, notice, surfaces::source(), None)
}

/// The interactive capture's image, or why there is none. Escape, the selection shortcut, a selection that becomes
/// a recording, a window grid closed without a pick: the selection ends and nothing is left that could still deliver,
/// which this notices within about 2 s: the bar's Window mode ends the selection a moment before it captures, and
/// its grid of windows takes a moment to open.
// ponytail: an agent that hangs up meanwhile is not noticed; the user's capture then only lands in `agent/`.
fn wait(app: &AppHandle, inbox: &mpsc::Receiver<Delivery>) -> Delivery {
    let mut idle = 0;
    loop {
        match inbox.recv_timeout(Duration::from_millis(250)) {
            Ok(delivery) => return delivery,
            Err(RecvTimeoutError::Disconnected) => return Err(failed("the capture was lost")),
            Err(RecvTimeoutError::Timeout) => {}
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

/// `latest`: the user's last capture, from the history; an agent's are left out.
pub fn latest(app: &AppHandle) -> Result<Value, Failure> {
    if settings::get(app).history_days == 0 {
        return Err((
            Code::NotFound,
            "history is off: KeenShot keeps no capture".into(),
        ));
    }
    let (id, path, name) = history::latest(app).ok_or((
        Code::NotFound,
        "no capture of the user in the history".to_string(),
    ))?;
    let (width, height) = image::image_dimensions(&path).map_err(failed)?;
    Ok(json!({ "capture": id, "path": path, "width": width, "height": height, "name": name }))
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
    let image = match (read.x, read.y, read.width, read.height) {
        (None, None, None, None) => image,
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
            image::imageops::crop_imm(&image, x, y, width, height).to_image()
        }
        _ => return Err(invalid("an area needs x, y, width and height")),
    };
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
