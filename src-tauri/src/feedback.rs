//! Feedback for an agent: the numbered notes of an editor (`USAGE.md`), sent with the image they point at.
//! Each sending writes `<app_data>/feedback/<id>/`: `annotated.png`, `original.png` (the image, its added pictures
//! and its masks, nothing else), `feedback.json` and `feedback.md`, and copies the Markdown for the agent. The text
//! under each note is read on the masked image, so nothing blurred, pixelated or blacked out leaves. The editor's
//! project goes apart, in `feedback-projects/<id>.keenshot`: its image is not masked, and the agent never sees it.
//!
//! An agent reads the feedback (`list`), answers each note by its number (`reply`), and may wait for the next sending
//! (`wait`): while one waits, the editor's button sends to it instead of copying. A reply reaches an editor open on
//! that feedback at once (`feedback:changed`), or a message that reopens it.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use bridge::Code;
use image::{imageops, RgbaImage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::agent::{self, Failure};
use crate::{editor, history, marks, ocr, settings, shell, surfaces, text, thumbs};

const FOLDER: &str = "feedback";
const PROJECTS: &str = "feedback-projects";
const ANNOTATED: &str = "annotated.png";
const ORIGINAL: &str = "original.png";
const JSON: &str = "feedback.json";
const MARKDOWN: &str = "feedback.md";
/// A note on a point gives the line read under it, or the nearest one within this many pixels.
const NEAR: f32 = 40.0;
/// Feedback is kept as long as the history, and at least this many days.
const KEPT_DAYS: u16 = 7;
/// How long an agent waits for feedback when it does not say, and at most: under the 60 s a client may give a call.
const WAIT: u64 = 50;
const LONGEST_WAIT: u64 = 3600;
/// The longest reply an agent may leave on a note, in characters: a sentence, not a report.
const LONGEST_REPLY: usize = 1000;
/// `list` shows the images of this many feedbacks, the latest ones; the others by their paths.
const IMAGES: usize = 3;

/// Feedback files are read and written under this lock: a reply never crosses a sending.
static FILES: Mutex<()> = Mutex::new(());
/// The agents waiting for the next sending.
static WAITERS: Mutex<Vec<Waiter>> = Mutex::new(Vec::new());
/// The feedback whose reply the last message announced: its button reopens it.
static REPLIED: Mutex<Option<u64>> = Mutex::new(None);

struct Waiter {
    id: u64,
    /// Names the wait for its MCP server, which cancels it when the agent gives up the call.
    token: Option<String>,
    /// The annotated image goes too, for a model.
    images: bool,
    sender: mpsc::Sender<Result<Value, Failure>>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Open,
    Done,
}

/// Where a fix shows in an agent's capture after it, in pixels of that capture.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Area {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

/// A note as the editor sends it, in pixels of the image: an area, or a point when `width` and `height` are 0.
#[derive(Deserialize)]
pub struct Note {
    id: u64,
    x: i64,
    y: i64,
    width: u32,
    height: u32,
    text: String,
    state: State,
    reply: String,
    after: u64,
    #[serde(default)]
    after_area: Option<Area>,
}

/// A note as `feedback.json` keeps it: numbered, with the text read under it.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct Sent {
    n: usize,
    id: u64,
    x: i64,
    y: i64,
    width: u32,
    height: u32,
    text: String,
    read: String,
    state: State,
    reply: String,
    after: Option<u64>,
    /// Where the fix shows in the capture `after`; `None` when the agent did not say.
    #[serde(default)]
    after_area: Option<Area>,
}

/// `feedback.json`, the source of truth for an agent; `rev` counts the sendings of this feedback.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct Feedback {
    feedback: u64,
    rev: u32,
    created: String,
    app: String,
    title: String,
    annotated: String,
    original: String,
    width: u32,
    height: u32,
    notes: Vec<Sent>,
}

/// What the editor keeps of a sending: the feedback its next sending goes to again, and whether a waiting agent got
/// it (else it was copied).
#[derive(Serialize)]
pub struct Sending {
    feedback: u64,
    rev: u32,
    sent: bool,
}

/// What a reply changes in a note, as the editor merges it.
#[derive(Serialize)]
pub struct Change {
    id: u64,
    state: State,
    reply: String,
    after: u64,
    after_area: Option<Area>,
}

fn data(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(text)
}

fn folder_of(app: &AppHandle, id: u64) -> Result<PathBuf, String> {
    Ok(data(app)?.join(FOLDER).join(id.to_string()))
}

