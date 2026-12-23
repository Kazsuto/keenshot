//! The capture history: a private copy of each capture (PNG) and recording (its MP4 or GIF), kept in KeenShot's data folder for the number
//! of days the settings say, apart from the captures folder. Restoring a copy brings the capture back as a
//! thumbnail even when its saved file is gone. The band that shows it is `History.tsx`.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::{editor, ocr, sensitive, settings, shell, surfaces, thumbs};

/// Height of an entry's right-click menu: 4 rows of 28, one separator of 11, 5 of padding above and below.
const MENU_HEIGHT: f64 = 133.0;
/// That of a recording, which has neither annotate nor pin: two rows, no separator.
const RECORDING_MENU_HEIGHT: f64 = 66.0;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Video,
    Gif,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    /// Milliseconds since 1970 when the capture was taken, unique: it also names the copy, `<id>.png` (`.mp4`, `.gif`).
    pub id: u64,
    /// The capture's file name.
    pub name: String,
    pub kind: Kind,
    /// Size of the copy on disk, with its project.
    pub bytes: u64,
    /// A recording's length.
    #[serde(default, rename = "durationMs")]
    pub duration_ms: Option<u64>,
    /// Taken by an AI agent, not by the user.
    #[serde(default)]
    pub agent: bool,
    /// Read back from its copy after the index was lost, with no agent's file to say an agent took it: it may be
    /// an agent's all the same, so it is never given as the user's last capture.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recovered: bool,
    /// The program the capture was taken from (`chrome`), empty when unknown: one kept before it was noted.
    #[serde(default)]
    pub app: String,
    /// An image annotated in the editor, kept with its project, `history-projects/<id>.keenshot` (`FORMAT.md`):
    /// "Annotate" opens it with its annotations still editable. It holds the image under the masks: it is kept apart
    /// from the copies, whose path an agent gets, and never leaves for an agent.
    #[serde(default)]
    pub project: bool,
    /// Opaque shelf id only. History owns neither the draft nor the saved project.
    #[serde(
        default,
        rename = "videoProject",
        skip_serializing_if = "Option::is_none"
    )]
    video_project: Option<String>,
    /// The saved project the unsaved draft `video_project` was reopened from: what is left if it is discarded.
    #[serde(
        default,
        rename = "videoSaved",
        skip_serializing_if = "Option::is_none"
    )]
    video_saved: Option<String>,
}

impl Entry {
    /// An entry taken now from `app`.
    fn new(kind: Kind, name: String, duration_ms: Option<u64>, app: String) -> Self {
        Entry {
            id: now_id(),
            name,
            kind,
            bytes: 0,
            duration_ms,
            agent: false,
            recovered: false,
            app,
            project: false,
            video_project: None,
            video_saved: None,
        }
    }

    fn file(&self) -> String {
        let extension = match self.kind {
            Kind::Image => "png",
            Kind::Video => "mp4",
            Kind::Gif => "gif",
        };
        format!("{}.{extension}", self.id)
    }

    /// Its project's file for the history `folder`, kept only when `project` says so.
    fn project_path(&self, folder: &Path) -> PathBuf {
        projects_of(folder).join(format!("{}.{}", self.id, editor::PROJECT))
    }

    /// Its copy in the history `folder` and, when it has one, its project.
    fn files(&self, folder: &Path) -> impl Iterator<Item = PathBuf> {
        [
            self.project.then(|| self.project_path(folder)),
            Some(folder.join(self.file())),
        ]
        .into_iter()
        .flatten()
    }

    /// Delete the private project first. A locked project leaves the flat copy usable too.
    fn remove_files(&mut self, folder: &Path) -> Result<(), String> {
        for file in self.files(folder) {
            if let Err(error) = fs::remove_file(&file) {
                if error.kind() != ErrorKind::NotFound {
                    return Err(format!("{}: {error}", file.display()));
                }
            }
            if self.project {
                self.project = false;
                self.bytes = fs::metadata(folder.join(self.file())).map_or(0, |meta| meta.len());
            }
        }
        Ok(())
    }
}

/// The projects of the history `folder`, in a folder beside it: never next to a copy an agent gets the path of, and
/// out of reach of an older KeenShot, whose sweep at launch knows only the copies.
fn projects_of(folder: &Path) -> PathBuf {
    folder.with_file_name("history-projects")
}

/// What the band shows, newest first.
#[derive(Serialize)]
pub struct View {
    /// False when the settings keep no history.
    enabled: bool,
    pub entries: Vec<Entry>,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Restore,
    Annotate,
    Pin,
    Copy,
    CopyPath,
    Preview,
    Delete,
    Menu,
}

/// Oldest first; `None` until `init` read the index.
static INDEX: Mutex<Option<Vec<Entry>>> = Mutex::new(None);
/// The last id given, so two captures of the same millisecond get two entries.
static LAST: AtomicU64 = AtomicU64::new(0);
/// How many times the history was cleared: a copy still being written when it is cleared is not added after.
static CLEARS: AtomicU64 = AtomicU64::new(0);
/// Copies may run together. A clear waits for publication and excludes new writes during inventory.
static COPIES: RwLock<()> = RwLock::new(());
/// The text read in each image of the index, by id, kept in `text.json`; an image not read yet has none. Taken after
/// `INDEX` when both are.
static TEXT: Mutex<BTreeMap<u64, Text>> = Mutex::new(BTreeMap::new());
const TEXT_FILE: &str = "text.json";
/// Held while `text.json` is written, taken before `TEXT`: two writes at once would share its `.part` file, and a
/// text serialized earlier would be written over a later one.
static WRITING: Mutex<()> = Mutex::new(());
/// Held during an OCR read of the history: a burst of captures and the catch-up read their images in turn.
static READING: Mutex<()> = Mutex::new(());

/// The lines the OCR read in an image, top to bottom, as read and with every kind of sensitive value masked: what
/// the search looks in, for the user and for an agent. An image without text has none.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
struct Text {
    lines: Vec<String>,
    masked: Vec<String>,
}

fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(crate::data_dir(app)?.join("history"))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or(0)
}

/// The time in milliseconds, never twice the same: two captures of the same millisecond get two ids.
pub fn now_id() -> u64 {
    let time = now();
    let last = LAST
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |last| {
            Some(time.max(last + 1))
        })
        .unwrap_or(0);
    time.max(last + 1)
}

fn with<T>(run: impl FnOnce(&mut Vec<Entry>) -> T) -> T {
    // An incomplete inventory must never turn into a persisted empty index.
    run(INDEX.lock().unwrap().as_mut().unwrap_or(&mut Vec::new()))
}

/// Reads the index, drops what the retention no longer keeps and the files no entry names (a capture cut
/// short by a crash), and lets the pages load the copies.
pub fn init(app: &AppHandle) {
    if let Err(error) = folder(app).and_then(|folder| prepare(&folder, Some(app))) {
        eprintln!("history: {error}");
    } else {
        prune(app);
    }
}

/// The part of `init` that reads only `folder`: the index, or the copies read back with the files of `agents`
/// when it will not read, and the text. An index that will not read is kept aside as `history-index.json.<seconds>.bad`
/// next to `folder`, out of reach of `sweep`, instead of being overwritten by the next save.
fn load(folder: &Path, agents: Option<&Path>) -> Result<(), String> {
    let path = folder.join("index.json");
    let mut read: Vec<Entry> = match crate::read_held(&path) {
        Err(error) if error.kind() == ErrorKind::NotFound => rebuilt(folder, agents)?,
        Err(error) if error.kind() != ErrorKind::InvalidData => return Err(crate::text(error)),
        read => match read.ok().and_then(|text| serde_json::from_str(&text).ok()) {
            Some(entries) => entries,
            None => {
                let entries = rebuilt(folder, agents)?;
                let stamp = UNIX_EPOCH.elapsed().map_or(0, |time| time.as_secs());
                let aside = folder.with_file_name(format!("history-index.json.{stamp}.bad"));
                if aside.try_exists().map_err(crate::text)? {
                    return Err("history index backup already exists".into());
                }
                fs::rename(&path, aside).map_err(crate::text)?;
                entries
            }
        },
    };
    // In the order of the ids, as `insert` keeps it: an index written by 0.3.1 may not be.
    read.sort_by_key(|entry| entry.id);
    // From the projects there: an older KeenShot rewrites the index without them.
    for entry in &mut read {
        entry.project = entry.kind == Kind::Image
            && match fs::metadata(entry.project_path(folder)) {
                Ok(meta) => meta.is_file(),
                Err(error) if error.kind() == ErrorKind::NotFound => false,
                Err(error) => return Err(crate::text(error)),
            };
    }
    LAST.fetch_max(read.last().map_or(0, |entry| entry.id), Ordering::SeqCst);
    *INDEX.lock().unwrap() = Some(read);
    // Before `prune`, which writes the text of the entries it keeps.
    load_text(folder);
    Ok(())
}

