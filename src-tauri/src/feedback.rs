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
use tauri::{AppHandle, Emitter};

use crate::agent::{self, failed, fits, invalid, invalid_args, Failure};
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
    /// When it started waiting, in ms since 1970: a sending clicked before then is not for it.
    since: u64,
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

/// What the editor keeps of a sending: the feedback its next sending goes to again, and how many waiting agents got
/// it (none: it was copied).
#[derive(Serialize)]
pub struct Sending {
    feedback: u64,
    rev: u32,
    sent: bool,
    agents: usize,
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
    crate::data_dir(app)
}

fn folder_of(app: &AppHandle, id: u64) -> Result<PathBuf, String> {
    Ok(data(app)?.join(FOLDER).join(id.to_string()))
}

/// The `feedback.json` of `folder`, if it reads.
fn load(folder: &Path, days: u16) -> Option<Feedback> {
    if !kept(folder, days) {
        return None;
    }
    let bytes = fs::read(folder.join(JSON)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn next_sending(root: &Path, feedback: u64, days: u16) -> Result<(u64, u32), String> {
    if feedback != 0 {
        if let Some(previous) = load(&root.join(feedback.to_string()), days) {
            let rev = previous.rev.checked_add(1).ok_or("too many revisions")?;
            return Ok((feedback, rev));
        }
    }
    // Never restart numbering under an expired, deleted or unreadable identity.
    loop {
        let id = history::now_id();
        if id != feedback && !root.join(id.to_string()).try_exists().map_err(text)? {
            return Ok((id, 1));
        }
    }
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

/// Sends editor `label`'s notes: writes the feedback folder `feedback` (a new one when 0), keeps the project apart,
/// and gives it to the agents that were waiting when the user clicked Send (`clicked`, in ms since 1970), or else
/// copies the Markdown for the agent. `original` is the image with its pictures and masks only.
#[allow(clippy::too_many_arguments)]
pub fn send(
    app: &AppHandle,
    label: &str,
    annotated: RgbaImage,
    original: RgbaImage,
    notes: Vec<Note>,
    project: &[u8],
    feedback: u64,
    clicked: Option<u64>,
) -> Result<Sending, String> {
    if notes.is_empty() {
        return Err("there is no note to send".into());
    }
    if annotated.dimensions() != original.dimensions() {
        return Err("the two images differ in size".into());
    }
    let (app_name, title) = editor::source(label)?;
    let settings = settings::get(app);
    let files = FILES.lock().unwrap();
    let (id, rev) = next_sending(&data(app)?.join(FOLDER), feedback, settings.history_days)?;
    let folder = folder_of(app, id)?;
    thumbs::write(app, &annotated, &folder.join(ANNOTATED))?;
    thumbs::write(app, &original, &folder.join(ORIGINAL))?;
    let read = under(&original, &notes, settings.text_language.as_deref());
    let mut sent = Feedback {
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
    let linked = linked_project(&mut sent, project)?;
    let markdown = save(app, &folder, &sent)?;
    let file = data(app)?
        .join(PROJECTS)
        .join(format!("{id}.{}", editor::PROJECT));
    crate::write_whole(&file, &linked)?;
    drop(files);
    editor::link(label, id);
    // The agents sent to get the open notes; with none, the text to paste is copied.
    let given = clicked.map_or(0, |clicked| {
        deliver(app, &folder, &sent, &annotated, clicked)
    });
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
        agents: given,
    })
}

/// Gives feedback `sent` to the agents that were waiting when the user clicked (`clicked`) and still wait, if agents
/// are still allowed; returns how many got it. One that started waiting after the click, while the project was
/// encoded or the text read, gets nothing. The image a model sees is made once, from `annotated`: what cannot be made
/// reaches no agent, and the sending is copied instead.
fn deliver(
    app: &AppHandle,
    folder: &Path,
    sent: &Feedback,
    annotated: &RgbaImage,
    clicked: u64,
) -> usize {
    let sent_to = |waiter: &Waiter| waiter.since <= clicked;
    let (any, images) = {
        let waiters = WAITERS.lock().unwrap();
        let mut to = waiters.iter().filter(|waiter| sent_to(waiter)).peekable();
        (to.peek().is_some(), to.any(|waiter| waiter.images))
    };
    if !any {
        return 0;
    }
    let made = entry(folder, sent, Filter::Open, None).and_then(|plain| {
        let shown = match images {
            true => Some(entry(
                folder,
                sent,
                Filter::Open,
                Some(agent::for_model(app, annotated)?),
            )?),
            false => None,
        };
        Ok((plain, shown))
    });
    let (plain, shown) = match made {
        Ok(made) => made,
        Err((_, error)) => {
            eprintln!("feedback for agents: {error}");
            return 0;
        }
    };
    let taken: Vec<Waiter> = {
        let mut waiters = WAITERS.lock().unwrap();
        // Agents turned off since the click get nothing: `revoke` ended their waits, or ends them next.
        if !settings::get(app).agents {
            return 0;
        }
        let (taken, kept) = std::mem::take(&mut *waiters)
            .into_iter()
            .partition(|waiter| sent_to(waiter));
        *waiters = kept;
        taken
    };
    let given = taken
        .iter()
        .filter(|waiter| {
            let entry = match (&shown, waiter.images) {
                (Some(shown), true) => shown.clone(),
                _ => plain.clone(),
            };
            waiter.sender.send(Ok(entry)).is_ok()
        })
        .count();
    if !taken.is_empty() {
        waiting_changed(app);
    }
    given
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

/// A feedback as an agent reads it: `feedback.json` with whole paths, the notes `filter` keeps, and `preview`, the
/// annotated image as a model sees it, when given.
fn entry(
    folder: &Path,
    feedback: &Feedback,
    filter: Filter,
    preview: Option<(String, Value)>,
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
    if let Some((image, shown)) = preview {
        value["image"] = json!(image);
        value["shown"] = shown;
    }
    Ok(value)
}

/// `feedback_list`: the feedbacks with notes in the state asked (open by default), the one sent last first, or one by
/// its id.
pub fn list(app: &AppHandle, args: Value) -> Result<Value, Failure> {
    #[derive(Deserialize)]
    struct Listing {
        #[serde(default)]
        state: Filter,
        feedback: Option<u64>,
        #[serde(default)]
        images: bool,
    }
    let asked: Listing = serde_json::from_value(args).map_err(invalid_args)?;
    // What the retention no longer keeps is not listed.
    prune(app);
    let root = data(app).map_err(failed)?.join(FOLDER);
    let ids: Vec<u64> = match asked.feedback {
        Some(id) => vec![id],
        None => fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect(),
    };
    let _files = FILES.lock().unwrap();
    let days = settings::get(app).history_days;
    let mut found: Vec<(PathBuf, Feedback)> = ids
        .into_iter()
        .filter_map(|id| {
            let folder = root.join(id.to_string());
            let feedback = load(&folder, days)?;
            let kept = asked.feedback.is_some()
                || feedback
                    .notes
                    .iter()
                    .any(|note| asked.state.keeps(note.state));
            kept.then_some((folder, feedback))
        })
        .collect();
    // A feedback sent again keeps its id: its last sending (`created`, rewritten each time) puts it first.
    found
        .sort_unstable_by(|(_, a), (_, b)| (&b.created, b.feedback).cmp(&(&a.created, a.feedback)));
    let mut feedbacks = Vec::new();
    for (folder, feedback) in found {
        let preview = match asked.images && feedbacks.len() < IMAGES {
            true => {
                let annotated = history::decode(&folder.join(ANNOTATED)).map_err(failed)?;
                Some(agent::for_model(app, &annotated)?)
            }
            false => None,
        };
        feedbacks.push(entry(&folder, &feedback, asked.state, preview)?);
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
    let asked: Reply = serde_json::from_value(args).map_err(invalid_args)?;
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
    // A sending holds the files while it reads its notes: long enough for the user to turn agents off.
    agent::still_allowed(app)?;
    let days = settings::get(app).history_days;
    let mut feedback =
        load(&folder, days).ok_or((Code::NotFound, format!("no feedback {}", asked.feedback)))?;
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
            if !available(&capture, after, days) {
                return Err((
                    Code::NotFound,
                    format!("no agent capture {after}: take one with capture_window, capture_area or capture_screen"),
                ));
            }
            if let Some(area) = area {
                let size = image::image_dimensions(&capture).map_err(failed)?;
                inside(area, size).map_err(invalid)?;
            }
            crate::copy_whole(&capture, &folder.join(after_file(after))).map_err(failed)?;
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

/// With history off, agent captures last until exit.
fn available(capture: &Path, id: u64, days: u16) -> bool {
    (days == 0 || !history::expired_now(id, days)) && capture.is_file()
}

/// Whether `area` is a part of a capture of `size`, in its pixels.
fn inside(area: Area, (width, height): (u32, u32)) -> Result<(), String> {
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
    let folder = folder_of(app, id)?;
    if !kept(&folder, settings::get(app).history_days) {
        return Err("this feedback is no longer kept".into());
    }
    fs::read(folder.join(after_file(after))).map_err(text)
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
    if !kept(&folder_of(app, id)?, settings::get(app).history_days) || !file.is_file() {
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
        load(&folder, settings::get(app).history_days)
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
    let mut feedback =
        load(&folder, settings::get(app).history_days).ok_or("this feedback is no longer kept")?;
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
    let asked: Waiting = serde_json::from_value(args).map_err(invalid_args)?;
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
        since: SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64),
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
    end_waits(
        app,
        |waiter| waiter.token.as_deref() == Some(token),
        (Code::Cancelled, "the agent cancelled its wait"),
    );
    Ok(json!({}))
}

/// Why what an agent had under way ended when agents were turned off.
pub const REVOKED: &str = "AI agents were turned off in KeenShot";

/// Agents were turned off: every wait ends, and the next sending goes to none.
pub fn revoke(app: &AppHandle) {
    end_waits(app, |_| true, (Code::Disabled, REVOKED));
}

/// Ends the waits that `which` names, each told `why`.
fn end_waits(app: &AppHandle, which: impl Fn(&Waiter) -> bool, (code, why): (Code, &str)) {
    let ended: Vec<Waiter> = {
        let mut waiters = WAITERS.lock().unwrap();
        let (ended, kept) = std::mem::take(&mut *waiters).into_iter().partition(which);
        *waiters = kept;
        ended
    };
    for waiter in &ended {
        let _ = waiter.sender.send(Err((code, why.into())));
    }
    if !ended.is_empty() {
        waiting_changed(app);
    }
}

/// The editor's project, out of the folder the agent reads, naming its feedback: what reopens this feedback later.
fn linked_project(sent: &mut Feedback, project: &[u8]) -> Result<Vec<u8>, String> {
    let mut project: serde_json::Value = serde_json::from_slice(project).map_err(text)?;
    let fields = project
        .as_object_mut()
        .ok_or("the project is not a KeenShot project")?;
    fields.insert("feedback".into(), sent.feedback.into());
    // Comparison images belong to one feedback folder and never follow a new identity.
    if sent.rev == 1 {
        for note in &mut sent.notes {
            note.after = None;
            note.after_area = None;
        }
        if let Some(items) = fields.get_mut("items").and_then(Value::as_array_mut) {
            for item in items.iter_mut().filter(|item| item["kind"] == "note") {
                item["after"] = 0.into();
                item["afterArea"] = Value::Null;
            }
        }
    }
    serde_json::to_vec(&project).map_err(text)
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
                return line_at(lines, note.x as f32, note.y as f32)
                    .unwrap_or_default()
                    .to_string();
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

/// The line one of whose words holds the point, or else the nearest one within `NEAR` pixels.
fn line_at(lines: &[ocr::Line], x: f32, y: f32) -> Option<&str> {
    let distance = |&[left, top, width, height]: &[f32; 4]| {
        let dx = (left - x).max(x - left - width).max(0.0);
        let dy = (top - y).max(y - top - height).max(0.0);
        dx.hypot(dy)
    };
    lines
        .iter()
        .filter_map(|line| {
            let nearest = line.words.iter().map(distance).min_by(f32::total_cmp)?;
            (nearest <= NEAR).then_some((nearest, line.text.as_str()))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, text)| text)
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

/// Drops the feedback older than the history keeps, and than `KEPT_DAYS`: at launch, when the retention gets shorter
/// and before a listing.
pub fn prune(app: &AppHandle) {
    let Ok(data) = data(app) else {
        return;
    };
    let _files = FILES.lock().unwrap();
    prune_in(&data, cutoff(settings::get(app).history_days));
}

fn cutoff(days: u16) -> SystemTime {
    let days = days.max(KEPT_DAYS) as u64;
    SystemTime::now()
        .checked_sub(Duration::from_secs(days * 86400))
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

fn kept(folder: &Path, days: u16) -> bool {
    fs::metadata(folder.join(JSON))
        .and_then(|meta| meta.modified())
        .is_ok_and(|modified| modified >= cutoff(days))
}

/// The part of `prune` that reads only `data`: drops what changed last before `oldest`.
fn prune_in(data: &Path, oldest: SystemTime) {
    for folder in [FOLDER, PROJECTS] {
        for entry in fs::read_dir(data.join(folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            // A feedback folder is as old as its last sending, and the project `<id>.keenshot` as its feedback.
            let json = match folder {
                PROJECTS => path
                    .file_stem()
                    .map(|id| data.join(FOLDER).join(id).join(JSON)),
                _ => Some(path.join(JSON)),
            };
            let changed = json
                .map_or(Err(ErrorKind::NotFound.into()), fs::metadata)
                .or_else(|_| entry.metadata())
                .and_then(|meta| meta.modified());
            if changed.is_ok_and(|time| time < oldest) {
                if let Err(error) = remove(&path) {
                    eprintln!("{error}");
                }
            }
        }
    }
}

/// Removes every feedback, with the history.
pub fn clear(app: &AppHandle) -> Result<(), String> {
    clear_in(&data(app)?)
}

fn clear_in(data: &Path) -> Result<(), String> {
    let _files = FILES.lock().unwrap();
    let (feedback, projects) = (remove(&data.join(FOLDER)), remove(&data.join(PROJECTS)));
    feedback.and(projects)
}

fn remove(path: &Path) -> Result<(), String> {
    let removed = match path.is_dir() {
        true => fs::remove_dir_all(path),
        false => fs::remove_file(path),
    };
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(format!("feedback {}: {error}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tour_expired_or_deleted_feedback_rejects_delayed_reply() {
        let root = std::env::temp_dir().join(format!("resend-{}", std::process::id()));
        let mut first = sent();
        first.rev = 1;
        let folder = root.join(first.feedback.to_string());
        fs::create_dir_all(&folder).unwrap();
        let json = folder.join(JSON);
        fs::write(&json, serde_json::to_vec(&first).unwrap()).unwrap();
        assert_eq!(
            next_sending(&root, first.feedback, 1).unwrap(),
            (first.feedback, 2)
        );
        fs::File::options()
            .write(true)
            .open(&json)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(8 * 86400))
            .unwrap();
        let mut reordered = sent();
        reordered.notes.swap(0, 1);
        for (i, note) in reordered.notes.iter_mut().enumerate() {
            note.n = i + 1;
        }
        (reordered.feedback, reordered.rev) = next_sending(&root, first.feedback, 1).unwrap();
        let new_folder = root.join(reordered.feedback.to_string());
        fs::create_dir_all(&new_folder).unwrap();
        fs::write(
            new_folder.join(JSON),
            serde_json::to_vec(&reordered).unwrap(),
        )
        .unwrap();
        let stale = load(&folder, 1).is_some_and(|current| current.rev == first.rev);
        assert_ne!(load(&new_folder, 1).unwrap().notes[0].id, first.notes[0].id);
        fs::remove_file(json).unwrap();
        let deleted = next_sending(&root, first.feedback, 1).unwrap();
        fs::remove_dir_all(root).unwrap();
        assert!(!stale, "old revision still addresses note 1");
        assert_ne!(deleted, (first.feedback, first.rev));
    }

    #[test]
    fn files_clear_waits_for_notes_and_private_project() {
        let data = std::env::temp_dir().join(format!("clear-notes-{}", std::process::id()));
        fs::create_dir(&data).unwrap();
        let folder = data.join(FOLDER).join("1");
        let project = data.join(PROJECTS).join("1.keenshot");
        let (ready, start) = mpsc::channel();
        let (done, cleared) = mpsc::channel();
        std::thread::scope(|scope| {
            let files = FILES.lock().unwrap();
            crate::write_whole(&folder.join(ORIGINAL), b"image").unwrap();
            scope.spawn(|| {
                ready.send(()).unwrap();
                done.send(clear_in(&data)).unwrap();
            });
            start.recv().unwrap();
            // Pause where the sender reads the text while still holding FILES.
            let early = cleared.recv_timeout(Duration::from_millis(200)).ok();
            crate::write_whole(&folder.join(JSON), b"notes").unwrap();
            crate::write_whole(&project, b"private").unwrap();
            drop(files);
            early.unwrap_or_else(|| cleared.recv().unwrap()).unwrap();
        });
        assert!(
            !folder.exists() && !project.exists(),
            "feedback recreated after clear"
        );
        fs::remove_dir(data).unwrap();
    }

    #[test]
    fn files_expired_feedback_cannot_be_loaded_for_reply() {
        let folder = std::env::temp_dir().join(format!("old-note-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let json = folder.join(JSON);
        fs::write(&json, serde_json::to_vec(&sent()).unwrap()).unwrap();
        let age = SystemTime::now() - Duration::from_secs(8 * 86400);
        fs::File::options()
            .write(true)
            .open(&json)
            .unwrap()
            .set_modified(age)
            .unwrap();
        assert!(load(&folder, 30).is_some());
        assert!(
            load(&folder, 1).is_none(),
            "expired revision still readable"
        );
        assert!(load(&folder, 0).is_none());
        assert!(json.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn files_expired_agent_image_is_not_an_attachment() {
        let file = std::env::temp_dir().join(format!("old-after-{}.png", std::process::id()));
        fs::File::create_new(&file).unwrap();
        assert!(available(&file, 1, 0));
        assert!(available(&file, history::now_id(), 1));
        assert!(!available(&file, 1, 1), "expired image accepted");
        fs::remove_file(file).unwrap();
    }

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
                &[[10.0, 10.0, 40.0, 12.0], [60.0, 10.0, 30.0, 12.0]],
            ),
            line("Cancel", &[[10.0, 60.0, 50.0, 12.0]]),
        ];
        assert_eq!(line_at(&lines, 70.0, 15.0), Some("Save the order"));
        assert_eq!(line_at(&lines, 30.0, 45.0), Some("Cancel"), "nearer below");
        assert_eq!(
            line_at(&lines, 30.0, 35.0),
            Some("Save the order"),
            "nearer above"
        );
        assert_eq!(line_at(&lines, 300.0, 15.0), None, "too far");
        assert_eq!(line_at(&[], 0.0, 0.0), None);
    }

    #[test]
    fn new_feedback_drops_expired_comparisons_from_the_note_and_project() {
        let project = br#"{"items":[{"kind":"note","after":42,"afterArea":{"x":1}}]}"#;
        let mut feedback = sent();
        let same = linked_project(&mut feedback, project).unwrap();
        let saved: Value = serde_json::from_slice(&same).unwrap();
        assert_eq!(saved["items"][0]["after"], 42);
        assert!(feedback.notes[1].after.is_some());
        feedback.rev = 1;
        let new = linked_project(&mut feedback, project).unwrap();
        let saved: Value = serde_json::from_slice(&new).unwrap();
        assert_eq!(saved["items"][0]["after"], 0);
        assert!(saved["items"][0]["afterArea"].is_null());
        assert_eq!(feedback.notes[1].after, None);
        assert_eq!(feedback.notes[1].after_area, None);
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

    #[test]
    fn the_project_of_a_feedback_lasts_as_long_as_the_feedback() {
        let data =
            std::env::temp_dir().join(format!("keenshot-feedback-prune-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let month_ago = SystemTime::now() - Duration::from_secs(30 * 24 * 60 * 60);
        let oldest = SystemTime::now() - Duration::from_secs(7 * 24 * 60 * 60);
        // 1 was sent a month ago and answered today, 2 was last answered a month ago, 3 has no feedback left.
        for (id, answered) in [(1, SystemTime::now()), (2, month_ago)] {
            let json = data.join(FOLDER).join(id.to_string()).join(JSON);
            fs::create_dir_all(json.parent().unwrap()).unwrap();
            fs::write(&json, b"{}").unwrap();
            fs::File::options()
                .write(true)
                .open(&json)
                .unwrap()
                .set_modified(answered)
                .unwrap();
        }
        let project = |id: u64| {
            data.join(PROJECTS)
                .join(format!("{id}.{}", editor::PROJECT))
        };
        for id in 1..=3 {
            crate::write_whole(&project(id), b"{}").unwrap();
            fs::File::options()
                .write(true)
                .open(project(id))
                .unwrap()
                .set_modified(month_ago)
                .unwrap();
        }
        prune_in(&data, oldest);
        assert!(data.join(FOLDER).join("1").is_dir());
        assert!(
            project(1).is_file(),
            "the project of a feedback still answered was dropped: it can no longer reopen"
        );
        assert!(
            !data.join(FOLDER).join("2").exists(),
            "an old feedback stays"
        );
        assert!(!project(2).exists(), "the project of an old feedback stays");
        assert!(
            !project(3).exists(),
            "an old project without feedback stays"
        );
        let _ = fs::remove_dir_all(&data);
    }
}