/// The `feedback.json` of `folder`, if it reads.
fn load(folder: &Path) -> Option<Feedback> {
    let bytes = fs::read(folder.join(JSON)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Writes `feedback.json` and `feedback.md` of `folder`; returns the Markdown.
fn save(app: &AppHandle, folder: &Path, feedback: &Feedback) -> Result<String, String> {
    crate::write_whole(
        &folder.join(JSON),
        &serde_json::to_vec_pretty(feedback).map_err(text)?,
    )?;
    let markdown = markdown(feedback, folder, settings::get(app).french());
    crate::write_whole(&folder.join(MARKDOWN), markdown.as_bytes())?;
    Ok(markdown)
}

fn failed(error: impl ToString) -> Failure {
    (Code::Failed, error.to_string())
}

fn invalid(why: impl Into<String>) -> Failure {
    (Code::Invalid, why.into())
}

/// Sends editor `label`'s notes: writes the feedback folder `feedback` (a new one when 0), keeps the project apart,
/// and copies the Markdown for the agent. `original` is the image with its pictures and masks only.
pub fn send(
    app: &AppHandle,
    label: &str,
    annotated: RgbaImage,
    original: RgbaImage,
    notes: Vec<Note>,
    project: &[u8],
    feedback: u64,
) -> Result<Sending, String> {
    if notes.is_empty() {
        return Err("there is no note to send".into());
    }
    if annotated.dimensions() != original.dimensions() {
        return Err("the two images differ in size".into());
    }
    let (app_name, title) = editor::source(label)?;
    let settings = settings::get(app);
    let id = match feedback {
        0 => history::now_id(),
        id => id,
    };
    let folder = folder_of(app, id)?;
    let files = FILES.lock().unwrap();
    let rev = load(&folder).map_or(1, |previous| previous.rev + 1);
    thumbs::write(app, &annotated, &folder.join(ANNOTATED))?;
    thumbs::write(app, &original, &folder.join(ORIGINAL))?;
    let read = under(&original, &notes, settings.text_language.as_deref());
    let sent = Feedback {
        feedback: id,
        rev,
        created: now(),
        app: app_name,
        title,
        annotated: ANNOTATED.into(),
        original: ORIGINAL.into(),
        width: original.width(),
        height: original.height(),
        notes: notes
            .into_iter()
            .zip(read)
            .enumerate()
            .map(|(index, (note, read))| Sent {
                n: index + 1,
                id: note.id,
                x: note.x,
                y: note.y,
                width: note.width,
                height: note.height,
                text: note.text,
                read,
                state: note.state,
                reply: note.reply,
                after: (note.after != 0).then_some(note.after),
                after_area: note.after_area.filter(|_| note.after != 0),
            })
            .collect(),
    };
    let markdown = save(app, &folder, &sent)?;
    keep_project(app, id, project)?;
    drop(files);
    editor::link(label, id);
    // Agents that wait get the open notes; with none, the text to paste is copied.
    let waiters = std::mem::take(&mut *WAITERS.lock().unwrap());
    let given = waiters
        .iter()
        .filter(|waiter| {
            let entry = entry(app, &folder, &sent, Filter::Open, waiter.images);
            waiter.sender.send(entry).is_ok()
        })
        .count();
    if !waiters.is_empty() {
        waiting_changed(app);
    }
    if given == 0 {
        shell::copy_text(&markdown)?;
    }
    crate::commands::trace(format_args!(
        "editor_feedback {label} {id} rev {rev}, {} notes, to {given} agents",
        sent.notes.len()
    ));
    Ok(Sending {
        feedback: id,
        rev,
        sent: given > 0,
    })
}

/// Which notes an agent asks for.
#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Filter {
    #[default]
    Open,
    Done,
    All,
}

impl Filter {
    fn keeps(self, state: State) -> bool {
        match self {
            Filter::Open => state == State::Open,
            Filter::Done => state == State::Done,
            Filter::All => true,
        }
    }
}

/// A feedback as an agent reads it: `feedback.json` with whole paths, the notes `filter` keeps, and the annotated
/// image for a model when `images`.
fn entry(
    app: &AppHandle,
    folder: &Path,
    feedback: &Feedback,
    filter: Filter,
    images: bool,
) -> Result<Value, Failure> {
    let mut value = serde_json::to_value(feedback).map_err(failed)?;
    value["folder"] = json!(folder);
    value["annotated"] = json!(folder.join(ANNOTATED));
    value["original"] = json!(folder.join(ORIGINAL));
    let notes: Vec<&Sent> = feedback
        .notes
        .iter()
        .filter(|note| filter.keeps(note.state))
        .collect();
    value["notes"] = json!(notes);
    if images {
        let annotated = history::decode(&folder.join(ANNOTATED)).map_err(failed)?;
        let (image, shown) = agent::for_model(app, &annotated)?;
        value["image"] = json!(image);
        value["shown"] = shown;
    }
    Ok(value)
}

/// `feedback_list`: the feedbacks with notes in the state asked (open by default), latest first, or one by its id.
pub fn list(app: &AppHandle, args: Value) -> Result<Value, Failure> {
    #[derive(Deserialize)]
    struct Listing {
        #[serde(default)]
        state: Filter,
        feedback: Option<u64>,
        #[serde(default)]
        images: bool,
    }
    let asked: Listing =
        serde_json::from_value(args).map_err(|error| invalid(error.to_string()))?;
    let root = data(app).map_err(failed)?.join(FOLDER);
    let mut ids: Vec<u64> = match asked.feedback {
        Some(id) => vec![id],
        None => fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect(),
    };
    ids.sort_unstable_by(|a, b| b.cmp(a));
    let _files = FILES.lock().unwrap();
    let mut feedbacks = Vec::new();
    for id in ids {
        let folder = root.join(id.to_string());
        let Some(feedback) = load(&folder) else {
            continue;
        };
        if asked.feedback.is_none()
            && !feedback
                .notes
                .iter()
                .any(|note| asked.state.keeps(note.state))
        {
            continue;
        }
        let images = asked.images && feedbacks.len() < IMAGES;
        feedbacks.push(entry(app, &folder, &feedback, asked.state, images)?);
    }
    if let (Some(id), true) = (asked.feedback, feedbacks.is_empty()) {
        return Err((Code::NotFound, format!("no feedback {id}")));
    }
    Ok(json!({ "feedbacks": feedbacks }))
}

/// `feedback_reply`: an agent marks note `note` (its number) of the sending `rev` done or open, with a sentence. The
/// user's text never changes. An older `rev` is refused: the notes may have been numbered again since.
pub fn reply(app: &AppHandle, args: Value) -> Result<Value, Failure> {
    #[derive(Deserialize)]
    struct Reply {
        feedback: u64,
        rev: u32,
        note: usize,
        status: State,
        reply: String,
        /// An agent's capture of the place after the fix: the user sees it beside the place before.
        after_capture: Option<u64>,
        /// Where the fix shows in that capture: the editor shows this part of it.
        after_area: Option<Area>,
    }
    let asked: Reply = serde_json::from_value(args).map_err(|error| invalid(error.to_string()))?;
    let reply = asked.reply.trim();
    if reply.is_empty() {
        return Err(invalid(
            "say in a sentence what was done, or why the note stays open",
        ));
    }
    if reply.chars().count() > LONGEST_REPLY {
        return Err(invalid(format!(
            "the reply is longer than {LONGEST_REPLY} characters"
        )));
    }
    let folder = folder_of(app, asked.feedback).map_err(failed)?;
    let files = FILES.lock().unwrap();
    let mut feedback =
        load(&folder).ok_or((Code::NotFound, format!("no feedback {}", asked.feedback)))?;
    if feedback.rev != asked.rev {
        return Err(invalid(format!(
            "the feedback was sent again (rev {}): read it again (list_feedback, or keenshot-cli feedback list)",
            feedback.rev
        )));
    }
    let note = feedback
        .notes
        .iter_mut()
        .find(|note| note.n == asked.note)
        .ok_or((
            Code::NotFound,
            format!("no note {} in feedback {}", asked.note, asked.feedback),
        ))?;
    match (asked.after_capture, asked.after_area) {
        (None, Some(_)) => return Err(invalid("after_area needs after_capture")),
        (None, None) => {}
        (Some(after), area) => {
            // Copied: the agent's files go sooner than the feedback.
            let capture = agent::folder(app)
                .map_err(failed)?
                .join(format!("{after}.png"));
            if !capture.is_file() {
                return Err((
                    Code::NotFound,
                    format!("no agent capture {after}: take one with capture_window, capture_area or capture_screen"),
                ));
            }
            if let Some(area) = area {
                let size = image::image_dimensions(&capture).map_err(failed)?;
                inside(area, size).map_err(invalid)?;
            }
            fs::copy(&capture, folder.join(after_file(after))).map_err(failed)?;
            note.after = Some(after);
            note.after_area = area;
        }
    }
    note.state = asked.status;
    note.reply = reply.to_string();
    save(app, &folder, &feedback).map_err(failed)?;
    drop(files);
    crate::commands::trace(format_args!(
        "feedback_reply {} rev {} note {}",
        asked.feedback, asked.rev, asked.note
    ));
    replied(app, &feedback);
    Ok(
        json!({ "feedback": asked.feedback, "rev": asked.rev, "note": asked.note, "status": asked.status }),
    )
}

/// Whether `area` is a part of a capture of `size`, in its pixels.
fn inside(area: Area, (width, height): (u32, u32)) -> Result<(), String> {
    let fits = |at: u32, length: u32, most: u32| {
        length > 0 && at.checked_add(length).is_some_and(|end| end <= most)
    };
    match fits(area.x, area.width, width) && fits(area.y, area.height, height) {
        true => Ok(()),
        false => Err(format!(
            "after_area is not inside the capture, {width} x {height} px: give it in pixels of the full-size capture"
        )),
    }
}

/// The copy of agent capture `after` in a feedback folder. Named by the capture, not by the note's number: a note
/// keeps it when sending again numbers the notes anew.
fn after_file(after: u64) -> String {
    format!("after-{after}.png")
}

/// The PNG of capture `after` that an agent joined to a note of feedback `id`, for the editor.
pub fn after_image(app: &AppHandle, id: u64, after: u64) -> Result<Vec<u8>, String> {
    fs::read(folder_of(app, id)?.join(after_file(after))).map_err(text)
}

fn changes(feedback: &Feedback) -> Vec<Change> {
    feedback
        .notes
        .iter()
        .map(|note| Change {
            id: note.id,
            state: note.state,
            reply: note.reply.clone(),
            after: note.after.unwrap_or(0),
            after_area: note.after_area,
        })
        .collect()
}

/// An agent answered: the editors open on this feedback show it, or else a message offers to reopen it.
fn replied(app: &AppHandle, feedback: &Feedback) {
    let labels = editor::on_feedback(feedback.feedback);
    if labels.is_empty() {
        *REPLIED.lock().unwrap() = Some(feedback.feedback);
        surfaces::toast(app, "agentReplied");
        return;
    }
    let payload = json!({ "feedback": feedback.feedback, "notes": changes(feedback) });
    for label in labels {
        if let Err(error) = app.emit_to(&label, "feedback:changed", &payload) {
            eprintln!("feedback {label}: {error}");
        }
    }
}

/// The message's button: the feedback last answered opens in an editor, from the project kept with it.
pub fn reopen(app: &AppHandle) -> Result<(), String> {
    let id = REPLIED.lock().unwrap().ok_or("no feedback was answered")?;
    let file = data(app)?
        .join(PROJECTS)
        .join(format!("{id}.{}", editor::PROJECT));
    if !file.is_file() {
        return Err(format!("feedback {id} is no longer kept"));
    }
    let app = app.clone();
    // Windows deadlocks when a window is created from an event handler: build it on another thread.
    std::thread::spawn(move || {
        if let Err(error) = editor::open_path(&app, file) {
            eprintln!("feedback {id}: {error}");
        }
    });
    Ok(())
}

/// What the agent and the user changed in feedback `id`'s notes since it was sent, for an editor that opens it;
/// none once the feedback is no longer kept. Editor `label` hears of the next replies.
pub fn state(app: &AppHandle, label: &str, id: u64) -> Result<Option<Vec<Change>>, String> {
    let folder = folder_of(app, id)?;
    let feedback = {
        let _files = FILES.lock().unwrap();
        load(&folder)
    };
    let Some(feedback) = feedback else {
        return Ok(None);
    };
    editor::link(label, id);
    Ok(Some(changes(&feedback)))
}

/// The user marked note `note` (its id) of feedback `id` done or open again: the files say so too, for the agent.
/// A note added since the sending is not in them yet.
pub fn mark(app: &AppHandle, id: u64, note: u64, state: State) -> Result<(), String> {
    let folder = folder_of(app, id)?;
    let _files = FILES.lock().unwrap();
    let mut feedback = load(&folder).ok_or("this feedback is no longer kept")?;
    if let Some(sent) = feedback.notes.iter_mut().find(|sent| sent.id == note) {
        sent.state = state;
        save(app, &folder, &feedback)?;
    }
    Ok(())
}

/// How many agents wait for feedback.
pub fn waiting() -> usize {
    WAITERS.lock().unwrap().len()
}

/// The editors switch their button between Copy and Send.
fn waiting_changed(app: &AppHandle) {
    if let Err(error) = app.emit("agents:waiting", waiting()) {
        eprintln!("agents waiting: {error}");
    }
}

/// `feedback_wait`: waits for the user's next sending, at most `timeout_seconds`, and answers with its open notes.
/// Ends as soon as the caller hangs up (`gone`) or its MCP server cancels it (`cancel`).
pub fn wait(app: &AppHandle, args: Value, gone: crate::pipe::Gone) -> Result<Value, Failure> {
    #[derive(Deserialize)]
    struct Waiting {
        timeout_seconds: Option<u64>,
        token: Option<String>,
        #[serde(default)]
        images: bool,
    }
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let asked: Waiting =
        serde_json::from_value(args).map_err(|error| invalid(error.to_string()))?;
    let seconds = asked.timeout_seconds.unwrap_or(WAIT);
    if !(1..=LONGEST_WAIT).contains(&seconds) {
        return Err(invalid(format!(
            "timeout_seconds goes from 1 to {LONGEST_WAIT}"
        )));
    }
    let (sender, inbox) = mpsc::channel();
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    WAITERS.lock().unwrap().push(Waiter {
        id,
        token: asked.token,
        images: asked.images,
        sender,
    });
    waiting_changed(app);
    let end = Instant::now() + Duration::from_secs(seconds);
    let outcome = loop {
        match inbox.recv_timeout(Duration::from_millis(250)) {
            // Whoever answered took the waiter out.
            Ok(answer) => return answer,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break Err((Code::Cancelled, "the wait was cancelled".into()))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if gone() {
            break Err((Code::Cancelled, "the caller left".into()));
        }
        if Instant::now() >= end {
            break Err((
                Code::Timeout,
                format!("no feedback was sent within {seconds} s: wait again"),
            ));
        }
    };
    let removed = {
        let mut waiters = WAITERS.lock().unwrap();
        let before = waiters.len();
        waiters.retain(|waiter| waiter.id != id);
        waiters.len() != before
    };
    if removed {
        waiting_changed(app);
    }
    // A sending that took the waiter just before it left still counts.
    inbox.try_recv().unwrap_or(outcome)
}

/// `feedback_cancel`: the agent gave up the wait named `token`.
pub fn cancel(app: &AppHandle, args: Value) -> Result<Value, Failure> {
    let token = args["token"]
        .as_str()
        .ok_or_else(|| invalid("token is missing"))?;
    let cancelled: Vec<Waiter> = {
        let mut waiters = WAITERS.lock().unwrap();
        let (cancelled, kept) = std::mem::take(&mut *waiters)
            .into_iter()
            .partition(|waiter| waiter.token.as_deref() == Some(token));
        *waiters = kept;
        cancelled
    };
    for waiter in &cancelled {
        let _ = waiter.sender.send(Err((
            Code::Cancelled,
            "the agent cancelled its wait".into(),
        )));
    }
    if !cancelled.is_empty() {
        waiting_changed(app);
    }
    Ok(json!({}))
}

/// The editor's project, out of the folder the agent reads, naming its feedback: what reopens this feedback later.
fn keep_project(app: &AppHandle, id: u64, project: &[u8]) -> Result<(), String> {
    let mut project: serde_json::Value = serde_json::from_slice(project).map_err(text)?;
    let fields = project
        .as_object_mut()
        .ok_or("the project is not a KeenShot project")?;
    fields.insert("feedback".into(), id.into());
    let file = data(app)?
        .join(PROJECTS)
        .join(format!("{id}.{}", editor::PROJECT));
    crate::write_whole(&file, &serde_json::to_vec(&project).map_err(text)?)
}

/// The text under each note, read on `image`: an area's lines, or the line at a point. Empty where nothing reads,
/// or when Windows has no OCR language.
fn under(image: &RgbaImage, notes: &[Note], language: Option<&str>) -> Vec<String> {
    fn failed<T: Default>(error: String) -> T {
        eprintln!("feedback text: {error}");
        T::default()
    }
    // Read once, for every note on a point.
    let mut whole: Option<Vec<ocr::Line>> = None;
    notes
        .iter()
        .map(|note| {
            if note.width == 0 && note.height == 0 {
                let lines =
                    whole.get_or_insert_with(|| ocr::read(image, language).unwrap_or_else(failed));
                return line_at(lines, note.x as f32, note.y as f32).unwrap_or_default();
            }
            let clip = |at: i64, length: u32, most: u32| {
                (
                    at.clamp(0, most as i64) as u32,
                    at.saturating_add(length as i64).clamp(0, most as i64) as u32,
                )
            };
            let (left, right) = clip(note.x, note.width, image.width());
            let (top, bottom) = clip(note.y, note.height, image.height());
            if right <= left || bottom <= top {
                return String::new();
            }
            let area = imageops::crop_imm(image, left, top, right - left, bottom - top).to_image();
            ocr::lines(&area, language)
                .map(|lines| lines.join(" "))
                .unwrap_or_else(failed)
        })
        .collect()
}

/// The line one of whose words holds the point, or else the nearest one within `NEAR` pixels, cut to the words
/// beside that word. Windows may join into one line text that only lies at the same height, such as a large digit
/// of another window left of a list: a word off the height of the one at the point, or further from its neighbour
/// than twice the line's usual word height, ends the run.
fn line_at(lines: &[ocr::Line], x: f32, y: f32) -> Option<String> {
    let distance = |&[left, top, width, height]: &[f32; 4]| {
        let dx = (left - x).max(x - left - width).max(0.0);
        let dy = (top - y).max(y - top - height).max(0.0);
        dx.hypot(dy)
    };
    let (_, line, at) = lines
        .iter()
        .filter_map(|line| {
            let (at, nearest) = line
                .words
                .iter()
                .map(distance)
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))?;
            (nearest <= NEAR).then_some((nearest, line, at))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let mut heights: Vec<f32> = line.words.iter().map(|word| word[3]).collect();
    heights.sort_by(f32::total_cmp);
    let height = heights[heights.len() / 2];
    let middle = |word: &[f32; 4]| word[1] + word[3] / 2.0;
    let level = middle(&line.words[at]);
    let beside = |a: usize, b: usize| {
        let ([ax, _, aw, _], [bx, _, bw, _]) = (line.words[a], line.words[b]);
        let gap = (bx - ax - aw).max(ax - bx - bw);
        (middle(&line.words[b]) - level).abs() <= height && gap <= 2.0 * height
    };
    let (mut first, mut last) = (at, at);
    while first > 0 && beside(first, first - 1) {
        first -= 1;
    }
    while last + 1 < line.words.len() && beside(last, last + 1) {
        last += 1;
    }
    Some(match first == 0 && last + 1 == line.words.len() {
        true => line.text.clone(),
        false => line.texts[first..=last].join(" "),
    })
}

/// The time now in UTC, as `2026-12-09T10:12:00Z`.
fn now() -> String {
    // SAFETY: no argument, no pointer: returns the system time by value.
    let time = unsafe { windows::Win32::System::SystemInformation::GetSystemTime() };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond
    )
}

/// The feedback as the agent reads it, in the interface's language: where the images are, where they come from,
/// one entry per note, and what to answer. `feedback.md`, and what is copied.
fn markdown(sent: &Feedback, folder: &Path, french: bool) -> String {
    let say = |key: &str| {
        let key = format!("feedback.{key}");
        marks::interface(&key, french).unwrap_or(key)
    };
    let fill = |key: &str, values: &[(&str, &dyn std::fmt::Display)]| {
        values.iter().fold(say(key), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), &value.to_string())
        })
    };
    let (id, rev) = (&sent.feedback, &sent.rev);
    let mut out = format!("# {}\n\n", fill("heading", &[("id", id), ("rev", rev)]));
    for (key, name) in [("annotated", &sent.annotated), ("original", &sent.original)] {
        out += &format!("- {} {}\n", say(key), folder.join(name).display());
    }
    let source: Vec<&str> = [sent.app.as_str(), sent.title.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    if !source.is_empty() {
        out += &format!("- {} {}\n", say("source"), source.join(", "));
    }
    out += &format!(
        "- {}\n\n## {}\n\n",
        fill("size", &[("width", &sent.width), ("height", &sent.height)]),
        say("notes")
    );
    for note in &sent.notes {
        let place = match (note.width, note.height) {
            (0, 0) => fill("point", &[("x", &note.x), ("y", &note.y)]),
            _ => fill(
                "area",
                &[
                    ("x", &note.x),
                    ("y", &note.y),
                    ("width", &note.width),
                    ("height", &note.height),
                ],
            ),
        };
        let text = note.text.replace('\n', "\n   ");
        out += &format!("{}. {place} {text}\n", note.n);
        if !note.read.is_empty() {
            out += &format!("   {} {}\n", say("read"), note.read);
        }
        if note.state == State::Done {
            out += &format!("   {}\n", say("done"));
        }
        if !note.reply.is_empty() {
            out += &format!("   {} {}\n", say("reply"), note.reply.replace('\n', " "));
        }
        if let Some(after) = note.after {
            let file = folder.join(after_file(after));
            out += &format!("   {} {}\n", say("after"), file.display());
            if let Some(Area {
                x,
                y,
                width,
                height,
            }) = note.after_area
            {
                let area = [("x", x), ("y", y), ("width", width), ("height", height)];
                let area: Vec<(&str, &dyn std::fmt::Display)> = area
                    .iter()
                    .map(|(name, value)| (*name, value as &dyn std::fmt::Display))
                    .collect();
                out += &format!("   {}\n", fill("afterArea", &area));
            }
        }
    }
    out + &format!("\n{}\n", fill("ask", &[("id", id), ("rev", rev)]))
}