/// Only canonical copy names, projects and their interrupted writes belong to the history.
fn internal(name: &str, project: bool) -> bool {
    let part = name.strip_prefix('.').and_then(|s| s.strip_suffix(".part"));
    if !project && matches!(part, Some("index.json" | TEXT_FILE)) {
        return true;
    }
    let Some((id, extension)) = part.unwrap_or(name).rsplit_once('.') else {
        return false;
    };
    id.parse::<u64>().is_ok_and(|n| n.to_string() == id)
        && if project {
            extension == editor::PROJECT
        } else {
            matches!(extension, "png" | "mp4" | "gif")
        }
}

fn sweep(folder: &Path) -> Result<(), String> {
    // Do not mistake an index or text write in progress for an abandoned .part file.
    let index = INDEX.lock().unwrap();
    let entries = index.as_ref().ok_or("history inventory incomplete")?;
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let kept: HashSet<PathBuf> = entries
        .iter()
        .flat_map(|entry| entry.files(folder))
        .collect();
    // Discover unlisted copies on disk without exposing them in the history.
    let mut leftovers = Vec::new();
    for (dir, project) in [(folder.to_owned(), false), (projects_of(folder), true)] {
        for file in inventory(&dir)? {
            let path = file.path();
            if internal(&file.file_name().to_string_lossy(), project)
                && !kept.contains(&path)
                && file.file_type().map_err(crate::text)?.is_file()
            {
                leftovers.push(path);
            }
        }
    }
    discard_leftovers(leftovers)
}

/// Reads `text.json` in `folder`, keeping only the text of the entries the index lists: one whose copy went while the
/// text was not written is dropped. Unreadable, it is read again from the copies.
fn load_text(folder: &Path) {
    let read: BTreeMap<u64, Text> = match fs::read(folder.join(TEXT_FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            eprintln!("history text: {error}");
            BTreeMap::new()
        }),
        Err(_) => BTreeMap::new(),
    };
    *TEXT.lock().unwrap() = read;
    if forget_orphans() {
        save_text(folder);
    }
}

/// Drops the text of the images the index no longer lists.
fn forget_orphans() -> bool {
    with(|entries| {
        let ids: HashSet<u64> = entries.iter().map(|entry| entry.id).collect();
        let mut text = TEXT.lock().unwrap();
        let before = text.len();
        text.retain(|id, _| ids.contains(id));
        text.len() != before
    })
}

/// Writes `text.json`, serialized under `TEXT` and written once it is let go: a search does not wait for the disk.
/// ponytail: the whole file is rewritten for each image read (a few MB with 30 days of many captures); one file per
/// capture if the rewrite shows.
fn save_text(folder: &Path) {
    if let Err(error) = write_text(folder) {
        eprintln!("history text: {error}");
    }
}

fn write_text(folder: &Path) -> Result<(), String> {
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let bytes = serde_json::to_vec(&*TEXT.lock().unwrap());
    bytes
        .map_err(crate::text)
        .and_then(|bytes| crate::write_whole(&folder.join(TEXT_FILE), &bytes))
}

/// The text of `lines`, as read and masked.
fn text_of(lines: &[ocr::Line]) -> Text {
    Text {
        lines: lines.iter().map(|line| line.text.clone()).collect(),
        masked: lines
            .iter()
            .map(|line| sensitive::redact_line(line, &sensitive::Kind::ALL, &[]).0)
            .collect(),
    }
}

/// Reads the text of the copy at `path`, in the OCR language of the settings, one image at a time: a read of a 4K
/// screen enlarges it to about 133 MB and takes about 2 s.
/// ponytail: one global lock, a capture waits for the reads before it; a queue thread if `keep` should not wait.
fn read_text(app: &AppHandle, path: &PathBuf) -> Result<Text, String> {
    let _reading = READING.lock().unwrap_or_else(PoisonError::into_inner);
    let language = settings::get(app).text_language;
    Ok(text_of(&ocr::read(&decode(path)?, language.as_deref())?))
}

/// Keeps the text of image `id`, unless it left the history meanwhile.
fn remember(id: u64, text: Text) {
    with(|entries| {
        if entries.iter().any(|entry| entry.id == id) {
            TEXT.lock().unwrap().insert(id, text);
        }
    });
}

/// Reads, one by one, the images kept without their text: those kept before it was read, or when the OCR failed.
/// What is read is written every ten images. Without an OCR language, none can be: it stops.
fn catch_up(app: &AppHandle, folder: &Path) {
    let unread: Vec<u64> = with(|entries| {
        let text = TEXT.lock().unwrap();
        (entries.iter())
            .filter(|entry| entry.kind == Kind::Image && !text.contains_key(&entry.id))
            .map(|entry| entry.id)
            .collect()
    });
    for (done, id) in unread.iter().enumerate() {
        match read_text(app, &folder.join(format!("{id}.png"))) {
            Ok(text) => remember(*id, text),
            Err(error) if error == ocr::NO_LANGUAGE => break,
            // Its copy may have gone meanwhile.
            Err(error) => eprintln!("history text {id}: {error}"),
        }
        if done % 10 == 9 {
            save_text(folder);
            changed(app);
        }
    }
    if !unread.is_empty() {
        save_text(folder);
        changed(app);
    }
}

fn inventory(folder: &Path) -> Result<Vec<fs::DirEntry>, String> {
    let files = match fs::read_dir(folder) {
        Ok(files) => files,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", folder.display())),
    };
    #[cfg(test)]
    let files = files.enumerate().map(|(i, file)| {
        if i == 1 && tests::FAIL_READ.with(|path| path.borrow().as_path() == folder) {
            return Err(std::io::Error::other("entry unreadable"));
        }
        file
    });
    files
        .collect::<std::io::Result<_>>()
        .map_err(|error| format!("{}: {error}", folder.display()))
}

/// The entries the copies in `folder` stand for, oldest first, named after their copy: what is left when the index is lost.
/// An image whose agent's file is still there was an agent's; any other may have been. `init` finds their projects.
fn rebuilt(folder: &Path, agents: Option<&Path>) -> Result<Vec<Entry>, String> {
    let mut entries: Vec<Entry> = inventory(folder)?
        .into_iter()
        .filter_map(|file| {
            let path = file.path();
            if !internal(&file.file_name().to_string_lossy(), false) {
                return None;
            }
            let id = path.file_stem()?.to_str()?.parse().ok()?;
            let kind = match path.extension()?.to_str()? {
                "png" => Kind::Image,
                "mp4" => Kind::Video,
                "gif" => Kind::Gif,
                _ => return None,
            };
            let mut bytes = file.metadata().map_or(0, |meta| meta.len());
            let name = file.file_name().to_string_lossy().into_owned();
            let agent = agents.is_some_and(|agents| agents.join(&name).is_file());
            let entry = Entry {
                id,
                name,
                kind,
                bytes,
                duration_ms: None,
                agent,
                recovered: !agent,
                app: String::new(),
                project: false,
                video_project: None,
                video_saved: None,
            };
            bytes += fs::metadata(entry.project_path(folder)).map_or(0, |meta| meta.len());
            Some(Entry { bytes, ..entry })
        })
        .collect();
    entries.sort_by_key(|entry| entry.id);
    Ok(entries)
}

/// The entries older than the retention, all of them when the history is off.
fn expired(entries: &[Entry], days: u16, now: u64) -> Vec<u64> {
    entries
        .iter()
        .filter(|entry| too_old(entry.id, days, now))
        .map(|entry| entry.id)
        .collect()
}

/// Whether the retention no longer keeps capture `id`, its copy removed or not: all of them when the history is off.
pub fn outlived(app: &AppHandle, id: u64) -> bool {
    expired_now(id, settings::get(app).history_days)
}

