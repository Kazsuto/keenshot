//! The capture history: a private copy of each capture (PNG) and recording (its MP4 or GIF), kept in KeenShot's data folder for the number
//! of days the settings say, apart from the captures folder. Restoring a copy brings the capture back as a
//! thumbnail even when its saved file is gone. The band that shows it is `History.tsx`.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::{editor, settings, shell, surfaces, thumbs};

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
    /// Size of the copy on disk.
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
}

impl Entry {
    /// An entry taken now.
    fn new(kind: Kind, name: String, duration_ms: Option<u64>) -> Self {
        Entry {
            id: now_id(),
            name,
            kind,
            bytes: 0,
            duration_ms,
            agent: false,
            recovered: false,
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
}

/// What the band shows, newest first.
#[derive(Serialize)]
pub struct View {
    /// False when the settings keep no history.
    enabled: bool,
    entries: Vec<Entry>,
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

fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(crate::text)?
        .join("history"))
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
    run(INDEX.lock().unwrap().get_or_insert_with(Vec::new))
}

/// Reads the index, drops what the retention no longer keeps and the files no entry names (a capture cut
/// short by a crash), and lets the pages load the copies.
pub fn init(app: &AppHandle) {
    let Ok(folder) = folder(app) else {
        return;
    };
    let read: Vec<Entry> = match fs::read_to_string(folder.join("index.json")) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            // Read back from the copies rather than lose them all to an index that will not read.
            eprintln!("history index: {error}");
            rebuilt(app, &folder)
        }),
        // Missing, locked or unreadable, the index may still have had copies: read them back rather than clean them
        // all away. A folder without copies gives none.
        Err(error) => {
            if error.kind() != ErrorKind::NotFound {
                eprintln!("history index: {error}");
            }
            rebuilt(app, &folder)
        }
    };
    // In the order of the ids, as `insert` keeps it: an index written by 0.3.1 may not be.
    let mut read = read;
    read.sort_by_key(|entry| entry.id);
    LAST.store(read.last().map_or(0, |entry| entry.id), Ordering::SeqCst);
    *INDEX.lock().unwrap() = Some(read);
    prune(app);
    let kept: HashSet<String> = with(|entries| {
        entries
            .iter()
            .map(Entry::file)
            .chain(["index.json".into()])
            .collect()
    });
    for file in fs::read_dir(&folder).into_iter().flatten().flatten() {
        if !file
            .file_name()
            .to_str()
            .is_some_and(|name| kept.contains(name))
        {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// The entries the copies in `folder` stand for, oldest first, named after their copy: what is left when the index is lost.
/// An image whose agent's file is still there was an agent's; any other may have been.
fn rebuilt(app: &AppHandle, folder: &Path) -> Vec<Entry> {
    let agents = crate::agent::folder(app).ok();
    let mut entries: Vec<Entry> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| {
            let path = file.path();
            let id = path.file_stem()?.to_str()?.parse().ok()?;
            let kind = match path.extension()?.to_str()? {
                "png" => Kind::Image,
                "mp4" => Kind::Video,
                "gif" => Kind::Gif,
                _ => return None,
            };
            let bytes = file.metadata().map_or(0, |meta| meta.len());
            let name = file.file_name().to_string_lossy().into_owned();
            let agent = agents
                .as_ref()
                .is_some_and(|agents| agents.join(&name).is_file());
            Some(Entry {
                id,
                name,
                kind,
                bytes,
                duration_ms: None,
                agent,
                recovered: !agent,
            })
        })
        .collect();
    entries.sort_by_key(|entry| entry.id);
    entries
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
    too_old(id, settings::get(app).history_days, now())
}

fn too_old(id: u64, days: u16, now: u64) -> bool {
    days == 0 || id < now.saturating_sub(days as u64 * DAY_MS)
}

/// Drops the copies the retention no longer keeps: all of them when the history is off.
pub fn prune(app: &AppHandle) {
    let gone = with(|entries| expired(entries, settings::get(app).history_days, now()));
    if !gone.is_empty() {
        if let Err(error) = remove(app, &gone) {
            eprintln!("history prune: {error}");
        }
    }
}

/// Writes the index next to the copies, under the index's lock: two captures kept at once would
/// otherwise write the same `.part` file together.
fn save(app: &AppHandle) -> Result<(), String> {
    let path = folder(app)?.join("index.json");
    with(|entries| crate::write_whole(&path, &serde_json::to_vec(entries).map_err(crate::text)?))
}

fn changed(app: &AppHandle) {
    let _ = app.emit("history:changed", ());
}

/// Keeps a copy of a capture named `name`, unless the history is off. Encoded on a thread of its own:
/// the capture's thumbnail, copy and file do not wait for it. `png`, a PNG of the image written already, is
/// copied instead; the image is encoded if that copy fails.
pub fn record(app: &AppHandle, image: Arc<RgbaImage>, name: String, png: Option<PathBuf>) {
    let entry = Entry::new(Kind::Image, name, None);
    keep(app, entry, move |app, path| {
        match png.map(|file| crate::link_or_copy(&file, path)) {
            Some(Ok(_)) => Ok(()),
            _ => thumbs::write(app, &image, path),
        }
    });
}

/// Keeps a copy of a recording's file, a video or a GIF, of `duration_ms`, unless the history is off; `agent` marks
/// an agent's.
pub fn record_file(app: &AppHandle, file: PathBuf, name: String, duration_ms: u64, agent: bool) {
    let kind = if file.extension().is_some_and(|extension| extension == "gif") {
        Kind::Gif
    } else {
        Kind::Video
    };
    keep(
        app,
        Entry {
            agent,
            ..Entry::new(kind, name, Some(duration_ms))
        },
        move |_, path| crate::link_or_copy(&file, path),
    );
}

/// Keeps a copy of an agent's capture `id`, its PNG `file`, marked as an agent's, unless the history is off.
pub fn record_agent(app: &AppHandle, id: u64, file: PathBuf, name: String) {
    let entry = Entry {
        id,
        agent: true,
        ..Entry::new(Kind::Image, name, None)
    };
    keep(app, entry, move |_, path| crate::link_or_copy(&file, path));
}

/// Writes a copy of `entry` with `write` on a thread of its own, then adds it, unless the history is off.
fn keep(
    app: &AppHandle,
    entry: Entry,
    write: impl FnOnce(&AppHandle, &Path) -> Result<(), String> + Send + 'static,
) {
    if settings::get(app).history_days == 0 {
        return;
    }
    let clears = CLEARS.load(Ordering::SeqCst);
    let app = app.clone();
    thread::spawn(move || {
        let written = folder(&app).and_then(|folder| {
            let path = folder.join(entry.file());
            fs::create_dir_all(&folder).map_err(crate::text)?;
            write(&app, &path)?;
            Ok((
                fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0),
                path,
            ))
        });
        match written {
            Ok((bytes, path)) => {
                // Checked under the index's lock, which `clear` takes after counting itself.
                let added = with(|entries| {
                    let added = CLEARS.load(Ordering::SeqCst) == clears;
                    if added {
                        insert(entries, Entry { bytes, ..entry });
                    }
                    added
                });
                if !added {
                    if let Err(error) = fs::remove_file(&path) {
                        eprintln!("history copy after clearing: {error}");
                    }
                    return;
                }
                prune(&app);
                if let Err(error) = save(&app) {
                    eprintln!("history index: {error}");
                }
                changed(&app);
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
    let folder = folder(app)?;
    let ids: HashSet<u64> = ids.iter().copied().collect();
    let gone: Vec<Entry> = with(|entries| {
        let (gone, kept) = entries.drain(..).partition(|entry| ids.contains(&entry.id));
        *entries = kept;
        gone
    });
    let mut stuck = Vec::new();
    let mut failed = None;
    for entry in gone {
        match fs::remove_file(folder.join(entry.file())) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                failed = Some(format!("{}: {error}", entry.file()));
                stuck.push(entry);
            }
            _ => {}
        }
    }
    if !stuck.is_empty() {
        with(|entries| {
            entries.extend(stuck);
            entries.sort_by_key(|entry| entry.id);
        });
    }
    if let Err(error) = save(app) {
        eprintln!("history index: {error}");
    }
    changed(app);
    failed.map_or(Ok(()), Err)
}

/// Empties the history, and the agents' captures and the feedback sent to agents with it. What will not go stays,
/// for another try, and the errors come back.
pub fn clear(app: &AppHandle) -> Result<(), String> {
    CLEARS.fetch_add(1, Ordering::SeqCst);
    let all = with(|entries| entries.iter().map(|entry| entry.id).collect::<Vec<_>>());
    let failed: Vec<String> = [
        remove(app, &all),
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
    prune(app);
    Ok(View {
        enabled: settings::get(app).history_days > 0,
        entries: with(|entries| entries.iter().rev().cloned().collect()),
    })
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

pub(crate) fn decode(path: &PathBuf) -> Result<RgbaImage, String> {
    Ok(image::open(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .into_rgba8())
}

pub fn act(app: &AppHandle, action: Action, id: u64) -> Result<(), String> {
    crate::commands::trace(format_args!("history {action:?} {id}"));
    let (path, entry) = find(app, id)?;
    let recording = entry.kind != Kind::Image;
    if recording && matches!(action, Action::Annotate | Action::Pin) {
        return Err("not for a recording".into());
    }
    match action {
        // A thumbnail again, as if the capture had just been taken; the band stays open for more.
        // A copy of its own: the history may drop its copy while the thumbnail is still there.
        Action::Restore if recording => thumbs::restore_recording(app, &path, &entry.name)?,
        Action::Restore => thumbs::restore(app, decode(&path)?, entry.name),
        Action::Annotate => editor::open(
            app,
            editor::Image::File(path),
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
mod tests {
    use super::*;

    fn entry(id: u64) -> Entry {
        Entry {
            id,
            name: String::new(),
            kind: Kind::Image,
            bytes: 0,
            duration_ms: None,
            agent: false,
            recovered: false,
        }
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
}