/// Drops the feedback older than the history keeps, and than `KEPT_DAYS`: at launch.
pub fn prune(app: &AppHandle) {
    let Ok(data) = data(app) else {
        return;
    };
    let days = settings::get(app).history_days.max(KEPT_DAYS) as u64;
    let Some(oldest) = SystemTime::now().checked_sub(Duration::from_secs(days * 24 * 60 * 60))
    else {
        return;
    };
    for folder in [FOLDER, PROJECTS] {
        for entry in fs::read_dir(data.join(folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            // A feedback folder is as old as its last sending.
            let changed = fs::metadata(path.join(JSON))
                .or_else(|_| entry.metadata())
                .and_then(|meta| meta.modified());
            if changed.is_ok_and(|time| time < oldest) {
                remove(&path);
            }
        }
    }
}

/// Removes every feedback, with the history.
pub fn clear(app: &AppHandle) {
    if let Ok(data) = data(app) {
        for folder in [FOLDER, PROJECTS] {
            remove(&data.join(folder));
        }
    }
}

fn remove(path: &Path) {
    let removed = match path.is_dir() {
        true => fs::remove_dir_all(path),
        false => fs::remove_file(path),
    };
    if let Err(error) = removed.or_else(|error| match error.kind() {
        ErrorKind::NotFound => Ok(()),
        _ => Err(error),
    }) {
        eprintln!("feedback {}: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, words: &[[f32; 4]]) -> ocr::Line {
        ocr::Line {
            text: text.into(),
            words: words.to_vec(),
            texts: text.split_whitespace().map(String::from).collect(),
        }
    }

    #[test]
    fn a_point_gives_the_line_of_its_word_or_the_nearest_one() {
        let lines = [
            line(
                "Save the order",
                &[
                    [10.0, 10.0, 40.0, 12.0],
                    [56.0, 10.0, 20.0, 12.0],
                    [80.0, 10.0, 30.0, 12.0],
                ],
            ),
            line("Cancel", &[[10.0, 60.0, 50.0, 12.0]]),
        ];
        let at = |x, y| line_at(&lines, x, y);
        assert_eq!(at(90.0, 15.0).as_deref(), Some("Save the order"));
        assert_eq!(at(30.0, 45.0).as_deref(), Some("Cancel"), "nearer below");
        assert_eq!(
            at(30.0, 35.0).as_deref(),
            Some("Save the order"),
            "nearer above"
        );
        assert_eq!(at(300.0, 15.0), None, "too far");
        assert_eq!(line_at(&[], 0.0, 0.0), None);
    }

    #[test]
    fn a_point_leaves_out_what_windows_joined_to_its_line() {
        // A tall digit of another window, far left and higher, read on the line of a list item.
        let joined = line(
            "0 - Bread",
            &[
                [0.0, 120.0, 20.0, 110.0],
                [60.0, 255.0, 10.0, 3.0],
                [84.0, 248.0, 48.0, 18.0],
            ],
        );
        assert_eq!(line_at(&[joined], 100.0, 257.0).as_deref(), Some("- Bread"));
        // A wide gap ends the run too.
        let apart = line(
            "Bread Total",
            &[[10.0, 10.0, 50.0, 12.0], [400.0, 10.0, 50.0, 12.0]],
        );
        assert_eq!(line_at(&[apart], 20.0, 15.0).as_deref(), Some("Bread"));
    }

    fn sent() -> Feedback {
        let note = |n, width, height, text: &str, read: &str| Sent {
            n,
            id: n as u64 + 6,
            x: 412,
            y: 230,
            width,
            height,
            text: text.into(),
            read: read.into(),
            state: State::Open,
            reply: String::new(),
            after: None,
            after_area: None,
        };
        Feedback {
            feedback: 1765290000456,
            rev: 2,
            created: "2026-12-09T10:12:00Z".into(),
            app: "chrome.exe".into(),
            title: "Order - Shop".into(),
            annotated: ANNOTATED.into(),
            original: ORIGINAL.into(),
            width: 1920,
            height: 1080,
            notes: vec![
                note(1, 180, 40, "The button\nspills over", "Confirm the order"),
                Sent {
                    state: State::Done,
                    reply: "Fixed the colour".into(),
                    after: Some(1765290000999),
                    after_area: Some(Area {
                        x: 640,
                        y: 120,
                        width: 300,
                        height: 90,
                    }),
                    ..note(2, 0, 0, "Wrong colour", "")
                },
            ],
        }
    }

    #[test]
    fn the_markdown_numbers_each_note_and_says_where_it_is() {
        let folder = Path::new(r"C:\data\feedback\1765290000456");
        let text = markdown(&sent(), folder, false);
        for expected in [
            "1765290000456",
            "rev 2",
            &folder.join(ANNOTATED).display().to_string(),
            &folder.join(ORIGINAL).display().to_string(),
            "chrome.exe, Order - Shop",
            "1920 × 1080",
            "1. ",
            "412, 230",
            "180 × 40",
            "The button\n   spills over",
            "Confirm the order",
            "2. ",
            "Wrong colour",
            "Fixed the colour",
            &folder.join("after-1765290000999.png").display().to_string(),
            "(640, 120), 300 × 90",
            "reply_feedback",
        ] {
            assert!(
                text.contains(expected),
                "{expected:?} missing from:\n{text}"
            );
        }
        assert_eq!(text.matches("Confirm the order").count(), 1);
        for french in [false, true] {
            let text = markdown(&sent(), folder, french);
            assert!(!text.contains("feedback."), "a text is missing:\n{text}");
            assert!(!text.contains('{'), "a value is not filled in:\n{text}");
        }
    }

    #[test]
    fn an_area_after_the_fix_must_lie_inside_its_capture() {
        let area = |x, y, width, height| Area {
            x,
            y,
            width,
            height,
        };
        assert!(inside(area(0, 0, 800, 600), (800, 600)).is_ok());
        assert!(inside(area(700, 10, 100, 50), (800, 600)).is_ok());
        assert!(inside(area(701, 10, 100, 50), (800, 600)).is_err());
        assert!(inside(area(10, 10, 0, 50), (800, 600)).is_err());
        assert!(inside(area(u32::MAX, 0, 2, 2), (800, 600)).is_err());
    }

    #[test]
    fn feedback_json_reads_back() {
        let json = serde_json::to_string(&sent()).unwrap();
        assert!(json.contains(r#""state":"open""#) && json.contains(r#""after":null"#));
        assert_eq!(serde_json::from_str::<Feedback>(&json).unwrap(), sent());
    }

    #[test]
    fn reads_the_text_of_an_area_and_at_a_point_and_nothing_under_black() {
        let mut image = image::load_from_memory(include_bytes!("../fixtures/ocr.png"))
            .unwrap()
            .to_rgba8();
        let (width, height) = image.dimensions();
        let [x, y, w, h] = ocr::read(&image, None).unwrap()[1].words[1];
        let note = |x, y, width, height| Note {
            id: 1,
            x,
            y,
            width,
            height,
            text: String::new(),
            state: State::Open,
            reply: String::new(),
            after: 0,
            after_area: None,
        };
        let notes = [
            note(0, 0, width, height),
            note((x + w / 2.0) as i64, (y + h / 2.0) as i64, 0, 0),
            note(-50, -50, 20, 20),
        ];
        assert_eq!(
            under(&image, &notes, None),
            [
                "Capture the text of any screen 2026",
                "of any screen 2026",
                ""
            ]
        );
        // Blacked out, as a mask leaves it: nothing is read back.
        imageops::replace(
            &mut image,
            &RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 255])),
            0,
            0,
        );
        assert_eq!(under(&image, &notes, None), ["", "", ""]);
    }
}