pub(crate) fn expired_now(id: u64, days: u16) -> bool {
    too_old(id, days, now())
}

fn too_old(id: u64, days: u16, now: u64) -> bool {
    days == 0 || id < now.saturating_sub(days as u64 * DAY_MS)
}

/// Drops the copies the retention no longer keeps: all of them when the history is off.
pub fn retention_changed(app: &AppHandle, days: u16) -> Result<(), String> {
    let path = folder(app)?;
    if days != 0 {
        prepare(&path, Some(app))?;
    }
    retention(&path, days, || changed(app))
}

fn prune(app: &AppHandle) {
    let days = settings::get(app).history_days;
    if let Err(error) = folder(app).and_then(|path| prune_in(&path, days, || changed(app))) {
        eprintln!("history prune: {error}");
    }
}

fn retention(folder: &Path, days: u16, notify: impl FnOnce()) -> Result<(), String> {
    if days == 0 {
        let cleared = clear_copies(folder, notify);
        return cleared.and(discard_aside(folder, 0, now()));
    }
    prune_in(folder, days, notify)
}

fn prune_in(folder: &Path, days: u16, notify: impl FnOnce()) -> Result<(), String> {
    let gone = with(|entries| expired(entries, days, now()));
    let removed = if gone.is_empty() {
        Ok(())
    } else {
        remove_notifying(folder, &gone, notify)
    };
    removed.and(discard_aside(folder, days, now()))
}

/// Removes the unreadable indexes `load` set aside next to `folder` that the retention no longer keeps: all of them
/// when `days` is 0, as for a clear. The next prune rediscovers any locked files.
fn discard_aside(folder: &Path, days: u16, now: u64) -> Result<(), String> {
    let Some(parent) = folder.parent() else {
        return Ok(());
    };
    let mut failed = None;
    for path in inventory(parent)?
        .into_iter()
        .map(|file| file.path())
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.strip_prefix("history-index.json.")
                .and_then(|rest| rest.strip_suffix(".bad"))
                .and_then(|seconds| seconds.parse::<u64>().ok())
                .is_some_and(|seconds| too_old(seconds.saturating_mul(1000), days, now))
        })
    {
        match fs::remove_file(&path) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                failed = Some(format!("{}: {error}", path.display()));
            }
            _ => {}
        }
    }
    failed.map_or(Ok(()), Err)
}

/// Writes the index next to the copies, under the index's lock: two captures kept at once would
/// otherwise write the same `.part` file together.
fn save(folder: &Path) -> Result<(), String> {
    let path = folder.join("index.json");
    with(|entries| crate::write_whole(&path, &serde_json::to_vec(entries).map_err(crate::text)?))
}

fn changed(app: &AppHandle) {
    let _ = app.emit("history:changed", ());
}

/// Keeps a copy of a capture named `name`, unless the history is off. Encoded on a thread of its own:
/// the capture's thumbnail, copy and file do not wait for it. `png`, a PNG of the image written already, is
/// copied instead; the image is encoded if that copy fails. `program` is the one it was taken from, empty when unknown.
/// `project`, the editor's project of an annotated image (`FORMAT.md`), is kept with it, in `history-projects`; the
/// copy is kept without it if it will not write.
pub fn record(
    app: &AppHandle,
    image: Arc<RgbaImage>,
    name: String,
    png: Option<PathBuf>,
    program: String,
    project: Option<Vec<u8>>,
) {
    let entry = Entry {
        project: project.is_some(),
        ..Entry::new(Kind::Image, name, None, program)
    };
    let project = project.zip(folder(app).ok().map(|folder| entry.project_path(&folder)));
    keep(app, entry, move |app, path| {
        match png.map(|file| crate::link_or_copy(&file, path)) {
            Some(Ok(_)) => Ok(()),
            _ => thumbs::write(app, &image, path),
        }?;
        if let Some((project, file)) = project {
            if let Err(error) = crate::write_whole(&file, &project) {
                eprintln!("history project: {error}");
            }
        }
        Ok(())
    });
}

/// Keeps a copy of a recording's file, a video or a GIF, of `duration_ms`, unless the history is off; `agent` marks
/// an agent's, `program` is the one it was filmed in, empty when unknown.
pub fn record_file(
    app: &AppHandle,
    file: PathBuf,
    name: String,
    duration_ms: u64,
    agent: bool,
    program: String,
) {
    let kind = if file.extension().is_some_and(|extension| extension == "gif") {
        Kind::Gif
    } else {
        Kind::Video
    };
    keep(
        app,
        Entry {
            agent,
            ..Entry::new(kind, name, Some(duration_ms), program)
        },
        move |_, path| {
            // Studio refuses multiply linked imports, even in history.
            #[cfg(any(test, all(debug_assertions, feature = "studio")))]
            if kind == Kind::Video {
                let source = fs::File::open(&file).map_err(crate::text)?;
                return crate::video_project::storage::copy_media(&source, path, |_| {}).map(drop);
            }
            crate::link_or_copy(&file, path)
        },
    );
}

/// Keeps a copy of an agent's capture `id`, its PNG `file`, of `program`, marked as an agent's, unless the history is
/// off.
pub fn record_agent(app: &AppHandle, id: u64, file: PathBuf, name: String, program: String) {
    let entry = Entry {
        id,
        agent: true,
        ..Entry::new(Kind::Image, name, None, program)
    };
    keep(app, entry, move |_, path| crate::link_or_copy(&file, path));
}

// Captures already waiting for one failed read must not each retry the same locked index.
static FAILED_LOADS: AtomicU64 = AtomicU64::new(0);

/// Retry startup once per failed inventory, before any new copy. A clear needs no OCR catch-up.
fn prepare(folder: &Path, app: Option<&AppHandle>) -> Result<(), String> {
    prepare_at(folder, app, FAILED_LOADS.load(Ordering::SeqCst))
}

fn prepare_at(folder: &Path, app: Option<&AppHandle>, attempt: u64) -> Result<(), String> {
    static LOADING: Mutex<()> = Mutex::new(());
    let _loading = LOADING.lock().unwrap();
    if INDEX.lock().unwrap().is_some() {
        return Ok(());
    }
    if FAILED_LOADS.load(Ordering::SeqCst) != attempt {
        return Err("history inventory unavailable".into());
    }
    let agents = app.map(crate::agent::folder).transpose()?;
    load(folder, agents.as_deref()).inspect_err(|_| {
        FAILED_LOADS.fetch_add(1, Ordering::SeqCst);
    })?;
    if let Some(app) = app {
        if let Err(error) = sweep(folder) {
            eprintln!("history cleanup: {error}");
        }
        let app = app.clone();
        let folder = folder.to_owned();
        thread::spawn(move || catch_up(&app, &folder));
    }
    Ok(())
}

fn dispatch(clears: u64, task: impl FnOnce(RwLockReadGuard<'static, ()>) + Send + 'static) {
    thread::spawn(move || {
        let copying = COPIES.read().unwrap();
        if CLEARS.load(Ordering::SeqCst) == clears {
            task(copying);
        }
    });
}

/// Writes a copy of `entry` with `write` on a thread of its own, then adds it, unless the history is off. An image's
/// text is read after: the band shows the copy without waiting for it, and the capture never does. When the OCR fails,
/// `catch_up` tries again at the next launch.
fn keep(
    app: &AppHandle,
    entry: Entry,
    write: impl FnOnce(&AppHandle, &Path) -> Result<(), String> + Send + 'static,
) {
    let clears = CLEARS.load(Ordering::SeqCst);
    if settings::get(app).history_days == 0 {
        return;
    }
    let (id, image) = (entry.id, entry.kind == Kind::Image);
    let app = app.clone();
    let attempt = FAILED_LOADS.load(Ordering::SeqCst);
    dispatch(clears, move |copying| {
        let written = folder(&app).and_then(|folder| {
            prepare_at(&folder, Some(&app), attempt)?;
            if CLEARS.load(Ordering::SeqCst) != clears {
                return Err("history cleared".into());
            }
            if with(|entries| entries.binary_search_by_key(&id, |other| other.id).is_ok()) {
                return Err("history id already in use".into());
            }
            let path = folder.join(entry.file());
            fs::create_dir_all(&folder).map_err(crate::text)?;
            write(&app, &path)?;
            Ok((path, entry.project_path(&folder)))
        });
        match written {
            Ok((path, project)) => {
                let size = |file: &Path| fs::metadata(file).map(|meta| meta.len()).ok();
                // A project that would not write is not one to open; one that did weighs in the history's size.
                let project = entry.project.then_some(project);
                let project_bytes = project.as_deref().and_then(size);
                let entry = Entry {
                    bytes: size(&path).unwrap_or(0) + project_bytes.unwrap_or(0),
                    project: project_bytes.is_some(),
                    ..entry
                };
                with(|entries| insert(entries, entry));
                drop(copying);
                prune(&app);
                let Some(folder) = path.parent() else {
                    return;
                };
                if let Err(error) = save(folder) {
                    eprintln!("history index: {error}");
                }
                changed(&app);
                if image {
                    match read_text(&app, &path) {
                        Ok(text) => {
                            remember(id, text);
                            save_text(folder);
                            // Again, now that a search can find it.
                            changed(&app);
                        }
                        Err(error) => eprintln!("history text {id}: {error}"),
                    }
                }
            }
            Err(error) => eprintln!("history copy: {error}"),
        }
    });
}

/// Adds `entry` in the order of the ids, oldest first: a large capture written after a smaller one taken later still
/// comes before it.
fn insert(entries: &mut Vec<Entry>, entry: Entry) {
    let at = entries.partition_point(|other| other.id < entry.id);
    entries.insert(at, entry);
}

/// Removes entries and their copies; the files saved in the captures folder stay. An entry whose copy will not go
/// stays listed, to be removed again, and the error comes back.
fn remove(app: &AppHandle, ids: &[u64]) -> Result<(), String> {
    remove_notifying(&folder(app)?, ids, || changed(app))
}

/// `remove` in `folder`, with the text of what went.
#[cfg(test)]
fn remove_from(folder: &Path, ids: &[u64]) -> Result<(), String> {
    remove_notifying(folder, ids, || {})
}

fn remove_notifying(folder: &Path, ids: &[u64], notify: impl FnOnce()) -> Result<(), String> {
    if INDEX.lock().unwrap().is_none() {
        return Err("history inventory incomplete".into());
    }
    let ids: HashSet<u64> = ids.iter().copied().collect();
    let mut failed = Vec::new();
    let mut modified = false;
    with(|entries| {
        entries.retain_mut(|entry| {
            if !ids.contains(&entry.id) {
                return true;
            }
            let project = entry.project;
            if let Err(error) = entry.remove_files(folder) {
                modified |= entry.project != project;
                failed.push(error);
                return true;
            }
            modified = true;
            false
        });
    });
    // An explicit clear of an empty history retries a previous failed index write.
    if modified || ids.is_empty() {
        if let Err(error) = save(folder) {
            failed.push(format!("index.json: {error}"));
        }
        forget_orphans();
        if let Err(error) = write_text(folder) {
            failed.push(format!("{TEXT_FILE}: {error}"));
        }
    }
    if modified {
        notify();
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

/// Unlike a listed entry, a late copy has no use even when its project is locked. Try both files.
fn discard_leftovers(files: impl IntoIterator<Item = PathBuf>) -> Result<(), String> {
    let mut failed = None;
    for file in files {
        if let Err(error) = fs::remove_file(&file) {
            if error.kind() != ErrorKind::NotFound {
                failed = Some(format!("{}: {error}", file.display()));
            }
        }
    }
    failed.map_or(Ok(()), Err)
}

/// Empties the history, and the agents' captures and the feedback sent to agents with it. What will not go stays,
/// for another try, and the errors come back.
pub fn clear(app: &AppHandle) -> Result<(), String> {
    let failed: Vec<String> = [
        folder(app).and_then(|folder| clear_copies(&folder, || changed(app))),
        folder(app).and_then(|folder| discard_aside(&folder, 0, now())),
        crate::feedback::clear(app),
        crate::agent::clear(app),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect();
    match failed.is_empty() {
        true => Ok(()),
        false => Err(failed.join("; ")),
    }
}

fn clear_copies(folder: &Path, notify: impl FnOnce()) -> Result<(), String> {
    CLEARS.fetch_add(1, Ordering::SeqCst);
    let _exclusive = COPIES.write().unwrap();
    prepare(folder, None)?;
    // Retry both inventories even if startup could not finish the sweep.
    let cleanup = sweep(folder);
    let all = with(|entries| entries.iter().map(|entry| entry.id).collect::<Vec<_>>());
    let removed = remove_notifying(folder, &all, notify);
    removed.and(cleanup)
}

/// The user's last capture the history keeps, an image not taken by an agent: its id, copy and name.
pub fn latest(app: &AppHandle) -> Option<(u64, PathBuf, String)> {
    prune(app);
    let entry = with(|entries| {
        entries
            .iter()
            .rev()
            .find(|entry| entry.kind == Kind::Image && !entry.agent && !entry.recovered)
            .cloned()
    })
    // A copy the retention no longer keeps, though it could not be removed, is no last capture to give.
    .filter(|entry| !outlived(app, entry.id))?;
    Some((entry.id, folder(app).ok()?.join(entry.file()), entry.name))
}

pub fn view(app: &AppHandle) -> Result<View, String> {
    prepare(&folder(app)?, Some(app))?;
    prune(app);
    Ok(View {
        enabled: settings::get(app).history_days > 0,
        entries: with(|entries| entries.iter().rev().cloned().collect()),
    })
}

/// A capture the search found: the line read in it where the first word is, and that word's place in the line, in
/// characters. Both are left out when only the program was asked for.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Hit {
    pub id: u64,
    pub line: String,
    pub bold: Option<[usize; 2]>,
}

/// The band's search includes every listed entry, including a locked copy the user can retry deleting.
pub fn search(app: &AppHandle, query: &str, program: Option<&str>) -> Vec<Hit> {
    prune(app);
    with(|entries| {
        search_in(entries, &TEXT.lock().unwrap(), query, program, false)
            .map(|(_, hit)| hit)
            .collect()
    })
}

/// Only the requested images and one lookahead, in the same snapshot as their text.
pub fn image_search(
    app: &AppHandle,
    query: &str,
    program: Option<&str>,
    offset: usize,
) -> Vec<(Entry, String)> {
    prune(app);
    let settings = settings::get(app);
    with(|entries| {
        image_page(
            entries,
            &TEXT.lock().unwrap(),
            query,
            program,
            settings.redact_agents,
            offset,
            settings.history_days,
        )
    })
}

fn image_page(
    entries: &[Entry],
    text: &BTreeMap<u64, Text>,
    query: &str,
    program: Option<&str>,
    masked: bool,
    offset: usize,
    days: u16,
) -> Vec<(Entry, String)> {
    search_in(entries, text, query, program, masked)
        .filter(|(entry, _)| entry.kind == Kind::Image && !expired_now(entry.id, days))
        .skip(offset)
        .take(crate::agent::PAGE + 1)
        .map(|(entry, hit)| (entry.clone(), hit.line))
        .collect()
}

fn search_in<'a>(
    entries: &'a [Entry],
    text: &'a BTreeMap<u64, Text>,
    query: &str,
    program: Option<&'a str>,
    masked: bool,
) -> impl Iterator<Item = (&'a Entry, Hit)> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(|word| folded(word).0)
        .collect();
    entries
        .iter()
        .rev()
        .filter(move |entry| program.is_none_or(|program| entry.app.eq_ignore_ascii_case(program)))
        .filter_map(move |entry| {
            let Some(first) = words.first() else {
                return Some((
                    entry,
                    Hit {
                        id: entry.id,
                        line: String::new(),
                        bold: None,
                    },
                ));
            };
            let found = text.get(&entry.id)?;
            let read = if masked { &found.masked } else { &found.lines };
            let lines: Vec<(String, Vec<usize>)> = read.iter().map(|line| folded(line)).collect();
            if !words
                .iter()
                .all(|word| lines.iter().any(|(line, _)| line.contains(word.as_str())))
            {
                return None;
            }
            // The first line holding the first word, which every match has.
            let (at, (line, from)) = lines
                .iter()
                .enumerate()
                .find(|(_, (line, _))| line.contains(first.as_str()))?;
            let start = line[..line.find(first.as_str())?].chars().count();
            let end = start + first.chars().count();
            Some((
                entry,
                Hit {
                    id: entry.id,
                    line: read[at].clone(),
                    bold: Some([from[start], from[end - 1] + 1]),
                },
            ))
        })
}

/// `text` in lower case, without accents nor spaces, and for each of its characters the place in `text` of the
/// one it comes from.
fn folded(text: &str) -> (String, Vec<usize>) {
    let mut out = String::new();
    let mut from = Vec::new();
    for (at, c) in text.chars().enumerate() {
        if c.is_whitespace() {
            continue;
        }
        for lower in c.to_lowercase() {
            let plain = match lower {
                'à' | 'â' | 'ä' | 'á' => "a",
                'é' | 'è' | 'ê' | 'ë' => "e",
                'î' | 'ï' | 'í' => "i",
                'ô' | 'ö' | 'ó' => "o",
                'ù' | 'û' | 'ü' | 'ú' => "u",
                'ÿ' => "y",
                'ç' => "c",
                'œ' => "oe",
                'æ' => "ae",
                _ => {
                    out.push(lower);
                    from.push(at);
                    continue;
                }
            };
            out.push_str(plain);
            from.extend(plain.chars().map(|_| at));
        }
    }
    (out, from)
}

/// The copy of entry `id` and its entry.
fn find(app: &AppHandle, id: u64) -> Result<(PathBuf, Entry), String> {
    let entry = with(|entries| entries.iter().find(|entry| entry.id == id).cloned())
        .ok_or("this capture left the history")?;
    Ok((folder(app)?.join(entry.file()), entry))
}

/// The copy of entry `id`, for an agent or the library; none once the retention no longer keeps it, even if its copy
/// would not go. The band still lists such a copy, to delete it again.
pub fn copy_of(app: &AppHandle, id: u64) -> Result<PathBuf, String> {
    if outlived(app, id) {
        return Err("this capture left the history".into());
    }
    find(app, id).map(|(path, _)| path)
}

/// The video project a recording led to, by shelf id: its latest version, and the saved one an unsaved draft came from.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Links {
    pub project: Option<String>,
    pub saved: Option<String>,
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
impl Links {
    /// `draft` was just reopened from the saved project `from`. An entry follows when it is on that project, or on
    /// another draft of it that is still there.
    pub fn reopened(&mut self, from: &str, draft: u128, drafted: impl Fn(u128) -> bool) -> bool {
        let on = |link: &Option<String>| link.as_deref() == Some(from);
        let pending = || self.project.as_ref().and_then(|id| id.parse().ok());
        if !on(&self.project) && !(on(&self.saved) && pending().is_some_and(drafted)) {
            return false;
        }
        *self = Self {
            project: Some(draft.to_string()),
            saved: Some(from.to_owned()),
        };
        true
    }

    /// `draft`, reopened from the project known as `origins`, is about to be saved. From here on, no entry leads to
    /// that older version, even if KeenShot stops before the end.
    pub fn publishing(&mut self, origins: &[String], draft: u128) -> bool {
        let older = |link: &Option<String>| link.as_ref().is_some_and(|id| origins.contains(id));
        let draft = Some(draft.to_string());
        if self.project == draft {
            return false;
        }
        if older(&self.project) {
            self.saved = std::mem::replace(&mut self.project, draft);
            return true;
        }
        let behind = older(&self.saved);
        if behind {
            self.saved = draft;
        }
        behind
    }

    /// `draft` is now a saved project, under the same id.
    pub fn published(&mut self, draft: u128) -> bool {
        self.project == Some(draft.to_string()) && self.saved.take().is_some()
    }

    /// The user discards `draft`: the only way back to the project it came from.
    pub fn discarded(&mut self, draft: u128) -> bool {
        let draft = Some(draft.to_string());
        if self.project == draft {
            self.project = self.saved.take();
            return true;
        }
        self.saved == draft && self.saved.take().is_some()
    }
}

/// The copy of a recording, and what it led to.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn video(app: &AppHandle, id: u64) -> Result<(PathBuf, Links), String> {
    let (path, entry) = find(app, id)?;
    if entry.kind != Kind::Video || outlived(app, id) {
        return Err("unavailable recording".into());
    }
    Ok((
        path,
        Links {
            project: entry.video_project,
            saved: entry.video_saved,
        },
    ))
}

/// Lets `change` update the links of each entry, and writes the history when it says it did.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn relink(app: &AppHandle, change: impl Fn(u64, &mut Links) -> bool) -> Result<(), String> {
    let _guard = COPIES.read().map_err(crate::text)?;
    let changed_any = with(|entries| {
        let mut changed_any = false;
        for entry in entries.iter_mut() {
            let mut links = Links {
                project: entry.video_project.take(),
                saved: entry.video_saved.take(),
            };
            changed_any |= change(entry.id, &mut links);
            (entry.video_project, entry.video_saved) = (links.project, links.saved);
        }
        changed_any
    });
    if changed_any {
        save(&folder(app)?)?;
        changed(app);
    }
    Ok(())
}

pub(crate) fn decode(path: &PathBuf) -> Result<RgbaImage, String> {
    Ok(image::open(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .into_rgba8())
}

pub fn act(app: &AppHandle, action: Action, id: u64) -> Result<(), String> {
    crate::commands::trace(format_args!("history {action:?} {id}"));
    let (path, entry) = find(app, id)?;
    let recording = entry.kind != Kind::Image;
    let project = entry.project_path(path.parent().ok_or("no folder")?);
    if recording && matches!(action, Action::Annotate | Action::Pin) {
        return Err("not for a recording".into());
    }
    match action {
        // A thumbnail again, as if the capture had just been taken; the band stays open for more.
        // A copy of its own: the history may drop its copy while the thumbnail is still there.
        Action::Restore if recording => thumbs::restore_recording(app, &path, &entry.name)?,
        Action::Restore => thumbs::restore(app, decode(&path)?, entry.name, entry.app),
        // Its project when it has one, its annotations still editable; the flat copy otherwise.
        Action::Annotate => editor::open(
            app,
            editor::Image::File(match entry.project {
                true => project,
                false => path,
            }),
            None,
            Default::default(),
            Default::default(),
        )?,
        Action::Pin => crate::pins::open(app, editor::Image::File(path), Default::default())?,
        Action::Copy if recording => shell::copy_file(&path)?,
        Action::Copy => shell::copy_image(&decode(&path)?, None)?,
        Action::CopyPath => {
            shell::copy_text(&path.to_string_lossy())?;
            surfaces::toast(app, "pathCopied");
        }
        Action::Preview => shell::open(&path)?,
        // The copy stays listed when it will not go: the band says so rather than seeming to ignore the key.
        Action::Delete => {
            remove(app, &[id]).inspect_err(|_| surfaces::toast(app, "historyDeleteFailed"))?
        }
        Action::Menu => {
            let cursor = app.cursor_position().map_err(crate::text)?;
            let (route, height) = match recording {
                true => (
                    format!("menu&history={id}&recording=1"),
                    RECORDING_MENU_HEIGHT,
                ),
                false => (format!("menu&history={id}"), MENU_HEIGHT),
            };
            surfaces::open_menu(app, cursor, &route, height).map_err(crate::text)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn disabling_after_failed_startup_removes_copy_project_and_text() {
        let _shared = shared();
        let (root, folder) = named("disable-retry");
        let project = projects_of(&folder).join("1.keenshot");
        fs::write(&project, b"private").unwrap();
        fs::write(
            folder.join(TEXT_FILE),
            br#"{"1":{"lines":["private"],"masked":[]}}"#,
        )
        .unwrap();
        *INDEX.lock().unwrap() = None;
        retention(&folder, 0, || {}).unwrap();
        assert!(
            !project.exists() && !folder.join("1.png").exists(),
            "private copies survived"
        );
        assert_eq!(fs::read(folder.join(TEXT_FILE)).unwrap(), b"{}");
        assert_eq!(restarted(&folder).0, Vec::<u64>::new());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn waiting_copies_share_the_failed_inventory() {
        let _shared = shared();
        let (root, folder) = named("shared-failure");
        *INDEX.lock().unwrap() = None;
        fs::remove_file(folder.join("index.json")).unwrap();
        fs::write(folder.join("other.txt"), b"foreign").unwrap();
        let attempt = FAILED_LOADS.load(Ordering::SeqCst);
        FAIL_READ.set(folder.clone());
        assert!(prepare_at(&folder, None, attempt).is_err());
        FAIL_READ.set(PathBuf::new());
        assert!(
            prepare_at(&folder, None, attempt).is_err(),
            "queued copy retried the inventory"
        );
        prepare(&folder, None).unwrap();
        assert_eq!(with(|entries| entries.len()), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tour_clear_retries_both_folders_after_partial_sweep() {
        let _shared = shared();
        let (root, folder) = named("retry-sweep");
        let orphan = folder.join("2.mp4");
        let project = projects_of(&folder).join("2.keenshot");
        let saved = projects_of(&folder).join("saved.keenshot");
        for path in [&orphan, &project, &saved] {
            fs::write(path, b"fixture").unwrap();
        }
        FAIL_READ.set(projects_of(&folder));
        assert!(sweep(&folder).unwrap_err().contains("entry unreadable"));
        let failed = clear_copies(&folder, || {});
        FAIL_READ.set(PathBuf::new());
        clear_copies(&folder, || {}).unwrap();
        let remaining = (orphan.exists(), project.exists(), saved.exists());
        fs::remove_dir_all(root).unwrap();
        assert_eq!((failed.is_err(), remaining), (true, (false, false, true)));
    }

    #[test]
    fn tour_capture_retries_inventory_before_saving() {
        let _shared = shared();
        let (root, folder) = named("retry-load");
        *INDEX.lock().unwrap() = None;
        fs::remove_file(folder.join("index.json")).unwrap();
        fs::write(folder.join("private.txt"), b"foreign").unwrap();
        FAIL_READ.set(folder.clone());
        assert!(load(&folder, None).is_err());
        assert!(prepare(&folder, None).is_err());
        assert!(!folder.join("index.json").exists());
        FAIL_READ.set(PathBuf::new());
        let ready = prepare(&folder, None);
        if ready.is_ok() {
            fs::write(folder.join("2.png"), b"new").unwrap();
            with(|entries| insert(entries, entry(2)));
            save(&folder).unwrap();
            prepare(&folder, None).unwrap();
        }
        let restored = restarted(&folder);
        assert_eq!(fs::read(folder.join("1.png")).unwrap(), b"copy");
        fs::remove_dir_all(root).unwrap();
        assert_eq!(ready, Ok(()));
        assert_eq!(
            restored,
            (
                vec![1, 2],
                vec!["1.png".into(), "2.png".into(), "private.txt".into()]
            )
        );
    }

    #[test]
    fn tour_dispatch_returns_while_deletion_holds_the_index() {
        let _shared = shared();
        let mut deleting = INDEX.lock().unwrap();
        *deleting = Some(vec![]);
        let (sent, received) = std::sync::mpsc::channel();
        let caller = thread::spawn(move || {
            dispatch(CLEARS.load(Ordering::SeqCst), |_| {});
            sent.send(()).unwrap();
        });
        let result = received.recv_timeout(std::time::Duration::from_secs(2));
        drop(deleting);
        caller.join().unwrap();
        assert_eq!(result, Ok(()), "capture waited for the index");
    }

    #[test]
    fn review_image_search_keeps_one_page_and_lookahead() {
        let (mut entries, text) = searched();
        entries.extend((4..=25).map(entry));
        let ids =
            |page: &[(Entry, String)]| page.iter().map(|(entry, _)| entry.id).collect::<Vec<_>>();
        let search =
            |query: &str, offset| image_page(&entries, &text, query, None, true, offset, u16::MAX);
        let masked = search("Token", 0);
        assert_eq!(ids(&masked), [2]);
        assert!(!masked[0].1.contains("KeenShotTest"));
        assert!(search("KeenShotTest", 0).is_empty());
        assert_eq!(ids(&search("", 0)), (15..=25).rev().collect::<Vec<_>>());
        assert_eq!(ids(&search("", 10)), (5..=15).rev().collect::<Vec<_>>());
        assert_eq!(ids(&search("", 20)), [5, 4, 2, 1]);
        assert!(search("", usize::MAX).is_empty());
        assert!(image_page(&entries, &text, "", None, false, 0, 0).is_empty());
    }

    thread_local! {
        pub(super) static FAIL_READ: std::cell::RefCell<PathBuf> = const { std::cell::RefCell::new(PathBuf::new()) };
    }

    #[test]
    fn files_restart_keeps_foreign_saves_and_retries_internal_cleanup() {
        let _shared = shared();
        let (root, folder) = named("foreign");
        let photo = folder.join("Photo.png");
        let project = projects_of(&folder).join("Photo.keenshot");
        for file in [&photo, &project] {
            fs::write(file, b"saved").unwrap();
        }
        fs::write(folder.join("2.mp4"), b"late").unwrap();
        fs::write(projects_of(&folder).join("2.keenshot"), b"late").unwrap();
        let (ids, files) = restarted(&folder);
        assert_eq!(ids, [1]);
        assert_eq!(files, ["1.png", "Photo.keenshot", "Photo.png"]);
        assert_eq!(fs::read(photo).unwrap(), b"saved");
        assert_eq!(fs::read(project).unwrap(), b"saved");
        fs::remove_dir_all(root).unwrap();
    }

    fn hold(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::File::options()
            .read(true)
            .share_mode(1)
            .open(path)
            .unwrap()
    }

    #[test]
    fn files_clear_reports_both_locked_indexes_and_retries() {
        let _shared = shared();
        let (root, folder) = named("locked");
        let index = folder.join("index.json");
        let text = folder.join(TEXT_FILE);
        fs::write(&text, br#"{"1":{"lines":["private"],"masked":["hidden"]}}"#).unwrap();
        load_text(&folder);
        let held = (hold(&index), hold(&text));
        let result = remove_from(&folder, &[1]);
        assert!(fs::read_to_string(&text).unwrap().contains("private"));
        assert!(fs::read_to_string(&index).unwrap().contains("1.png"));
        let error = result.unwrap_err();
        assert!(
            error.contains("text.json") && error.contains("index.json"),
            "{error}"
        );
        drop(held);
        remove_from(&folder, &[]).unwrap();
        assert_eq!(restarted(&folder), (vec![], vec![]));
        assert_eq!(fs::read(text).unwrap(), b"{}");
        assert_eq!(fs::read(index).unwrap(), b"[]");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn files_incomplete_rebuild_never_sweeps_a_missed_copy() {
        let _shared = shared();
        let (root, folder) = named("partial");
        fs::remove_file(folder.join("index.json")).unwrap();
        let other = folder.join("2.png");
        fs::write(&other, b"second").unwrap();
        FAIL_READ.set(folder.clone());
        let read = load(&folder, None);
        FAIL_READ.set(PathBuf::new());
        if read.is_ok() {
            sweep(&folder).unwrap();
        }
        assert!(
            folder.join("1.png").exists() && other.exists(),
            "missed copy deleted"
        );
        assert!(read.unwrap_err().contains("entry unreadable"));
        assert_eq!(restarted(&folder).0, [1, 2]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn files_incomplete_aside_inventory_is_an_error() {
        let _shared = shared();
        let (root, folder) = named("partial-aside");
        let bad = root.join("history-index.json.1.bad");
        fs::write(&bad, b"old").unwrap();
        FAIL_READ.set(root.clone());
        let result = discard_aside(&folder, 0, now());
        FAIL_READ.set(PathBuf::new());
        assert!(result.unwrap_err().contains("entry unreadable"));
        assert!(bad.exists());
        discard_aside(&folder, 0, now()).unwrap();
        assert!(!bad.exists());
        fs::remove_dir_all(&root).unwrap();
        discard_aside(&folder, 0, now()).unwrap();
        assert!(rebuilt(&folder, None).unwrap().is_empty());
    }

    #[test]
    fn files_locked_copy_only_notifies_on_real_changes() {
        let _shared = shared();
        let (root, folder) = named("stuck");
        let held = hold(&folder.join("1.png"));
        let calls = std::cell::Cell::new(0);
        let notify = || calls.set(calls.get() + 1);
        for _ in 0..2 {
            assert!(remove_notifying(&folder, &[1], notify).is_err());
            assert_eq!(calls.get(), 0, "locked copy triggered another refresh");
            assert!(!folder.join(TEXT_FILE).exists());
        }
        with(|entries| entries.push(entry(2)));
        fs::write(folder.join("2.png"), b"copy").unwrap();
        assert!(remove_notifying(&folder, &[1, 2], notify).is_err());
        assert_eq!(calls.get(), 1);
        assert!(!folder.join("2.png").exists());
        drop(held);
        remove_notifying(&folder, &[1], notify).unwrap();
        assert_eq!(calls.get(), 2);
        assert_eq!(restarted(&folder), (vec![], vec![]));
        fs::remove_dir_all(root).unwrap();
    }

    fn entry(id: u64) -> Entry {
        Entry {
            id,
            name: String::new(),
            kind: Kind::Image,
            bytes: 0,
            duration_ms: None,
            agent: false,
            recovered: false,
            app: String::new(),
            project: false,
            video_project: None,
            video_saved: None,
        }
    }

    #[test]
    fn an_index_written_before_projects_reads_without_one() {
        let read: Vec<Entry> =
            serde_json::from_str(r#"[{"id":1,"name":"a.png","kind":"image","bytes":3}]"#).unwrap();
        assert!(!read[0].project);
    }

    #[test]
    fn the_retention_drops_older_entries_and_off_drops_all() {
        let now = 10 * DAY_MS;
        let entries = [
            entry(now - 8 * DAY_MS),
            entry(now - 2 * DAY_MS),
            entry(now - 1),
        ];
        assert_eq!(expired(&entries, 7, now), [now - 8 * DAY_MS]);
        assert_eq!(
            expired(&entries, 1, now),
            [now - 8 * DAY_MS, now - 2 * DAY_MS]
        );
        assert_eq!(expired(&entries, 30, now), Vec::<u64>::new());
        assert_eq!(expired(&entries, 0, now).len(), 3);
    }

    #[test]
    fn entries_stay_in_the_order_of_their_ids_whatever_order_they_are_written_in() {
        let mut entries = vec![entry(1)];
        // The later capture, smaller, is written first.
        insert(&mut entries, entry(3));
        insert(&mut entries, entry(2));
        let ids: Vec<u64> = entries.iter().map(|entry| entry.id).collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    /// Held by every test of the shared index and text: Cargo runs tests in parallel.
    static SHARED: Mutex<()> = Mutex::new(());

    fn shared() -> std::sync::MutexGuard<'static, ()> {
        SHARED.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[test]
    fn the_text_and_the_project_of_an_entry_gone_are_dropped() {
        let _shared = shared();
        let root = std::env::temp_dir().join(format!("keenshot-history-{}", std::process::id()));
        let folder = root.join("history");
        fs::create_dir_all(&folder).unwrap();
        let text = |line: &str| Text {
            lines: vec![line.into()],
            masked: vec![line.into()],
        };
        // 3 left the index, its text was not written after.
        let written = BTreeMap::from([(1, text("one")), (2, text("two")), (3, text("three"))]);
        fs::write(
            folder.join(TEXT_FILE),
            serde_json::to_vec(&written).unwrap(),
        )
        .unwrap();
        let annotated = Entry {
            project: true,
            ..entry(1)
        };
        *INDEX.lock().unwrap() = Some(vec![annotated, entry(2)]);
        load_text(&folder);
        assert_eq!(
            *TEXT.lock().unwrap(),
            BTreeMap::from([(1, text("one")), (2, text("two"))])
        );
        fs::write(folder.join("1.png"), b"").unwrap();
        // Apart from the copies, out of an agent's sight and of an older version's sweep.
        let project = root.join("history-projects").join("1.keenshot");
        assert_eq!(with(|entries| entries[0].project_path(&folder)), project);
        crate::write_whole(&project, b"").unwrap();
        remove_from(&folder, &[1]).unwrap();
        assert!(!folder.join("1.png").exists());
        assert!(!project.exists());
        let saved: BTreeMap<u64, Text> =
            serde_json::from_slice(&fs::read(folder.join(TEXT_FILE)).unwrap()).unwrap();
        assert_eq!(saved, BTreeMap::from([(2, text("two"))]));
        let _ = fs::remove_dir_all(&root);
    }

    /// Loads the history in `folder` as `init` does after a restart, with nothing kept in memory (no agent's files,
    /// no retention): the ids it lists and the files left beside the index and the text, by name.
    fn restarted(folder: &Path) -> (Vec<u64>, Vec<String>) {
        *INDEX.lock().unwrap() = None;
        TEXT.lock().unwrap().clear();
        load(folder, None).unwrap();
        let _ = sweep(folder);
        let ids = with(|entries| entries.iter().map(|entry| entry.id).collect());
        let mut files: Vec<String> = [folder.to_path_buf(), projects_of(folder)]
            .iter()
            .flat_map(|dir| fs::read_dir(dir).unwrap().flatten())
            .map(|file| file.file_name().to_string_lossy().into_owned())
            .filter(|name| name != "index.json" && name != TEXT_FILE)
            .collect();
        files.sort();
        (ids, files)
    }

    pub(crate) fn clear_trial_history(folder: &Path) {
        let _shared = shared();
        assert_eq!(restarted(folder), (vec![42], vec!["42.mp4".into()]));
        clear_copies(folder, || {}).unwrap();
        discard_aside(folder, 0, now()).unwrap();
        assert_eq!(restarted(folder), (vec![], vec![]));
    }

    #[test]
    fn a_cleared_history_stays_empty_after_a_restart() {
        use std::os::windows::fs::OpenOptionsExt;
        let _shared = shared();
        let root =
            std::env::temp_dir().join(format!("keenshot-history-restart-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let folder = root.join("history");
        for dir in [&folder, &projects_of(&folder)] {
            fs::create_dir_all(dir).unwrap();
        }
        // An annotated image with its project and its text, and a video.
        let annotated = Entry {
            project: true,
            ..entry(1)
        };
        let video = Entry {
            kind: Kind::Video,
            ..entry(2)
        };
        for file in annotated.files(&folder).chain(video.files(&folder)) {
            fs::write(file, b"copy").unwrap();
        }
        *INDEX.lock().unwrap() = Some(vec![annotated, video]);
        let one = Text {
            lines: vec!["one".into()],
            masked: vec!["one".into()],
        };
        *TEXT.lock().unwrap() = BTreeMap::from([(1, one)]);
        save(&folder).unwrap();
        save_text(&folder);

        // Cleared as `clear` does while copy 3 and its project are written: `keep` sees the clear and discards them,
        // but the copy is held open and will not go.
        CLEARS.fetch_add(1, Ordering::SeqCst);
        let late = Entry {
            project: true,
            ..entry(3)
        };
        let late_files: Vec<PathBuf> = late.files(&folder).collect();
        for file in &late_files {
            fs::write(file, b"late").unwrap();
        }
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(folder.join(late.file()))
            .unwrap();
        remove_from(&folder, &[1, 2]).unwrap();
        assert!(discard_leftovers(late_files).is_err(), "the held copy went");

        // Restarted while the late copy is still held: never listed, left for the next sweep.
        let (ids, files) = restarted(&folder);
        assert_eq!(ids, Vec::<u64>::new(), "entries back after a restart");
        assert_eq!(files, ["3.png"], "files left after a restart");

        drop(held);
        let (ids, files) = restarted(&folder);
        assert_eq!(ids, Vec::<u64>::new(), "entries back after a restart");
        assert_eq!(files, Vec::<String>::new(), "files left after a restart");
        let index: Vec<Entry> =
            serde_json::from_slice(&fs::read(folder.join("index.json")).unwrap()).unwrap();
        assert!(index.is_empty(), "entries in the index on disk: {index:?}");
        assert!(TEXT.lock().unwrap().is_empty(), "text kept after a restart");

        // An index that will not read is rebuilt from the copies, all gone.
        fs::write(folder.join("index.json"), b"{").unwrap();
        let (ids, files) = restarted(&folder);
        assert_eq!(ids, Vec::<u64>::new(), "entries rebuilt from erased copies");
        assert_eq!(files, Vec::<String>::new(), "files left after a restart");
        let _ = fs::remove_dir_all(&root);
    }

    /// A history folder in a new temporary root, holding copy 1 from `chrome` and the index that lists it.
    fn named(test: &str) -> (PathBuf, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("keenshot-history-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let folder = root.join("history");
        for dir in [&folder, &projects_of(&folder)] {
            fs::create_dir_all(dir).unwrap();
        }
        let named = Entry {
            name: "1.png".into(),
            app: "chrome".into(),
            ..entry(1)
        };
        fs::write(folder.join(named.file()), b"copy").unwrap();
        *INDEX.lock().unwrap() = Some(vec![named]);
        save(&folder).unwrap();
        (root, folder)
    }

    #[test]
    fn an_index_held_for_a_moment_is_read_again() {
        use std::os::windows::fs::OpenOptionsExt;
        let _shared = shared();
        let (root, folder) = named("held");
        // Held for a moment, as a sync client or an antivirus does at sign-in.
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(folder.join("index.json"))
            .unwrap();
        let release = thread::spawn(move || {
            thread::sleep(std::time::Duration::from_millis(500));
            drop(held);
        });
        let (ids, _) = restarted(&folder);
        release.join().unwrap();
        assert_eq!(ids, [1]);
        assert_eq!(
            with(|entries| entries[0].app.clone()),
            "chrome",
            "an index held for a moment was rebuilt from the copies"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_index_that_will_not_read_is_set_aside_before_any_save() {
        let _shared = shared();
        let (root, folder) = named("aside");
        fs::write(folder.join("index.json"), b"{").unwrap();
        let (ids, _) = restarted(&folder);
        assert_eq!(ids, [1], "the copy is read back");
        save(&folder).unwrap();
        // Out of the history folder, which `sweep` empties of what the index does not name.
        let aside: Vec<Vec<u8>> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|file| file.file_name().to_string_lossy().ends_with(".bad"))
            .map(|file| fs::read(file.path()).unwrap())
            .collect();
        assert_eq!(
            aside,
            [b"{".to_vec()],
            "the unreadable index was not set aside: the next save wrote over it"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_index_set_aside_goes_with_the_retention_and_the_clear() {
        let _shared = shared();
        let (root, folder) = named("aside-gone");
        let now = 100 * DAY_MS;
        let old = (now - 8 * DAY_MS) / 1000;
        let recent = (now - DAY_MS) / 1000;
        for name in [
            format!("history-index.json.{old}.bad"),
            format!("history-index.json.{recent}.bad"),
            format!("settings.json.{old}.bad"),
        ] {
            fs::write(root.join(name), b"{").unwrap();
        }
        let left = || {
            let mut names: Vec<String> = fs::read_dir(&root)
                .unwrap()
                .flatten()
                .map(|file| file.file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".bad"))
                .collect();
            names.sort();
            names
        };
        discard_aside(&folder, 7, now).unwrap();
        assert_eq!(
            left(),
            [
                format!("history-index.json.{recent}.bad"),
                format!("settings.json.{old}.bad")
            ],
            "an index set aside outlived the retention"
        );
        // As `clear` does.
        discard_aside(&folder, 0, now).unwrap();
        assert_eq!(
            left(),
            [format!("settings.json.{old}.bad")],
            "an index set aside outlived a cleared history"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_index_set_aside_that_will_not_go_is_not_queued_again_at_each_prune() {
        let _shared = shared();
        let (root, folder) = named("aside-stuck");
        // A folder under that name: `remove_file` refuses it, as it would a held file.
        let stuck = root.join("history-index.json.1.bad");
        fs::create_dir_all(&stuck).unwrap();
        for _ in 0..2 {
            assert!(
                discard_aside(&folder, 0, DAY_MS).is_err(),
                "the failure was not told"
            );
        }
        // A later sweep must not retry a stale path outside its fresh inventory.
        fs::remove_dir(&stuck).unwrap();
        fs::write(&stuck, b"replacement").unwrap();
        sweep(&folder).unwrap();
        assert_eq!(fs::read(&stuck).unwrap(), b"replacement");
        discard_aside(&folder, 0, DAY_MS).unwrap();
        assert!(!stuck.exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// Entries 1 to 3, the newest last, with their text: 1 from `chrome`, 2 from `Code`, 3 a video.
    fn searched() -> (Vec<Entry>, BTreeMap<u64, Text>) {
        let read = |lines: &[&str]| Text {
            lines: lines.iter().map(|line| line.to_string()).collect(),
            masked: lines
                .iter()
                .map(|line| sensitive::redact_text(line, &sensitive::Kind::ALL).0)
                .collect(),
        };
        let entries = vec![
            Entry {
                app: "chrome".into(),
                ..entry(1)
            },
            Entry {
                app: "Code".into(),
                ..entry(2)
            },
            Entry {
                kind: Kind::Video,
                app: "chrome".into(),
                ..entry(3)
            },
        ];
        let text = BTreeMap::from([
            (
                1,
                read(&["Résumé de la réunion", "Erreur 0x8007 0005 : accès refusé"]),
            ),
            (
                2,
                read(&["Token sk-KeenShotTest4f9a2b7c1d8e", "ERREUR de build"]),
            ),
        ]);
        (entries, text)
    }

    fn found(query: &str, program: Option<&str>, masked: bool) -> Vec<Hit> {
        let (entries, text) = searched();
        search_in(&entries, &text, query, program, masked)
            .map(|(_, hit)| hit)
            .collect()
    }

    fn ids(hits: &[Hit]) -> Vec<u64> {
        hits.iter().map(|hit| hit.id).collect()
    }

    #[test]
    fn a_value_the_ocr_cut_in_two_is_found_whole() {
        assert_eq!(
            found("0x80070005", None, false),
            [Hit {
                id: 1,
                line: "Erreur 0x8007 0005 : accès refusé".into(),
                bold: Some([7, 18]),
            }]
        );
    }

    #[test]
    fn every_word_must_be_found_in_one_line_or_another() {
        assert_eq!(ids(&found("réunion refusé", None, false)), [1]);
        assert_eq!(ids(&found("réunion build", None, false)), Vec::<u64>::new());
    }

    #[test]
    fn case_and_accents_are_ignored_newest_first() {
        let hits = found("erreur", None, false);
        assert_eq!(ids(&hits), [2, 1]);
        assert_eq!(hits[0].bold, Some([0, 6]), "ERREUR");
        assert_eq!(ids(&found("ACCES", None, false)), [1]);
        let hits = found("resume", None, false);
        assert_eq!(hits[0].line, "Résumé de la réunion");
        assert_eq!(hits[0].bold, Some([0, 6]));
        // The excerpt is the first line with the first word, the bold that word in it.
        let hits = found("refusé erreur", None, false);
        assert_eq!(hits[0].line, "Erreur 0x8007 0005 : accès refusé");
        assert_eq!(hits[0].bold, Some([27, 33]));
    }

    #[test]
    fn a_masked_value_is_never_found_by_an_agent() {
        assert_eq!(ids(&found("sk-KeenShotTest", None, false)), [2]);
        assert_eq!(
            found("sk-KeenShotTest", None, true),
            Vec::<Hit>::new(),
            "the agent cannot find the key by typing it"
        );
        let hits = found("token", None, true);
        assert_eq!(ids(&hits), [2]);
        assert!(!hits[0].line.contains("KeenShotTest"), "{}", hits[0].line);
        assert_eq!(hits[0].bold, Some([0, 5]));
    }

    #[test]
    fn a_program_alone_gives_all_its_captures_without_an_excerpt() {
        assert_eq!(
            found("", Some("chrome"), false),
            [3, 1].map(|id| Hit {
                id,
                line: String::new(),
                bold: None,
            })
        );
        assert_eq!(ids(&found("erreur", Some("code"), false)), [2]);
        assert_eq!(
            ids(&found("erreur", Some("notepad"), false)),
            Vec::<u64>::new()
        );
    }

    #[test]
    fn keeps_the_text_read_in_an_image() {
        let image = image::load_from_memory(include_bytes!("../fixtures/ocr.png"))
            .unwrap()
            .to_rgba8();
        let text = text_of(&ocr::read(&image, None).unwrap());
        assert_eq!(text.lines, ["Capture the text", "of any screen 2026"]);
        assert_eq!(text.masked, text.lines, "nothing sensitive to mask");
    }
}
