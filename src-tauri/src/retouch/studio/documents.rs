use crate::clean::Clean;
use crate::history::Links;
use crate::retouch::*;
pub use crate::video_project::shelf::Entry;
use crate::video_project::{
    delivery::{Gif, Movie, Rate, Size},
    drawings,
    editing::{Change, EditView, Editor},
    guide,
    reframe::Reframe,
    shelf::Draft,
    sounds,
    storage::Storage,
    suggestions, waits, Project, WorkingCopy,
};
mod note;
mod playback;
mod player;
mod print;
mod voice;
pub use playback::portion;
pub use player::{control, Order};
pub use print::sheet;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};
use windows::core::GUID;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Open {
    Pick,
    Library(String),
    History(u64),
    Draft(String),
    Recent(String),
    Locate(String),
    Forget(String),
    Delete(String),
}

/// A track of the take, by its stream, or an added sound, by its place.
#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Heard {
    Track(u32),
    Sound(usize),
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Info,
    Edit {
        preview: String,
        change: Change,
    },
    Save,
    SaveAs,
    Keep,
    Discard,
    Reconnect,
    Export {
        gif: bool,
        close: Option<bool>,
    },
    /// The guide as the page shows it: one PDF, or a folder with its words in Markdown and its pictures.
    ExportGuide {
        preview: String,
        pdf: bool,
    },
    /// Makes the files of a note and keeps them until the film changes: the page shows them before they leave. It ends like
    /// `FindWaits`.
    PackNote {
        preview: String,
        note: note::Note,
    },
    /// Writes in a new folder the files the page has just shown.
    ExportNote {
        token: String,
    },
    /// The export that runs leaves nothing.
    CancelExport,
    /// Ends what looks or listens through the take, and leaves an export alone.
    CancelSearch,
    Reveal,
    /// Whether this PC writes the MP4 as it is set, and at what weight. It ends like `FindWaits`.
    CheckExport {
        preview: String,
    },
    /// Looks for the waits of the whole take. `CancelSearch` or an edit ends it.
    FindWaits {
        preview: String,
    },
    /// Looks for the silences of the whole take, like `FindWaits`.
    FindPauses {
        preview: String,
    },
    /// Listens to a whole voice for what would make it cleaner, and changes nothing. It ends like `FindWaits`.
    MeasureVoice {
        preview: String,
        voice: Heard,
    },
    /// Asks for a file of sound and keeps what it plays in the draft. The page then says where, like for a drawing.
    AddSound,
    /// Listens to the microphone while the page plays the film from `at`.
    RecordVoice {
        preview: String,
        at: i64,
    },
    /// Ends it and keeps what was said since the film started, at `from` on the clock of the packets. It answers like
    /// `AddSound`. When there was something to keep, a refusal leaves it there for another try.
    KeepVoice {
        from: i64,
    },
    /// Ends it and keeps nothing.
    DropVoice,
    /// The picture of the film at this time, on the clipboard.
    Copy {
        preview: String,
        at: i64,
    },
}

/// What an export makes, and from which settings: dimensions and approximate weight in bytes.
#[derive(Serialize, Clone, Copy)]
struct Outcome<T> {
    set: T,
    size: (u32, u32),
    bytes: u64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct View {
    edit: EditView,
    name: String,
    size: (u32, u32),
    tracks: usize,
    recovered: bool,
    /// It opened without some of its drawings: they were gone.
    lost: bool,
    /// Its last edits could not be read: an older version opened.
    older: bool,
    undrawn: bool,
    read_only: bool,
    preview: Option<String>,
    destination: Option<PathBuf>,
    saved: Option<PathBuf>,
    mp4: Option<Outcome<Movie>>,
    gif: Option<Outcome<Gif>>,
    /// Frames per second of the film, before an export leaves any out.
    fps: u32,
    /// Of the picture of the MP4, in thousands of bits per second.
    kbps: u32,
    /// `CheckExport` has answered for the MP4 as it is set.
    checked: bool,
    /// Its rate and its weight come from passages of the film, not from the most its settings allow.
    advised: bool,
    /// This PC doesn't write that MP4, but these.
    instead: Option<Vec<Movie>>,
    exported: Option<PathBuf>,
    /// The project changed while that file was made: only in the answer of its export.
    outdated: bool,
    /// What a search has just found, in the source, when the project has something else: only in its answer.
    found: Option<Vec<std::ops::Range<i64>>>,
    /// What would make the voice just listened to cleaner: only in that answer.
    measured: Option<Clean>,
    /// The record of a sound that has just come in, and how long it is: only in the answer that brings it.
    added: Option<(String, i64)>,
    /// The files of a note, to be shown: only in the answer that makes them.
    packed: Option<note::Packing>,
}

/// What an export makes.
#[derive(Clone, Copy, PartialEq)]
enum Making {
    Movie,
    Gif,
    Guide,
    Note,
}

/// What this PC makes of the MP4 of the film shown under `preview`, for one size, one rate and one care.
#[derive(Clone)]
struct Check {
    preview: Option<String>,
    of: ((u32, u32), u32, u32),
    /// Bits per second the pictures take, when they could be tried. Or what to ask for instead of a movie it refuses.
    answer: Result<Option<u32>, Vec<Movie>>,
}

#[derive(Clone)]
struct Session {
    label: String,
    origin: Option<PathBuf>,
    draft: u128,
    project: Arc<Project>,
    editor: Arc<Editor>,
    source: Arc<RwLock<Option<WorkingCopy>>>,
    playback: Arc<playback::Playback>,
    screen: Arc<player::Screen>,
    png: Arc<Vec<u8>>,
    // Anything that changes the document takes the next number first.
    edits: Arc<AtomicU64>,
    /// The number of the export allowed to publish.
    export: Arc<AtomicU64>,
    /// Held by an export for as long as it reads the source.
    rendering: Arc<Mutex<()>>,
    /// Held by each edit on its way. An export gives its file a name while there is none.
    landing: Arc<RwLock<()>>,
    /// The film it reads, as it was asked for, and what it makes of it. The edits go on without it.
    exporting: Option<(Arc<Project>, Making)>,
    /// An edit ended it.
    outrun: bool,
    /// The number of the only check that goes on.
    checking: Arc<AtomicU64>,
    checks: Vec<Check>,
    /// The files of a note as the page shows them. An edit of the film drops them.
    note: Option<Arc<note::Packed>>,
    view: View,
}

impl Session {
    /// The files it reads stay where they are until this is given back.
    fn unread(&self) -> std::sync::MutexGuard<'_, ()> {
        self.rendering
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Ends the export when `next` hides more than its film does. A guide ends at any change of its own or of the
    /// film, a note at any change of the film: what the user has just taken out must not leave with them.
    fn protect(&mut self, next: &Project) {
        let Some((film, making)) = &self.exporting else {
            return;
        };
        let ends = match making {
            Making::Movie => next.hides_more(film) || next.silences_more(film),
            Making::Gif => next.hides_more(film),
            Making::Guide => !next.same_film(film) || next.guide != film.guide,
            Making::Note => !next.same_film(film),
        };
        if ends {
            self.export.fetch_add(1, Ordering::SeqCst);
            self.outrun = true;
        }
    }

    /// The movie the settings ask for, and what its answer is about.
    fn asked(&self) -> (Movie, ((u32, u32), u32, u32)) {
        let movie = self.project.movie.unwrap_or_default();
        let fps = self.screen.fps.load(Ordering::SeqCst).max(1);
        let of = (
            movie.size(self.project.film()),
            movie.fps(fps),
            movie.care(),
        );
        (movie, of)
    }

    fn answer(&self) -> Option<&Result<Option<u32>, Vec<Movie>>> {
        let (_, of) = self.asked();
        let known = |check: &&Check| check.of == of && check.preview == self.view.preview;
        self.checks.iter().find(known).map(|check| &check.answer)
    }

    /// Bits per second the pictures of the movie should take, and the steady care that gives them: none when the film
    /// would take more than the rate its settings allow.
    fn rate(&self) -> (u32, Option<u32>) {
        let (movie, (size, fps, care)) = self.asked();
        let most = movie.rate(size, fps);
        match self.answer() {
            Some(Ok(Some(spent))) if *spent <= most => {
                let steady = matches!(movie.rate, Rate::Quality(_)).then_some(care);
                (*spent, steady)
            }
            _ => (most, None),
        }
    }
}

// Serialize admission, index changes and retirement on background threads.
// Destruction and tile reads must never wait for I/O on the UI thread.
static OPERATIONS: Mutex<()> = Mutex::new(());
static WINDOWS: Mutex<Vec<Session>> = Mutex::new(Vec::new());

fn profile<T>(
    app: &AppHandle,
    run: impl FnOnce(Storage<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let (data, temp) = settings::roots(app)?;
    let _operation = OPERATIONS.lock().map_err(text)?;
    run(Storage {
        data: &data,
        temp: &temp,
    })
}

fn choose(window: &WebviewWindow, save: bool) -> Result<Option<PathBuf>, String> {
    if save {
        return shell::pick_folder(
            window,
            window.app_handle().path().video_dir().map_err(text)?,
        );
    }
    #[cfg(not(test))]
    return shell::pick_video_project(window.hwnd().map_err(text)?.0 as isize);
    #[cfg(test)]
    shell::trial_selection(window, "pick.txt")
}

fn choose_sound(window: &WebviewWindow) -> Result<Option<PathBuf>, String> {
    #[cfg(not(test))]
    return shell::pick_sound(window.hwnd().map_err(text)?.0 as isize);
    #[cfg(test)]
    shell::trial_selection(window, "pick.txt")
}

pub fn descriptor(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("project.json"))
}

fn folder(path: &Path) -> Result<&Path, String> {
    path.parent()
        .filter(|_| descriptor(path))
        .ok_or_else(|| "select project.json".into())
}

pub fn list(app: &AppHandle) -> Result<Vec<Entry>, String> {
    profile(app, |store| store.entries())
}

pub fn open(window: &WebviewWindow, request: Open) -> Result<(), String> {
    let app = window.app_handle();
    match request {
        Open::Pick => {
            if let Some(path) = choose(window, false)? {
                open_file(app, path)?
            }
        }
        Open::Library(name) if window.label() == "library" => {
            if name.contains(['/', '\\', ':']) || !shell::has_extension(Path::new(&name), &["mp4"])
            {
                return Err("invalid library video".into());
            }
            open_file(app, settings::folder(app)?.join(name))?;
        }
        Open::Library(_) => return Err("library only".into()),
        Open::History(id) if window.label() == "history" => {
            if crate::record::busy() {
                return Err("recording".into());
            }
            profile(app, |store| {
                let (path, links) = crate::history::video(app, id)?;
                let latest = links.project.map(|project| store.latest(&project));
                if let Some(entry) = latest.transpose()?.flatten() {
                    if entry.bytes.is_some() {
                        return resume(app, &store, entry.id.parse().map_err(text)?);
                    }
                    let (source, _lock) = store.recent(&entry.id, None)?;
                    return receive(app, &store, &source, Some(&entry.id));
                }
                let folder = path.parent().ok_or("missing history")?;
                let draft = import(&store, folder, id, &history(app))?;
                present(app, store.resume(draft)?, None, format!("{id}.mp4"))
            })?;
        }
        Open::History(_) => return Err("history only".into()),
        Open::Draft(id) => {
            if crate::record::busy() {
                return Err("recording".into());
            }
            take(app, id.parse().map_err(text)?)?;
        }
        Open::Forget(id) => profile(app, |store| store.forget(&id))?,
        Open::Delete(id) => {
            // The take being recorded looks interrupted too.
            if crate::record::busy() {
                return Err("recording".into());
            }
            profile(app, |store| {
                let id = id.parse().map_err(text)?;
                let copy = store.recovered(id);
                store.delete_take(id)?;
                // An open copy no longer has a take behind it.
                let mut windows = WINDOWS.lock().map_err(text)?;
                for session in windows.iter_mut().filter(|s| s.draft == copy) {
                    session.view.recovered = false;
                }
                Ok(())
            })?;
        }
        Open::Recent(id) => recent(app, &id, None)?,
        Open::Locate(id) => {
            if let Some(path) = choose(window, false)? {
                recent(app, &id, Some(folder(&path)?))?
            }
        }
    }
    Ok(())
}

fn recent(app: &AppHandle, id: &str, moved: Option<&Path>) -> Result<(), String> {
    profile(app, |store| {
        let (source, _lock) = store.recent(id, moved)?;
        receive(app, &store, &source, Some(id))
    })
}

pub fn open_file(app: &AppHandle, path: PathBuf) -> Result<(), String> {
    profile(app, |store| {
        if descriptor(&path) {
            return receive(app, &store, folder(&path)?, None);
        }
        if !shell::has_extension(&path, &["mp4"]) {
            return Err("unsupported import".into());
        }
        let parent = path.parent().ok_or("missing video folder")?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("invalid video name")?;
        let id = store.import(parent, name)?;
        present(app, store.resume(id)?, None, name.to_string())
    })
}

/// Every way to reopen a saved project goes through here: whatever the way, the history goes on with the draft.
fn receive(
    app: &AppHandle,
    store: &Storage<'_>,
    source: &Path,
    previous: Option<&str>,
) -> Result<(), String> {
    if let Some(session) = existing(|s| {
        s.origin
            .as_ref()
            .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(source.as_os_str()))
    })? {
        return show(app, session);
    }
    let (id, copy) = admit(store, source, previous, &history(app))?;
    let name = source
        .file_name()
        .ok_or("invalid folder")?
        .to_string_lossy()
        .into_owned();
    present(
        app,
        Draft {
            id,
            copy,
            recovered: false,
            older: false,
        },
        Some(source.to_owned()),
        name,
    )
}

type Relink<'a> = &'a dyn Fn(u64, &mut Links) -> bool;
type History<'a> = &'a dyn Fn(Relink) -> Result<(), String>;

fn history(app: &AppHandle) -> impl Fn(Relink) -> Result<(), String> + '_ {
    move |change| crate::history::relink(app, change)
}

/// The links hold until KeenShot quits even when they cannot be written, and no project waits for them.
fn link(history: History, change: Relink) {
    if let Err(error) = history(change) {
        eprintln!("video history update failed: {error}");
    }
}

/// A private draft of the recording of a history entry.
fn import(
    store: &Storage<'_>,
    folder: &Path,
    entry: u64,
    history: History,
) -> Result<u128, String> {
    let draft = store.import(folder, &format!("{entry}.mp4"))?;
    link(history, &|id, links| {
        id == entry && {
            *links = Links {
                project: Some(draft.to_string()),
                saved: None,
            };
            true
        }
    });
    Ok(draft)
}

/// A private draft of a saved project.
fn admit(
    store: &Storage<'_>,
    source: &Path,
    previous: Option<&str>,
    history: History,
) -> Result<(u128, WorkingCopy), String> {
    let (id, copy) = store.receive(source)?;
    if let Some(from) = enlist(store, source, &copy.read, previous) {
        if let Err(error) = store.add_origin(id, &from) {
            drop(copy);
            store.abandon(id)?;
            return Err(error);
        }
        let drafted = |id| store.drafted(id).unwrap_or(false);
        link(history, &|_, links| links.reopened(&from, id, drafted));
    }
    Ok((id, copy))
}

/// Puts a saved project first on the shelf, and returns its id there.
fn enlist(
    store: &Storage<'_>,
    source: &Path,
    project: &Project,
    previous: Option<&str>,
) -> Option<String> {
    // Opening a checked descriptor is also the recovery path when the
    // recent index is unavailable. The private copy is already durable.
    store
        .remember(source, project, previous, None)
        .inspect_err(|error| eprintln!("video recent update failed: {error}"))
        .ok();
    store
        .known(source, project, previous)
        .inspect_err(|error| eprintln!("video recent list unavailable: {error}"))
        .ok()
        .flatten()
}

fn reconnect(
    store: &Storage<'_>,
    id: u128,
    source: &Path,
    project: &Project,
    history: History,
) -> Result<(), String> {
    if let Some(from) = enlist(store, source, project, None) {
        store.add_origin(id, &from)?;
        // Only the entry on this very draft: the project it came from is now at `source`.
        link(history, &|_, links| {
            links.project == Some(id.to_string()) && {
                links.saved = Some(from.clone());
                true
            }
        });
    }
    Ok(())
}

/// Saves a draft as a project of its own. The history leaves the older version first, so that a stop at any point
/// cannot bring it back.
fn publish(
    store: &Storage<'_>,
    id: u128,
    project: &Project,
    parent: &Path,
    history: History,
) -> Result<Option<PathBuf>, String> {
    let origins = store.origins(id)?;
    link(history, &|_, links| links.publishing(&origins, id));
    let unlisted = save(store, id, project, parent)?;
    link(history, &|_, links| links.published(id));
    Ok(unlisted)
}

/// The history first: a stop in between leaves the entry on the saved project, and the draft in Video projects.
fn discard(store: &Storage<'_>, id: u128, history: History) -> Result<(), String> {
    let before = std::cell::RefCell::new(Vec::new());
    // A draft already saved under its id gives way to that project.
    if !store.listed(id).unwrap_or(false) {
        link(history, &|entry, links| {
            let old = links.clone();
            let changed = links.discarded(id);
            if changed {
                before.borrow_mut().push((entry, old));
            }
            changed
        });
    }
    let result = store.abandon(id);
    if result.is_err() && store.drafted(id).unwrap_or(true) {
        // Refused before it began: the draft is still the latest version.
        let before = before.into_inner();
        link(history, &|entry, links| {
            let old = before.iter().find(|(id, _)| *id == entry);
            old.is_some_and(|(_, old)| {
                *links = old.clone();
                true
            })
        });
    }
    result
}

pub fn take(app: &AppHandle, id: u128) -> Result<(), String> {
    profile(app, |store| resume(app, &store, id))
}

fn resume(app: &AppHandle, store: &Storage<'_>, id: u128) -> Result<(), String> {
    let id = store.recovered(id);
    if let Some(session) = existing(|s| s.draft == id)? {
        return show(app, session);
    }
    present(app, store.resume(id)?, None, id.to_string())
}

fn existing(matches: impl Fn(&Session) -> bool) -> Result<Option<Session>, String> {
    let mut session = WINDOWS
        .lock()
        .map_err(text)?
        .iter()
        .find(|s| !s.view.read_only && matches(s))
        .cloned();
    if let Some(other) = &mut session {
        other.view.read_only = true;
    }
    Ok(session)
}

/// The film's first picture as the export shows it, the film's frame rate, and whether the picture lacks the drawings.
type Poster = (Vec<u8>, u32, bool);

fn poster_for(copy: &WorkingCopy, project: &Project) -> Result<Poster, String> {
    poster_within(copy, project, POSTER)
}

/// Every project waits for this picture. A received one can hold a thousand drawings of the whole film: past `limit`,
/// the poster does without them, and the film keeps them.
const POSTER: Duration = Duration::from_secs(5);

fn poster_within(copy: &WorkingCopy, project: &Project, limit: Duration) -> Result<Poster, String> {
    let mut options = project.render_settings(None).0;
    if !options.drawings.is_empty() {
        let start = std::cell::OnceCell::new();
        let late = || start.get_or_init(Instant::now).elapsed() > limit;
        match picture(copy, project, options, 0, 960., late) {
            Err(error) if error == media::SUPERSEDED => {}
            other => return other.map(|(png, fps)| (png, fps, false)),
        }
        options = project.render_settings(None).0;
        options.drawings.clear();
        let (png, fps) = picture(copy, project, options, 0, 960., || false)?;
        return Ok((png, fps.max(media::MOVING), true));
    }
    let (png, fps) = picture(copy, project, options, 0, 960., || false)?;
    Ok((png, fps, false))
}

// The renderer itself composes stills, so protection cannot differ.
fn picture(
    copy: &WorkingCopy,
    project: &Project,
    options: media::ProjectTrial,
    at: i64,
    side: f64,
    cancelled: impl Fn() -> bool,
) -> Result<(Vec<u8>, u32), String> {
    let timeline = project.timeline()?;
    let (image, fps) = media::project_still(&copy.source, &timeline, options, at, cancelled)?;
    let scale = side / f64::from(image.width().max(image.height()));
    let png = crate::output::encode(
        &thumbs::scaled(&image, scale),
        crate::output::Format::Png,
        100,
    )?;
    Ok((png, fps))
}

fn present(
    app: &AppHandle,
    draft: Draft,
    origin: Option<PathBuf>,
    name: String,
) -> Result<(), String> {
    let (png, fps, undrawn) = poster_for(&draft.copy, &draft.copy.project)?;
    let p = draft.copy.project.clone();
    let folder = draft.copy.source.parent().ok_or("missing project")?;
    let editor = Editor::new(&p).over(suggestions::moments(folder, &p)?);
    let view = View {
        edit: editor.view(&p)?,
        name,
        size: p.size,
        tracks: p.audio.len(),
        recovered: draft.recovered,
        lost: draft.copy.lost,
        older: draft.older,
        undrawn,
        read_only: false,
        preview: None,
        // Changing preferences must never redirect an open document.
        destination: settings::get(app).project_folder,
        saved: None,
        mp4: None,
        gif: None,
        fps,
        kbps: 0,
        checked: false,
        advised: false,
        instead: None,
        exported: None,
        outdated: false,
        found: None,
        measured: None,
        added: None,
        packed: None,
    };
    show(
        app,
        Session {
            label: String::new(),
            origin,
            draft: draft.id,
            project: Arc::new(p),
            editor: Arc::new(editor),
            source: Arc::new(RwLock::new(Some(draft.copy))),
            playback: Arc::default(),
            screen: Arc::new(player::Screen::new(fps)),
            png: Arc::new(png),
            edits: Arc::default(),
            export: Arc::default(),
            rendering: Arc::default(),
            landing: Arc::default(),
            exporting: None,
            outrun: false,
            checking: Arc::default(),
            checks: Vec::new(),
            note: None,
            view,
        },
    )
}

fn token() -> Result<String, String> {
    Ok(format!("{:?}", GUID::new().map_err(text)?))
}

fn show(app: &AppHandle, mut session: Session) -> Result<(), String> {
    let label = format!("project-{}", token()?);
    session.label = label.clone();
    if session.view.read_only {
        session.screen = Arc::default();
        session.source = Arc::new(RwLock::new(None));
        session.playback = Arc::default();
        session.edits = Arc::default();
        session.export = Arc::default();
        session.rendering = Arc::default();
        session.exporting = None;
        session.note = None;
    }
    if !session.png.is_empty() {
        session.view.preview = Some(token()?);
    }
    WINDOWS.lock().map_err(text)?.push(session);
    create(app, &label).inspect_err(|_| closed(app, &label))
}

#[cfg(not(test))]
fn create(app: &AppHandle, label: &str) -> Result<(), String> {
    surfaces::open_plain(
        app,
        label,
        "retouch&project=1",
        SMALLEST,
        false,
        |_, room| {
            (
                SIZE.0.min(room.0).max(SMALLEST.0),
                SIZE.1.min(room.1).max(SMALLEST.1),
            )
        },
        closed,
    )
    .map_err(text)
}

#[cfg(test)]
fn create(app: &AppHandle, label: &str) -> Result<(), String> {
    let url = tauri::WebviewUrl::App(
        format!("index.html?surface=retouch&project=1&studio=1&id={label}").into(),
    );
    let window = tauri::WebviewWindowBuilder::new(app, label, url)
        .visible(false)
        .focused(false)
        .focusable(false)
        .skip_taskbar(true)
        .decorations(false)
        .resizable(false)
        .disable_drag_drop_handler()
        .data_directory(app.state::<PathBuf>().join("profile"))
        .inner_size(SIZE.0, SIZE.1)
        .build()
        .map_err(text)?;
    eprintln!("hidden {label} {}", window.hwnd().map_err(text)?.0 as isize);
    let (app, label) = (app.clone(), label.to_owned());
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            closed(&app, &label)
        }
    });
    Ok(())
}

fn closed(_: &AppHandle, label: &str) {
    WINDOWS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|s| s.label != label);
    voice::forget(label);
}

pub fn poster(label: &str, token: &str) -> Result<Vec<u8>, String> {
    // The asset handler runs off the UI thread. A grant must not be read
    // between a successful checkpoint and retirement of the old revision.
    let _operation = OPERATIONS.lock().map_err(text)?;
    let sessions = WINDOWS.lock().map_err(text)?;
    let s = sessions
        .iter()
        .find(|s| s.label == label && s.view.preview.as_deref() == Some(token))
        .ok_or("expired preview")?;
    if s.view.read_only
        && sessions.iter().any(|owner| {
            !owner.view.read_only && owner.draft == s.draft && owner.project != s.project
        })
    {
        return Err("expired project revision".into());
    }
    Ok(s.png.as_ref().clone())
}

fn with_session<T>(label: &str, run: impl FnOnce(&mut Session) -> T) -> Result<T, String> {
    let mut windows = WINDOWS.lock().map_err(text)?;
    let session = windows
        .iter_mut()
        .find(|s| s.label == label)
        .ok_or("closed project")?;
    Ok(run(session))
}

// The read-only window has its own decoded canvas. Retire that too, even
// when a decode or the initial info request is still in flight.
fn clear_posters(app: &AppHandle, draft: u128) -> Result<(), String> {
    let labels: Vec<_> = WINDOWS
        .lock()
        .map_err(text)?
        .iter_mut()
        .filter(|s| s.view.read_only && s.draft == draft)
        .map(|s| {
            s.png = Arc::default();
            s.view.preview = None;
            s.label.clone()
        })
        .collect();
    for label in labels {
        // A window can disappear during the write. Never skip the remaining
        // recipients or roll back an already committed edit on delivery error.
        if app.emit_to(label.as_str(), "poster-expired", ()).is_err() {
            if let Some(window) = app.get_webview_window(&label) {
                crate::report("close expired preview", window.destroy());
            }
        }
    }
    Ok(())
}

fn save(
    store: &Storage<'_>,
    id: u128,
    project: &Project,
    parent: &Path,
) -> Result<Option<PathBuf>, String> {
    let name = format!("KeenShot-{id}");
    store.save_current(id, project, parent, &name)?;
    // Publishing the folder commits the save. The private shelf is only
    // a convenience: if it fails, give the owner the durable entry point.
    let saved = parent.join(name);
    Ok(store
        .remember(&saved, project, None, Some(id))
        .err()
        .map(|_| saved.join("project.json")))
}

fn current(app: &AppHandle, label: &str) -> Result<Option<View>, String> {
    let settings = settings::get(app);
    with_session(label, |s| s.shown(&settings))
}

impl Session {
    /// The page also shows what an export would give. A film without settings of its own takes those of the recorded GIFs.
    fn shown(&mut self, settings: &settings::Settings) -> Option<View> {
        let s = self;
        let seconds = s.project.timeline().ok()?.duration() as f64 / SECOND as f64;
        let film = s.project.film();
        let fps = s.screen.fps.load(Ordering::SeqCst).max(1);
        let (movie, (size, ..)) = s.asked();
        let (options, levels) = s.project.render_settings(None);
        let sound = if options.voiced(&levels) {
            media::aac_bytes(2)
        } else {
            0
        };
        let (spent, _) = s.rate();
        // The one set by hand stays, even when the film can't take as much.
        let rate = match movie.rate {
            Rate::Kbps(rate) => rate,
            Rate::Quality(_) => spent / 1000,
        };
        (s.view.fps, s.view.kbps) = (fps, rate);
        s.view.checked = s.answer().is_some();
        s.view.advised = matches!(s.answer(), Some(Ok(Some(_))));
        s.view.instead = s.answer().and_then(|answer| answer.clone().err());
        s.view.mp4 = Some(Outcome {
            set: movie,
            size,
            bytes: (f64::from(spent / 8 + sound) * seconds) as u64,
        });
        let gif = s.project.gif.unwrap_or_else(|| Gif::of(settings));
        let size = media::fitted_width(film, gif.width.into());
        s.view.gif = Some(Outcome {
            set: gif,
            size,
            bytes: gif_weight(size, seconds, fps.min(gif.fps.into()), gif.optimize),
        });
        Some(s.view.clone())
    }
}

/// Asks this PC about the MP4 of a film as it is set. Nothing is written.
fn ask(session: &Session, source: &Path, stale: impl Fn() -> bool) -> Result<Check, String> {
    let (movie, of) = session.asked();
    let project = &session.project;
    let mut trial = project.render_settings(None).0;
    trial.movie = movie;
    trial.steady = Some(of.2);
    let spent = media::spent(source, &project.timeline()?, trial, of.1, &stale)
        .inspect_err(|error| eprintln!("weight of the export: {error}"));
    let answer = match spent {
        Ok(spent) => Ok(Some(spent)),
        Err(_) if stale() || media::writes(of.0, of.1) => Ok(None),
        Err(_) => {
            let fps = session.screen.fps.load(Ordering::SeqCst);
            let writes = |size, fps| !stale() && media::writes(size, fps);
            Err(movie.instead(project.film(), fps, writes))
        }
    };
    // What stopped it says nothing about the encoder.
    if stale() {
        return Err("cancelled".into());
    }
    Ok(Check {
        preview: session.view.preview.clone(),
        of,
        answer,
    })
}

/// Keeps an answer for as long as its picture shows.
fn learn(label: &str, check: Check) -> Result<(), String> {
    with_session(label, |s| {
        s.checks.push(check);
        s.checks.retain(|check| check.preview == s.view.preview);
    })
}

/// Asks once for each of the settings of the MP4.
fn check(label: &str, preview: &str) -> Result<(), String> {
    if with_session(label, |s| s.answer().is_some())? {
        return Ok(());
    }
    let session = with_session(label, |s| s.clone())?;
    let turn = session.checking.fetch_add(1, Ordering::SeqCst) + 1;
    let check = search(label, preview, |source, _, stale| {
        let other = || session.checking.load(Ordering::SeqCst) != turn;
        ask(&session, source, || stale() || other())
    })?;
    learn(label, check)
}

/// The film an export makes: the one of the page when the user asked, whatever comes next.
struct Frozen {
    session: Session,
    source: PathBuf,
    ticket: u64,
}

impl Frozen {
    fn stale(&self) -> bool {
        self.session.export.load(Ordering::SeqCst) != self.ticket
            || with_session(&self.session.label, |_| ()).is_err()
    }

    /// Whether the file can have its name now. An edit on its way that hides something ends the export, the others wait
    /// until then.
    fn landed(&self) -> Result<std::sync::RwLockWriteGuard<'_, ()>, String> {
        loop {
            let landed = self.session.landing.try_write();
            if self.stale() {
                return Err("cancelled".into());
            }
            match landed {
                Ok(landed) => return Ok(landed),
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

/// Runs an export of the film as it is now, and says whether the project changed meanwhile. The edits go on: one that
/// hides more than this film does ends the export.
fn freeze(
    label: &str,
    making: Making,
    run: impl FnOnce(&mut Frozen) -> Result<(), String>,
) -> Result<bool, String> {
    // The number first: the user can cancel while an earlier export lets go of the source.
    let (owner, ticket) = with_session(label, |s| {
        (s.clone(), s.export.fetch_add(1, Ordering::SeqCst) + 1)
    })?;
    let _reading = owner.unread();
    let mut frozen = {
        // An edit on its way lands first, and the next one finds what is exported.
        let locked = owner.source.read().map_err(text)?;
        let source = locked.as_ref().ok_or("missing source")?.source.clone();
        let mut session = with_session(label, |s| {
            s.exporting = Some((s.project.clone(), making));
            s.outrun = false;
            s.clone()
        })?;
        // The rate of the film follows the edits.
        let fps = session.screen.fps.load(Ordering::SeqCst);
        session.screen = Arc::new(player::Screen::new(fps));
        Frozen {
            session,
            source,
            ticket,
        }
    };
    let made = if frozen.session.view.preview.is_none() {
        Err("review protections".into())
    } else {
        run(&mut frozen)
    };
    let (project, outrun) = with_session(label, |s| {
        s.exporting = None;
        (s.project.clone(), s.outrun)
    })?;
    match made {
        Err(_) if frozen.stale() && outrun => Err(match making {
            Making::Guide => "guide changed",
            Making::Note => "note changed",
            Making::Movie | Making::Gif => "protection added",
        }
        .into()),
        Err(_) if frozen.stale() => Err("cancelled".into()),
        made => made.map(|()| !project.same_film(&frozen.session.project)),
    }
}

/// Renders the edited film next to its destination, then publishes it under
/// a free name. The document stays open and nothing marks it as saved.
fn export(window: &WebviewWindow, gif: bool, close: Option<bool>) -> Result<bool, String> {
    let app = window.app_handle();
    let making = if gif { Making::Gif } else { Making::Movie };
    let changed = freeze(window.label(), making, |film| render(window, film, gif))?;
    settings::remember_video(app, gif, close);
    Ok(changed)
}

/// The folder an export goes to. One that disappeared or is refused is chosen again.
fn output_folder(
    window: &WebviewWindow,
    storage: &Storage<'_>,
    settings: &settings::Settings,
) -> Result<PathBuf, String> {
    let configured = settings.export_folder.clone();
    match configured.filter(|folder| storage.output_folder(folder).is_ok()) {
        Some(folder) => Ok(folder),
        None => choose(window, true)?.ok_or_else(|| "cancelled".into()),
    }
}

/// Runs an export that any change of the film ends, in the folder of the exports.
fn export_papers(
    window: &WebviewWindow,
    making: Making,
    run: impl FnOnce(&Frozen, &Storage<'_>, &Path) -> Result<(), String>,
) -> Result<(), String> {
    let app = window.app_handle();
    freeze(window.label(), making, |film| {
        let (data, temp) = settings::roots(app)?;
        let storage = Storage {
            data: &data,
            temp: &temp,
        };
        let parent = output_folder(window, &storage, &settings::get(app))?;
        run(film, &storage, &parent)
    })
    .map(drop)
}

/// The guide the user sees under `preview`, and no other.
fn export_guide(window: &WebviewWindow, preview: &str, pdf: bool) -> Result<(), String> {
    let (app, label) = (window.app_handle(), window.label());
    export_papers(window, Making::Guide, |film, storage, parent| {
        let print = |page, pictures| print::pdf(app, page, pictures, &|| film.stale());
        let progress = |percent| drop(app.emit_to(label, "project:export", (percent, false)));
        explain(
            film,
            preview,
            storage,
            parent,
            pdf.then_some(&print),
            progress,
        )
    })
}

type Print<'a> = &'a dyn Fn(String, Vec<Vec<u8>>) -> Result<Vec<u8>, String>;

/// Writes the guide the user sees under `preview`: a folder, or what `print` makes of its page. One picture that cannot be made as the film
/// protects it, and nothing comes out. `progress` takes how much is done, in percent.
fn explain(
    film: &Frozen,
    preview: &str,
    storage: &Storage<'_>,
    parent: &Path,
    print: Option<Print>,
    progress: impl Fn(usize),
) -> Result<(), String> {
    let session = &film.session;
    let project = &session.project;
    if session.view.preview.as_deref() != Some(preview) {
        return Err("expired project".into());
    }
    let steps = guide::steps(project)?;
    let title = project.guide.as_ref().map_or("", |guide| &guide.title);
    if steps.is_empty() {
        return Err("empty guide".into());
    }
    let picture = |index: usize| {
        progress(index * 100 / steps.len());
        // Like the other stills: one full-size decode at a time.
        let _guard = session.playback.encoding.lock().map_err(text)?;
        let moments = session.editor.moments();
        guide::picture(&film.source, project, moments, steps[index], || {
            film.stale()
        })
    };
    let name = format!("{} - guide", stem(&session.view.name));
    let made = storage.export(
        parent,
        &name,
        if print.is_some() { "pdf" } else { "" },
        steps.len() as u64 * HEAVIEST,
        |path| {
            if let Some(print) = print {
                let pictures = (0..steps.len()).map(picture).collect::<Result<_, _>>()?;
                progress(99);
                let page = print(guide::page(title, &name, &steps), pictures)?;
                return put(path, &page).map_err(text);
            }
            fs::create_dir(path).map_err(text)?;
            for index in 0..steps.len() {
                put(&path.join(guide::file(index)), &picture(index)?).map_err(text)?;
            }
            let words = guide::markdown(title, &steps);
            put(&path.join("guide.md"), words.as_bytes()).map_err(text)
        },
        || film.landed(),
    )?;
    with_session(&session.label, |s| {
        s.view.exported = Some(parent.join(made))
    })
}

/// Writes a new file down to the disk.
fn put(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = fs::File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// About as many bytes as a picture of a guide can take.
const HEAVIEST: u64 = 2 << 20;

fn render(window: &WebviewWindow, film: &mut Frozen, gif: bool) -> Result<(), String> {
    let (app, label) = (window.app_handle(), window.label());
    let refused = |film: &Frozen| !gif && matches!(film.session.answer(), Some(Err(_)));
    if refused(film) {
        return Err("unsupported movie".into());
    }
    let settings = settings::get(app);
    let (data, temp) = settings::roots(app)?;
    let storage = Storage {
        data: &data,
        temp: &temp,
    };
    // Asked for at once: the user goes on with the edit.
    let parent = output_folder(window, &storage, &settings)?;
    if !gif && film.session.answer().is_none() {
        let check = ask(&film.session, &film.source, || film.stale())?;
        learn(label, check.clone())?;
        film.session.checks.push(check);
        if refused(film) {
            return Err("unsupported movie".into());
        }
    }
    let view = film.session.shown(&settings).ok_or("closed project")?;
    let (movie, animation) = view.mp4.zip(view.gif).ok_or("closed project")?;
    let bytes = if gif { animation.bytes } else { movie.bytes };
    let kind = gif.then(|| animation.set.options());
    // Only a display: a lost event does not concern the file.
    let progress = |percent, again| drop(app.emit_to(label, "project:export", (percent, again)));
    let made = produce(film, &storage, &parent, kind, bytes, progress);
    if made.is_err() && !gif && !film.stale() {
        // An encoder can fail after it accepted: it is asked again.
        with_session(label, |s| s.checks.clear())?;
        let check = ask(&film.session, &film.source, || film.stale())?;
        let refused = check.answer.is_err();
        learn(label, check)?;
        if refused {
            return Err("unsupported movie".into());
        }
    }
    made
}

/// `progress` takes how much is done, in percent, and whether it is the second time.
fn produce(
    film: &Frozen,
    storage: &Storage<'_>,
    parent: &Path,
    gif: Option<GifOptions>,
    bytes: u64,
    progress: impl Fn(i64, bool),
) -> Result<(), String> {
    let (session, label) = (&film.session, film.session.label.as_str());
    let (project, timeline) = (&session.project, session.project.timeline()?);
    let (mut options, levels) = project.render_settings(None);
    // A GIF has settings of its own.
    if gif.is_none() {
        options.movie = session.asked().0;
        options.steady = session.rate().1;
    }
    // The passages tried can miss what moves the most: the film goes back to its rate once it weighs more than that.
    let (movie, of) = session.asked();
    let most = i128::from(movie.rate(of.0, of.1) / 8 + media::aac_bytes(2))
        * i128::from(timeline.duration())
        / i128::from(SECOND);
    let heavy = |options: &media::ProjectTrial, path: &Path| {
        options.steady.is_some()
            && fs::metadata(path).is_ok_and(|file| i128::from(file.len()) > most)
    };
    let again = std::cell::Cell::new(false);
    let last = std::cell::Cell::new((Instant::now(), -1));
    let tick = |options: &media::ProjectTrial| {
        let percent = options.progress.load(Ordering::Relaxed) * 100 / timeline.duration();
        let (at, before) = last.get();
        if before < 0 || (percent != before && at.elapsed().as_millis() >= 100) {
            last.set((Instant::now(), percent));
            progress(percent, again.get());
        }
        film.stale()
    };
    let name = storage.export(
        parent,
        &stem(&session.view.name),
        if gif.is_some() { "gif" } else { "mp4" },
        bytes,
        |path| {
            let render = |options: &media::ProjectTrial| {
                let ends = || heavy(options, path) || tick(options);
                media::export_project(&film.source, path, &timeline, &levels, options, gif, ends)
            };
            let mut made = render(&options);
            if heavy(&options, path) {
                options.steady = None;
                options.progress.store(0, Ordering::Relaxed);
                again.set(true);
                last.set((Instant::now(), -1));
                // Known from now on, by the page and by the next export.
                with_session(label, |s| {
                    let same = |check: &&mut Check| {
                        check.of == of && check.preview == session.view.preview
                    };
                    if let Some(check) = s.checks.iter_mut().find(same) {
                        check.answer = Ok(None);
                    }
                })?;
                made = render(&options);
            }
            made?;
            if gif.is_none() {
                // Read the file back before it gets its public name.
                let length = media::Frames::open(path, None)?.length(path)?;
                let sound = media::project_streams(path)?.len();
                if (length - timeline.duration()).abs() > SECOND / 10
                    || sound != usize::from(options.voiced(&levels))
                {
                    return Err("export verification failed".into());
                }
            }
            Ok(())
        },
        || film.landed(),
    )?;
    with_session(label, |s| s.view.exported = Some(parent.join(name)))
}

/// The picture of the film at `at`, whole and protected like the export, given to `take` only if no edit came
/// meanwhile. One that comes later waits for the end of `take`.
fn still(
    label: &str,
    preview: &str,
    at: i64,
    take: impl FnOnce(&image::RgbaImage) -> Result<(), String>,
) -> Result<(), String> {
    let session = playback::session(label, Some(preview), 1)?;
    let timeline = session.project.timeline()?;
    if !(0..timeline.duration()).contains(&at) {
        return Err("invalid position".into());
    }
    let edits = session.edits.load(Ordering::SeqCst);
    let stale = || {
        session.edits.load(Ordering::SeqCst) != edits
            || playback::session(label, Some(preview), 1).is_err()
    };
    let locked = session.source.read().map_err(text)?;
    let copy = locked.as_ref().ok_or("missing source")?;
    // Like the other stills: one full-size decode at a time.
    let _guard = session.playback.encoding.lock().map_err(text)?;
    let options = session.project.render_settings(None).0;
    let (image, _) = media::project_still(&copy.source, &timeline, options, at, stale)?;
    if stale() {
        return Err("expired preview".into());
    }
    take(&image)
}

/// Looks through the take. An edit or `CancelSearch` ends it.
fn search<T>(
    label: &str,
    preview: &str,
    run: impl FnOnce(&Path, &Project, &dyn Fn() -> bool) -> Result<T, String>,
) -> Result<T, String> {
    let session = playback::session(label, Some(preview), 1)?;
    let edits = session.edits.load(Ordering::SeqCst);
    let stale = || {
        session.edits.load(Ordering::SeqCst) != edits
            || !with_session(label, |s| s.view.preview.as_deref() == Some(preview)).unwrap_or(false)
    };
    let locked = session.source.read().map_err(text)?;
    let copy = locked.as_ref().ok_or("missing source")?;
    let found = run(&copy.source, &session.project, &stale);
    if stale() {
        return Err("cancelled".into());
    }
    found
}

/// Nothing when nobody speaks there.
fn measure(
    source: &Path,
    project: &Project,
    voice: Heard,
    stale: &dyn Fn() -> bool,
) -> Result<Clean, String> {
    let measured = match voice {
        Heard::Track(stream) => {
            let (options, mut levels) = project.render_settings(Some(stream));
            let level = levels.iter_mut().find(|level| level.stream == stream);
            level.ok_or("missing track")?.percent = 100;
            options.measure(source, &levels, project.duration, stale)?
        }
        Heard::Sound(index) => {
            let clip = project.sounds.get(index).ok_or("unknown item")?;
            let folder = source.parent().ok_or("missing project")?;
            sounds::Added::measure(folder, clip, stale)?
        }
    };
    measured.ok_or_else(|| "no voice".into())
}

/// The export's name: the film's without its extension, the project folder's whole, or a number when it
/// never had one.
fn stem(name: &str) -> String {
    let stem = match name
        .len()
        .checked_sub(4)
        .and_then(|at| name.split_at_checked(at))
    {
        Some((stem, end)) if end.eq_ignore_ascii_case(".mp4") => stem,
        _ => name,
    }
    .to_owned();
    if stem.is_empty() || stem.bytes().all(|b| b.is_ascii_digit()) {
        return format!("KeenShot-{stem}");
    }
    stem
}

/// Keeps a drawing in the draft of the calling window. An edit then says where it shows.
pub fn keep(window: &WebviewWindow, record: &[u8]) -> Result<String, String> {
    profile(window.app_handle(), |store| {
        let session = with_session(window.label(), |s| s.clone())?;
        if session.view.read_only {
            return Err("read only".into());
        }
        let folder = store.draft(session.draft);
        let used = needed(&store, &session)?;
        drawings::keep(&folder, record, session.project.size, || Ok(used))
    })
}

/// The records the draft cannot lose. The saved document can still show what an older edit took away, and so can the
/// film being exported.
fn needed(store: &Storage<'_>, session: &Session) -> Result<Vec<String>, String> {
    let saved = store.saved_records(session.draft)?;
    let exported = session
        .exporting
        .iter()
        .flat_map(|(film, _)| film.records());
    let used = session.editor.records().chain(exported).map(Into::into);
    Ok(used.chain(saved).collect())
}

/// Refuses a voice that would have no room if it went on from `at` to the end of the film: said once, it can't be
/// chosen again like a file.
fn spare(window: &WebviewWindow, at: i64) -> Result<(), String> {
    profile(window.app_handle(), |store| {
        let session = with_session(window.label(), |s| s.clone())?;
        let left = session.project.timeline()?.duration().saturating_sub(at);
        let bytes = 4 * media::sample_at(left.clamp(0, sounds::LONGEST)) as u64;
        let used = needed(&store, &session)?;
        let free = session.project.sounds.len() < sounds::MAX
            && drawings::fits(&store.draft(session.draft), bytes, &used)?;
        free.then_some(()).ok_or(drawings::FULL.into())
    })
}

/// Keeps a sound, and gives what names it to the page.
fn hold(window: &WebviewWindow, stereo: &[i16]) -> Result<Option<View>, String> {
    let body = sounds::body(stereo);
    let length = sounds::length(&body).ok_or("no sound")?;
    let added = Some((keep(window, &body)?, length));
    let view = current(window.app_handle(), window.label())?;
    Ok(view.map(|view| View { added, ..view }))
}

pub fn film(window: &WebviewWindow) -> Result<(u32, u32), String> {
    with_session(window.label(), |s| s.project.size)
}

/// Runs an edit, which can wait for the copy of another project: no export gives its file a name before it ends.
fn land(label: &str, edit: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let landing = with_session(label, |s| s.landing.clone())?;
    let _landing = landing.read().map_err(text)?;
    edit()
}

/// Applies one edit of the page: the draft on disk first, then the open
/// document, under a new grant that ends every older picture and sound.
fn revise<T>(
    label: &str,
    store: &Storage<'_>,
    preview: &str,
    change: Change,
    suspend: impl FnOnce() -> Result<T, String>,
    retire: impl FnOnce(u128) -> Result<(), String>,
) -> Result<(), String> {
    let session = with_session(label, |s| s.clone())?;
    if session.view.read_only || session.view.preview.as_deref() != Some(preview) {
        return Err("expired project".into());
    }
    let mut editor = (*session.editor).clone();
    let current = &session.project;
    if let Change::Drawing { picture, .. } = &change {
        drawings::read(&store.draft(session.draft), picture)?;
    }
    if let Change::Sound { clip, .. } = &change {
        // Moved or made louder, one the film has is not read again.
        let same = |old: &sounds::Clip| (&old.sound, old.total) == (&clip.sound, clip.total);
        if !current.sounds.iter().any(same) && !drawings::holds(&store.draft(session.draft), clip)?
        {
            return Err("missing sound".into());
        }
    }
    let all = change == Change::AcceptPauses(None);
    // The film stays as it is, and so do the pictures and the sound given of it.
    let same = matches!(change, Change::Movie(_) | Change::Gif(_) | Change::Guide(_));
    let mut next = editor.apply(current, change)?;
    // Cancel pending playback and release its decoder before probing
    // joins. Never keep two full-resolution readers across an edit.
    let _suspended = suspend()?;
    session.edits.fetch_add(1, Ordering::SeqCst);
    let mut source = session.source.write().map_err(text)?;
    let copy = source.as_mut().ok_or("missing source")?;
    if current.cuts != next.cuts {
        // A picture goes on through the limits of a speed, never through a cut.
        let old = current.timeline()?;
        // Only timestamps are needed to prove each kept interval
        // has an image. Avoid buffering full-resolution RGB here.
        let mut frames = media::Frames::decode(&copy.source, Some(320), true)?;
        editor.spare(current, &mut next, all, |range| {
            if range.is_empty() || old.runs().contains(&range) {
                return Ok(true);
            }
            frames.seek((range.start - 1).max(0))?;
            let first = frames.next_bgra(range.start)?;
            Ok(first.is_some_and(|(at, _)| at < range.end))
        })?;
    }
    let view = editor.view(&next)?;
    // A film that moves for a zoom has its own rate, and a faster one.
    let (old, new) = (current.timeline()?, next.timeline()?);
    let (png, fps, undrawn) = if old.source_at(0) == new.source_at(0)
        && old.faster() == new.faster()
        && current.masks == next.masks
        && current.zooms == next.zooms
        && current.speeds == next.speeds
        && current.drawings == next.drawings
        && current.drawings_hidden == next.drawings_hidden
        && current.pointer == next.pointer
        && current.reframe == next.reframe
        && current.backdrop == next.backdrop
    {
        let fps = session.screen.fps.load(Ordering::SeqCst);
        (session.png, fps, session.view.undrawn)
    } else {
        let (png, fps, undrawn) = poster_for(copy, &next)?;
        (Arc::new(png), fps, undrawn)
    };
    let (grant, playback) = if same {
        (preview.to_owned(), session.playback.clone())
    } else {
        (token()?, Arc::default())
    };
    Editor::checkpoint(copy, store, session.draft, current, &next)?;
    retire(session.draft)?;
    copy.project.clone_from(&next);
    with_session(label, |s| {
        s.protect(&next);
        s.view.edit = view;
        s.view.undrawn = undrawn;
        s.view.preview = Some(grant);
        s.png = png;
        s.screen.fps.store(fps, Ordering::SeqCst);
        s.project = Arc::new(next);
        s.playback = playback;
        if !same {
            s.note = None;
        }
        s.editor = Arc::new(editor);
    })
}

pub fn document(window: &WebviewWindow, action: Action) -> Result<Option<View>, String> {
    let label = window.label();
    let app = window.app_handle();
    if action == Action::Info {
        return current(app, label);
    }
    if action != Action::Keep && with_session(label, |s| s.view.read_only)? {
        return Err("read only".into());
    }
    match action {
        Action::Export { gif, close } => {
            let outdated = export(window, gif, close)?;
            let view = current(app, label)?;
            return Ok(view.map(|view| View { outdated, ..view }));
        }
        Action::ExportGuide { preview, pdf } => {
            export_guide(window, &preview, pdf)?;
            return current(app, label);
        }
        Action::PackNote { preview, note } => {
            let french = settings::get(app).french();
            let packed = Some(note::pack(label, &preview, &note, french)?);
            let view = current(app, label)?;
            return Ok(view.map(|view| View { packed, ..view }));
        }
        Action::ExportNote { token } => {
            export_papers(window, Making::Note, |film, storage, parent| {
                note::hand(film, &token, storage, parent)
            })?;
            return current(app, label);
        }
        Action::CancelExport => {
            with_session(label, |s| s.export.fetch_add(1, Ordering::SeqCst))?;
            return current(app, label);
        }
        Action::CancelSearch => {
            with_session(label, |s| s.edits.fetch_add(1, Ordering::SeqCst))?;
            return current(app, label);
        }
        Action::CheckExport { preview } => {
            check(label, &preview)?;
            return current(app, label);
        }
        Action::Reveal => {
            let path = with_session(label, |s| s.view.exported.clone())?;
            // File Explorer opens another folder, without a word, for a file that is gone.
            let path = path.filter(|path| path.exists());
            shell::reveal(&path.ok_or("nothing exported")?)?;
            return current(app, label);
        }
        Action::Copy { preview, at } => {
            still(label, &preview, at, |image| shell::copy_image(image, None))?;
            return current(app, label);
        }
        Action::AddSound => {
            let Some(path) = choose_sound(window)? else {
                return current(app, label);
            };
            let stereo = media::whole_sound(&path, sounds::LONGEST)?;
            return hold(window, &stereo);
        }
        Action::RecordVoice { preview, at } => {
            spare(window, at)?;
            voice::record(window, &preview)?;
            return current(app, label);
        }
        Action::KeepVoice { from } => {
            return voice::keep(label, from, |stereo| hold(window, stereo));
        }
        Action::DropVoice => {
            voice::forget(label);
            return current(app, label);
        }
        // The page makes the edit itself: a drawing on its way to the project goes first.
        Action::FindWaits { ref preview } | Action::FindPauses { ref preview } => {
            let slow = matches!(action, Action::FindWaits { .. });
            let sought = if slow { &waits::WAIT } else { &waits::PAUSE };
            let found = search(label, preview, |source, project, stale| {
                waits::find(source, project, sought, stale)
            })?;
            let new = with_session(label, |s| {
                let known = if slow {
                    &s.project.waits
                } else {
                    &s.project.pauses
                };
                *known != found
            })?;
            let view = current(app, label)?;
            return Ok(view.map(|view| View {
                found: new.then_some(found),
                ..view
            }));
        }
        Action::MeasureVoice { preview, voice } => {
            let measured = search(label, &preview, |source, project, stale| {
                measure(source, project, voice, stale)
            })?;
            let view = current(app, label)?;
            return Ok(view.map(|view| View {
                measured: Some(measured),
                ..view
            }));
        }
        _ => {}
    }
    if let Action::Edit { preview, change } = action {
        land(label, || {
            profile(app, |store| {
                revise(
                    label,
                    &store,
                    &preview,
                    change,
                    || player::suspend(window),
                    |draft| clear_posters(app, draft),
                )
            })
        })?;
        return current(app, label);
    }
    let path = match action {
        Action::Save => with_session(label, |s| s.view.destination.clone())?,
        _ => None,
    };
    let path =
        if path.is_none() && matches!(action, Action::Save | Action::SaveAs | Action::Reconnect) {
            match choose(window, action != Action::Reconnect)? {
                Some(path) => Some(path),
                None => return current(app, label),
            }
        } else {
            path
        };
    let mut report_save = false;
    profile(app, |store| {
        let _suspended = player::suspend(window)?;
        let session = with_session(label, |s| {
            if action == Action::Reconnect {
                s.view.preview = None;
                s.png = Arc::default();
            }
            s.clone()
        })?;
        if action != Action::Keep && session.view.read_only {
            return Err("read only".into());
        }
        let id = session.draft;
        if matches!(action, Action::Reconnect | Action::Discard) {
            clear_posters(app, id)?;
        }
        // Release the locked source only for operations that move or retire it.
        // Exclude readers until the file is either retired or revalidated.
        session.edits.fetch_add(1, Ordering::SeqCst);
        session.export.fetch_add(1, Ordering::SeqCst);
        let _unread = session.unread();
        let mut locked = session.source.write().map_err(text)?;
        if matches!(action, Action::Save | Action::SaveAs | Action::Discard) {
            *locked = None;
        }
        let result = (|| match action {
            Action::Save | Action::SaveAs => {
                if session.view.preview.is_none() {
                    return Err("review protections".into());
                }
                let parent = path.as_deref().ok_or("missing destination")?;
                if let Some(saved) = publish(&store, id, &session.project, parent, &history(app))? {
                    report_save = true;
                    with_session(label, |s| {
                        s.view.saved = Some(saved);
                        s.view.read_only = true;
                    })?;
                }
                Ok(())
            }
            Action::Discard => discard(&store, id, &history(app)),
            Action::Reconnect => {
                let source = folder(path.as_deref().ok_or("missing project")?)?;
                let draft = store.resume(id)?;
                if draft.copy.project != *session.project {
                    return Err("stale draft".into());
                }
                let project = draft.copy.verify_location(source)?;
                let (png, _, undrawn) = poster_for(&draft.copy, &draft.copy.project)?;
                let next = token()?;
                reconnect(&store, id, source, &project, &history(app))?;
                *locked = Some(draft.copy);
                with_session(label, |s| {
                    s.view.preview = Some(next);
                    s.view.undrawn = undrawn;
                    s.png = Arc::new(png);
                    s.origin = Some(source.to_owned());
                })
            }
            Action::Keep => Ok(()),
            _ => Err("invalid operation".into()),
        })();
        if result.is_err() && locked.is_none() {
            match WorkingCopy::resume(&store.draft(id), (*session.project).clone()) {
                Ok(copy) => *locked = Some(copy),
                Err(_) => with_session(label, |s| s.view.preview = None)?,
            }
        }
        result?;
        if action != Action::Reconnect && !report_save {
            closed(app, label);
        }
        Ok(())
    })?;
    if report_save || action == Action::Reconnect {
        return current(app, label);
    }
    window.destroy().map_err(text)?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::tests::{fixture, scratch};
    use crate::video_project::{delivery, Slot};

    pub(super) fn owner(root: &Path, label: &str, draft: u128) -> Session {
        let mut project = fixture(root);
        project.cuts.clear();
        let editor = Editor::new(&project);
        Session {
            label: label.into(),
            origin: None,
            draft,
            view: View {
                edit: editor.view(&project).unwrap(),
                name: String::new(),
                size: project.size,
                tracks: project.audio.len(),
                recovered: false,
                lost: false,
                older: false,
                undrawn: false,
                read_only: false,
                preview: Some("initial".into()),
                destination: None,
                saved: None,
                mp4: None,
                gif: None,
                fps: 0,
                kbps: 0,
                checked: false,
                advised: false,
                instead: None,
                exported: None,
                outdated: false,
                found: None,
                measured: None,
                added: None,
                packed: None,
            },
            project: Arc::new(project),
            editor: Arc::new(editor),
            source: Arc::default(),
            playback: Arc::default(),
            screen: Arc::default(),
            png: Arc::new(vec![1]),
            edits: Arc::default(),
            export: Arc::default(),
            rendering: Arc::default(),
            landing: Arc::default(),
            exporting: None,
            outrun: false,
            checking: Arc::default(),
            checks: Vec::new(),
            note: None,
        }
    }

    fn make(
        label: &str,
        store: &Storage<'_>,
        folder: &Path,
        gif: Option<GifOptions>,
        progress: impl Fn(i64, bool),
    ) -> Result<bool, String> {
        let making = if gif.is_some() {
            Making::Gif
        } else {
            Making::Movie
        };
        freeze(label, making, |film| {
            produce(film, store, folder, gif, 0, progress)
        })
    }

    #[test]
    fn rejected_portions_do_not_cancel_valid_requests() {
        let root = scratch("portion-grant");
        let mut session = owner(&root, "portions", 712);
        let record = drawings::tests::sample("rect", [0, 0, 40, 40], [255, 0, 0, 255]);
        let picture = drawings::add(&root, &record, session.project.size).unwrap();
        let mut drawn = (*session.project).clone();
        drawn.drawings.push(drawings::Drawing {
            span: 0..SECOND,
            picture: picture.clone(),
            ..Default::default()
        });
        session.project = Arc::new(drawn);
        let track = session.project.audio[0].stream;
        let film = session.project.duration;
        let copy = WorkingCopy::resume(&root, (*session.project).clone()).unwrap();
        // The poster shows the drawings, unless they take too long.
        let posters = [Duration::from_secs(60), Duration::ZERO]
            .map(|limit| poster_within(&copy, &session.project, limit).unwrap().0);
        *session.source.write().unwrap() = Some(copy);
        WINDOWS.lock().unwrap().push(session);
        let read = |kind, id: u64, stream: &str| {
            portion(
                "portions",
                &format!("initial/{kind}/{id}/0/2000000/{stream}"),
            )
        };
        let track = track.to_string();
        let missing = read("wave", 9, "mix");
        let wave = read("wave", 1, &track);
        let zero = read("play", 0, "mix");
        let oversized = read("play", 1 << 53, "mix");
        // One tick of the film, never a passage, a place outside it or a track.
        for (range, stream) in [
            (0..2, "mix"),
            (0..0, "mix"),
            (-1..0, "mix"),
            (film..film + 1, "mix"),
            (0..1, track.as_str()),
        ] {
            for kind in ["still", "bare", "frame"] {
                let address = format!("initial/{kind}/9/{}/{}/{stream}", range.start, range.end);
                let refused = portion("portions", &address).map(|_| ());
                assert_eq!(refused.unwrap_err(), "invalid preview", "{address}");
            }
        }
        // A window that lost its rights gets nothing, even with its grant.
        let stale = portion("portions", "older/play/9/0/2000000/mix");
        with_session("portions", |s| s.view.read_only = true).unwrap();
        let locked = read("play", 9, "mix");
        with_session("portions", |s| s.view.read_only = false).unwrap();
        let still = portion("portions", "initial/still/1/0/1/mix");
        let bare = portion("portions", "initial/bare/2/0/1/mix");
        let shape = |grant: &str, picture: &str| {
            portion("portions", &format!("{grant}/drawing/4/0/1/{picture}"))
        };
        let shapes = [
            shape("initial", &picture),
            shape("older", &picture),
            shape("initial", &"0".repeat(64)),
        ];
        let number = |grant: &str| portion("portions", &format!("{grant}/number/5/0/1/mix"));
        let numbers = [number("initial"), number("older")];
        let end = format!("initial/frame/3/{}/{film}/mix", film - 1);
        let end = portion("portions", &end);
        let play = read("play", 1, "mix");
        WINDOWS.lock().unwrap().retain(|s| s.draft != 712);
        fs::remove_dir_all(root).unwrap();
        assert!(missing.is_err());
        assert!(wave.is_ok(), "{:?}", wave.err());
        assert!(zero.is_err() && oversized.is_err());
        let [known, refused] = numbers;
        assert_eq!(known.unwrap().0, b"0");
        assert_eq!(refused.unwrap_err(), "invalid preview");
        assert_eq!(stale.unwrap_err(), "invalid preview");
        assert_eq!(locked.unwrap_err(), "invalid preview");
        // The page draws over the picture without its drawings, and gets the shape of those of the film alone.
        let red = |picture: &Vec<u8>| {
            let image = image::load_from_memory(picture).unwrap();
            let pixel = image.into_rgb8().get_pixel(20, 20).0;
            pixel[0] > pixel[1].saturating_add(100)
        };
        assert_eq!([still, bare].map(|one| red(&one.unwrap().0)), [true, false]);
        assert_eq!(posters.each_ref().map(red), [true, false]);
        assert_eq!(
            shapes.map(|shape| shape.is_ok_and(|(bytes, _)| bytes.get(4..) == Some(&record[..]))),
            [true, false, false]
        );
        assert!(end.is_ok(), "{:?}", end.err());
        assert!(play.is_ok(), "{:?}", play.err());
    }

    #[test]
    fn a_copied_picture_is_the_one_shown_and_an_older_one_is_refused() {
        let root = scratch("copied");
        let mut session = owner(&root, "copied", 713);
        let mut framed = (*session.project).clone();
        framed.masks = vec![(0..SECOND, [0., 0., 160., 100.])];
        framed.reframe = Reframe {
            crop: Some([100, 40, 228, 140]),
            mirror: true,
            turns: 1,
        };
        session.project = Arc::new(framed.clone());
        let copy = WorkingCopy::resume(&root, framed).unwrap();
        *session.source.write().unwrap() = Some(copy);
        let (edits, film) = (session.edits.clone(), session.project.duration);
        WINDOWS.lock().unwrap().push(session);
        let copied = |grant: &str, at: i64| {
            let mut taken = None;
            still("copied", grant, at, |image| {
                taken = Some(image.clone());
                Ok(())
            })
            .map(|()| taken.unwrap())
        };
        let shown = |at: i64, id: u64| {
            let address = format!("initial/frame/{id}/{at}/{}/mix", at + 1);
            portion("copied", &address).unwrap().0
        };
        let pairs = [(0, 1), (film - 1, 2)].map(|(at, id)| (copied("initial", at), shown(at, id)));
        let outside = [-1, film].map(|at| copied("initial", at).is_err());
        let older = copied("older", 0);
        with_session("copied", |s| s.view.read_only = true).unwrap();
        let locked = copied("initial", 0);
        with_session("copied", |s| s.view.read_only = false).unwrap();
        // An edit that starts while it is composed takes it back, and it never reaches the clipboard.
        let guard = with_session("copied", |s| s.playback.clone()).unwrap();
        let held = guard.encoding.lock().unwrap();
        let late = std::thread::scope(|scope| {
            let late = scope.spawn(|| still("copied", "initial", 0, |_| Ok(())));
            // It waits for the decoder with the source locked, once it has counted the edits.
            let source = with_session("copied", |s| s.source.clone()).unwrap();
            while source.try_write().is_ok() {
                std::thread::yield_now();
            }
            edits.fetch_add(1, Ordering::SeqCst);
            drop(held);
            late.join().unwrap()
        });
        WINDOWS.lock().unwrap().retain(|s| s.draft != 713);
        fs::remove_dir_all(root).unwrap();
        for (copied, shown) in pairs {
            let copied = copied.unwrap();
            assert_eq!(copied.dimensions(), (100, 128));
            let scaled = thumbs::scaled(&copied, 960. / 128.);
            let png = crate::output::Format::Png;
            assert_eq!(crate::output::encode(&scaled, png, 100).unwrap(), shown);
        }
        assert_eq!(outside, [true, true]);
        assert!(older.is_err() && locked.is_err());
        assert!(late.is_err());
    }

    #[test]
    fn an_edit_needs_the_current_grant_and_the_draft_it_was_made_on() {
        let root = scratch("edit-grant");
        let store = Storage {
            data: &root.join("data"),
            temp: &root.join("temp"),
        };
        fs::create_dir(store.data).unwrap();
        fs::create_dir(store.temp).unwrap();
        let (id, draft) = store.begin(0).unwrap();
        let session = owner(&draft, "edits", id);
        let first = session.project.clone();
        Slot::Recovery.save(&draft, &first).unwrap();
        *session.source.write().unwrap() =
            Some(WorkingCopy::resume(&draft, (*first).clone()).unwrap());
        session.screen.fps.store(12, Ordering::SeqCst);
        WINDOWS.lock().unwrap().push(session);
        let zoom = || Change::Zoom {
            index: None,
            span: 0..SECOND,
            center: [160., 90.],
            factor: 2.,
            enter: 0,
            exit: 0,
            smooth: false,
            follow: None,
            whole: false,
        };
        let retired = std::cell::Cell::new(0);
        let edit = |grant: &str, change| {
            revise(
                "edits",
                &store,
                grant,
                change,
                || Ok(()),
                |_| {
                    retired.set(retired.get() + 1);
                    Ok(())
                },
            )
        };
        let grant = || with_session("edits", |s| s.view.preview.clone().unwrap()).unwrap();
        let rate = || with_session("edits", |s| s.screen.fps.load(Ordering::SeqCst)).unwrap();
        let old = edit("older", zoom());
        let absent = edit(
            "initial",
            Change::Drawing {
                index: None,
                span: 0..SECOND,
                picture: "0".repeat(64),
                enter: 0,
                exit: 0,
            },
        );
        let mut sound = sounds::tests::lay(&draft, 0, &[5; 960]);
        sound.sound = "0".repeat(64);
        let unheard = Change::Sound {
            index: None,
            at: 0,
            clip: sound,
        };
        let unheard = edit("initial", unheard);
        with_session("edits", |s| s.view.read_only = true).unwrap();
        let locked = edit("initial", zoom());
        with_session("edits", |s| s.view.read_only = false).unwrap();
        let untouched = Slot::Recovery.open(&draft).unwrap() == *first && retired.get() == 0;
        // The film is the same: what was given of it stays good for the next edit.
        let half = Movie {
            size: delivery::Size::Percent(50),
            ..Default::default()
        };
        let chosen = edit("initial", Change::Movie(half));
        let made = edit("initial", zoom());
        let (zoomed, fps) = (Slot::Recovery.open(&draft).unwrap(), rate());
        let replayed = edit("initial", Change::Undo);
        // Another writer moved the draft on: its state is not overwritten.
        let mut other = zoomed.clone();
        other.revision += 1;
        other.masks.push((0..1, [0., 0., 10., 10.]));
        Slot::Recovery.save(&draft, &other).unwrap();
        let current = grant();
        let stale = edit(&current, Change::Undo);
        let kept = with_session("edits", |s| *s.project == zoomed).unwrap();
        with_session("edits", |s| s.view.preview = None).unwrap();
        // Protections to review again: nothing leaves, not even a file name.
        let folder = root.join("exports");
        fs::create_dir(&folder).unwrap();
        let export = make("edits", &store, &folder, None, |_, _| ());
        // What the film being exported needs stays, once no step of the edit has it any more.
        let kept = kept && {
            let mut film = (*first).clone();
            let picture = "0".repeat(64);
            film.drawings.push(drawings::Drawing {
                span: 0..SECOND,
                picture: picture.clone(),
                ..Default::default()
            });
            let mut session = with_session("edits", |s| s.clone()).unwrap();
            session.exporting = Some((Arc::new(film), Making::Movie));
            needed(&store, &session).unwrap().contains(&picture)
        };
        WINDOWS.lock().unwrap().retain(|s| s.label != "edits");
        let disk = Slot::Recovery.open(&draft).unwrap();
        let written = fs::read_dir(&folder).unwrap().count();
        fs::remove_dir_all(root).unwrap();
        assert_eq!(old, Err("expired project".into()));
        assert_eq!(locked, Err("expired project".into()));
        assert!(absent.is_err());
        assert_eq!(unheard, Err("missing sound".into()));
        assert!(untouched);
        assert_eq!((chosen, zoomed.movie), (Ok(()), Some(half)));
        assert_eq!(made, Ok(()));
        assert_eq!((zoomed.zooms.len(), fps), (1, 30));
        assert_eq!(replayed, Err("expired project".into()));
        assert_eq!(stale, Err("stale draft".into()));
        assert!(kept && disk == other && retired.get() == 2);
        assert_eq!(export, Err("review protections".into()));
        assert_eq!(written, 0);
    }

    #[test]
    fn a_silence_that_would_leave_a_part_without_a_picture_stays_in_the_film() {
        let root = scratch("silences");
        let store = Storage {
            data: &root.join("data"),
            temp: &root.join("temp"),
        };
        fs::create_dir(store.data).unwrap();
        fs::create_dir(store.temp).unwrap();
        let (id, draft) = store.begin(0).unwrap();
        let mut session = owner(&draft, "silences", id);
        let mut project = (*session.project).clone();
        // No picture starts between the first two.
        let at = |picture: i64| picture * SECOND / 30;
        let [one, two, three] = [
            1..at(18) + 10,
            at(18) + 20..at(38),
            at(41)..project.duration,
        ];
        project.pauses = vec![one.clone(), two.clone(), three.clone()];
        session.editor = Arc::new(Editor::new(&project));
        session.project = Arc::new(project.clone());
        Slot::Recovery.save(&draft, &project).unwrap();
        *session.source.write().unwrap() = Some(WorkingCopy::resume(&draft, project).unwrap());
        WINDOWS.lock().unwrap().push(session);
        let steps = [
            Change::AcceptPauses(None),
            // The one that is left can't leave, alone or with others.
            Change::AcceptPauses(None),
            Change::AcceptPauses(Some(0)),
            Change::Undo,
            Change::AcceptPauses(Some(1)),
            Change::AcceptPauses(None),
            Change::Undo,
            Change::Redo,
            Change::Undo,
            Change::Undo,
            // The last picture starts before the end of this last one, and the film goes on.
            Change::Pauses(vec![one.clone(), at(41)..at(59) + 10]),
            Change::AcceptPauses(None),
        ];
        let made = steps.map(|change| {
            let grant = with_session("silences", |s| s.view.preview.clone().unwrap()).unwrap();
            let done = revise("silences", &store, &grant, change, || Ok(()), |_| Ok(()));
            let cuts = with_session("silences", |s| s.project.cuts.clone()).unwrap();
            (done.is_ok(), cuts)
        });
        WINDOWS.lock().unwrap().retain(|s| s.label != "silences");
        let disk = Slot::Recovery.open(&draft).unwrap().cuts;
        fs::remove_dir_all(root).unwrap();
        let without_two = vec![one.clone(), three.clone()];
        let without_one = vec![two.clone(), three];
        let wanted = [
            (true, without_two.clone()),
            (false, without_two.clone()),
            (false, without_two),
            (true, vec![]),
            (true, vec![two.clone()]),
            (true, without_one.clone()),
            (true, vec![two.clone()]),
            (true, without_one),
            (true, vec![two]),
            (true, vec![]),
            (true, vec![]),
            (true, vec![one.clone()]),
        ];
        assert_eq!(made, wanted);
        assert_eq!(disk, [one]);
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_an_export_never_replaces_a_file_and_leaves_nothing_once_cancelled() {
        let root = scratch("film-export");
        let (data, temp, work) = (root.join("data"), root.join("temp"), root.join("work"));
        let folder = root.join("exports");
        for dir in [&data, &temp, &work, &folder] {
            fs::create_dir(dir).unwrap();
        }
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let mut session = owner(&work, "exporting", 713);
        session.view.name = "film.mp4".into();
        let original = fs::read(work.join(crate::video_project::SOURCE)).unwrap();
        *session.source.write().unwrap() =
            Some(WorkingCopy::resume(&work, (*session.project).clone()).unwrap());
        let export = session.export.clone();
        WINDOWS.lock().unwrap().push(session);
        fs::write(folder.join("film.mp4"), b"another film").unwrap();
        let gif = GifOptions {
            fps: 10,
            width: 160,
            optimize: true,
            quality: 50,
        };
        let run =
            |gif, progress: &dyn Fn(i64, bool)| make("exporting", &store, &folder, gif, progress);
        check("exporting", "initial").unwrap();
        let decided = with_session("exporting", |s| s.rate().1).unwrap();
        assert_eq!(decided, Some(80));
        // Known once for these settings, unknown for others and for another picture.
        let known = |change: &dyn Fn(&mut Session)| {
            let mut other = with_session("exporting", |s| s.clone()).unwrap();
            change(&mut other);
            other.answer().is_some()
        };
        assert!(known(&|_| ()));
        assert!(!known(&|s| s.view.preview = Some("edited".into())));
        assert!(!known(&|s| {
            let size = delivery::Size::Percent(50);
            Arc::make_mut(&mut s.project).movie = Some(Movie {
                size,
                ..Default::default()
            });
        }));
        // Never more than the rate of the settings, and that one as it is when it was typed.
        let decided = |spent, rate| {
            let mut other = with_session("exporting", |s| s.clone()).unwrap();
            let movie = Movie {
                rate,
                ..Default::default()
            };
            Arc::make_mut(&mut other.project).movie = Some(movie);
            other.checks = vec![Check {
                preview: other.view.preview.clone(),
                of: other.asked().1,
                answer: Ok(Some(spent)),
            }];
            other.rate()
        };
        let high = Rate::Quality(Quality::High);
        assert_eq!(decided(9_000, high), (9_000, Some(80)));
        assert_eq!(decided(u32::MAX, high), (2_000_000, None));
        assert_eq!(decided(u32::MAX, Rate::Kbps(300)), (300_000, None));
        assert_eq!(decided(9_000, Rate::Kbps(300)), (9_000, None));
        let made = [run(None, &|_, _| ()), run(Some(gif), &|_, _| ())];
        // Clicks alone are a sound the film is checked for.
        fs::write(
            work.join(crate::video_project::gestures::NAME),
            "[0,[9,9,\"Arrow\",{\"Down\":\"Left\"}]]\n",
        )
        .unwrap();
        with_session("exporting", |s| {
            let project = Arc::make_mut(&mut s.project);
            project.audio.clear();
            project.gestures = Some([0; 32]);
            let pointer = serde_json::json!({ "scale": 1.0, "look": { "click": true } });
            project.pointer = Some(serde_json::from_value(pointer).unwrap());
            // The file has the size its project asks for.
            project.movie = Some(Movie {
                size: delivery::Size::Percent(50),
                ..Default::default()
            });
        })
        .unwrap();
        let clicked = run(None, &|_, _| ());
        // A GIF has its own width, whatever the size of the movie.
        let wide = run(Some(GifOptions { width: 240, ..gif }), &|_, _| ());
        let cancelled = run(None, &|_, _| {
            export.fetch_add(1, Ordering::SeqCst);
        });
        // The disk fills up on the way.
        crate::video_project::recovery::full_after(12);
        let full = run(None, &|_, _| ());
        WINDOWS.lock().unwrap().retain(|s| s.draft != 713);
        let closed = run(None, &|_, _| ());
        let mut names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(made, [Ok(false), Ok(false)]);
        assert_eq!((clicked, wide), (Ok(false), Ok(false)));
        assert_eq!(cancelled, Err("cancelled".into()));
        assert!(full.is_err_and(|error| error != "cancelled"));
        assert!(closed.is_err());
        assert_eq!(
            names,
            [
                "film-2.gif",
                "film-2.mp4",
                "film-3.mp4",
                "film.gif",
                "film.mp4"
            ]
        );
        // Its header gives its width and its height.
        let wide = fs::read(folder.join("film-2.gif")).unwrap();
        assert_eq!(wide[6..10], [240, 0, 135, 0]);
        let size = |name| {
            let film = media::Frames::open(&folder.join(name), None).unwrap();
            (film.width, film.height)
        };
        assert_eq!(
            (size("film-2.mp4"), size("film-3.mp4")),
            ((320, 180), (160, 90))
        );
        assert_eq!(fs::read(folder.join("film.mp4")).unwrap(), b"another film");
        assert_eq!(
            fs::read(work.join(crate::video_project::SOURCE)).unwrap(),
            original
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_the_edits_go_on_during_an_export_until_one_hides_more() {
        let root = scratch("edited-export");
        let (data, temp, folder) = (root.join("data"), root.join("temp"), root.join("exports"));
        for dir in [&data, &temp, &folder] {
            fs::create_dir(dir).unwrap();
        }
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let (id, draft) = store.begin(0).unwrap();
        let mut session = owner(&draft, "going-on", id);
        session.view.name = "film.mp4".into();
        let first = session.project.clone();
        Slot::Recovery.save(&draft, &first).unwrap();
        *session.source.write().unwrap() =
            Some(WorkingCopy::resume(&draft, (*first).clone()).unwrap());
        WINDOWS.lock().unwrap().push(session);
        let edit = |change| {
            let grant = with_session("going-on", |s| s.view.preview.clone().unwrap()).unwrap();
            revise("going-on", &store, &grant, change, || Ok(()), |_| Ok(()))
        };
        // Each change lands while the film is being made.
        let export = |gif, changes: Vec<Change>| {
            let changes = std::cell::RefCell::new(changes);
            make("going-on", &store, &folder, gif, |_, _| {
                for change in changes.take() {
                    edit(change).unwrap();
                }
            })
        };
        let during = |changes| export(None, changes);
        let mask = |side| Change::Mask {
            index: None,
            span: 0..SECOND,
            rect: [0., 0., side, side],
        };
        let speed = Change::Speed {
            index: None,
            span: 0..first.duration,
            percent: 200,
            muted: false,
            enter: 0,
            exit: 0,
        };
        let alone = during(vec![]);
        let faster = during(vec![speed]);
        let undone = during(vec![Change::Undo]);
        // What a search found is no edit of the film.
        let found = during(vec![Change::Waits(vec![0..1, 2..SECOND])]);
        // A GIF lets nothing be heard.
        let gif = GifOptions {
            fps: 10,
            width: 64,
            optimize: true,
            quality: 50,
        };
        let silence = Change::Silence {
            index: None,
            span: 0..SECOND,
        };
        let silent = export(Some(gif), vec![silence]);
        // Neither its settings nor its source follow the page.
        let kept = freeze("going-on", Making::Movie, |film| {
            let busy = film.session.rendering.try_lock().is_err();
            let before = film.session.asked().1;
            with_session("going-on", |s| s.screen.fps.store(7, Ordering::SeqCst))?;
            assert!(busy && film.session.asked().1 == before);
            Ok(())
        });
        let regretted = during(vec![mask(90.), Change::Undo]);
        let hidden = during(vec![mask(90.)]);
        // The mask was there: without it, then with it again, the film still hides as much.
        let shown = during(vec![Change::Undo, Change::Redo]);
        let cut = during(vec![Change::Remove(0..SECOND / 2)]);
        // Another one was on its way when the last picture was written, and lands after it.
        let late = std::thread::scope(|scope| {
            let (started, wait) = std::sync::mpsc::channel();
            let (folder, edit, mask) = (&folder, &edit, &mask);
            scope.spawn(move || {
                wait.recv().unwrap();
                land("going-on", || {
                    let stage = fs::read_dir(folder)
                        .unwrap()
                        .map(|entry| entry.unwrap().path())
                        .find(|path| path.is_dir())
                        .unwrap();
                    let file = fs::read_dir(stage).unwrap().next().unwrap().unwrap().path();
                    // Nobody writes it any more.
                    while fs::File::options().append(true).open(&file).is_err() {
                        std::thread::yield_now();
                    }
                    edit(mask(120.))
                })
                .unwrap();
            });
            make("going-on", &store, folder, None, |_, _| {
                let _ = started.send(());
            })
        });
        let left = with_session("going-on", |s| s.exporting.is_some()).unwrap();
        WINDOWS.lock().unwrap().retain(|s| s.label != "going-on");
        let mut names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let lengths = ["film.mp4", "film-2.mp4", "film-3.mp4"].map(|name| {
            let path = folder.join(name);
            let film = media::Frames::open(&path, None).unwrap();
            film.length(&path).unwrap()
        });
        fs::remove_dir_all(root).unwrap();
        assert_eq!([alone, faster, undone], [Ok(false), Ok(true), Ok(true)]);
        assert_eq!([found, kept], [Ok(false), Ok(false)]);
        assert_eq!(silent, Ok(true));
        for ended in [regretted, hidden, late] {
            assert_eq!(ended, Err("protection added".into()));
        }
        assert_eq!(shown, Ok(false));
        assert_eq!(cut, Err("protection added".into()));
        assert!(!left);
        assert_eq!(
            names,
            [
                "film-2.mp4",
                "film-3.mp4",
                "film-4.mp4",
                "film-5.mp4",
                "film.gif",
                "film.mp4"
            ]
        );
        // The film is the one asked for, whatever its speed became.
        let whole = first.duration;
        for (length, wanted) in lengths.into_iter().zip([whole, whole, whole / 2]) {
            assert!((length - wanted).abs() < SECOND / 10, "{length} {wanted}");
        }
    }

    #[test]
    fn a_guide_leaves_whole_as_it_is_shown_or_not_at_all() {
        let root = scratch("guide-export");
        let (data, temp, folder) = (root.join("data"), root.join("temp"), root.join("exports"));
        for dir in [&data, &temp, &folder] {
            fs::create_dir(dir).unwrap();
        }
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let (id, draft) = store.begin(0).unwrap();
        let mut session = owner(&draft, "explained", id);
        session.view.name = "film.mp4".into();
        let project = session.project.clone();
        Slot::Recovery.save(&draft, &project).unwrap();
        *session.source.write().unwrap() =
            Some(WorkingCopy::resume(&draft, (*project).clone()).unwrap());
        WINDOWS.lock().unwrap().push(session);
        let grant = || with_session("explained", |s| s.view.preview.clone().unwrap()).unwrap();
        let edit =
            |change| revise("explained", &store, &grant(), change, || Ok(()), |_| Ok(())).unwrap();
        let guide = |texts: &[&str]| {
            let step = |(n, text): (usize, &&str)| guide::Step {
                at: n as i64 * SECOND / 2,
                text: text.to_string(),
                frame: None,
            };
            Change::Guide(Some(guide::Guide {
                title: "Words".into(),
                steps: texts.iter().enumerate().map(step).collect(),
            }))
        };
        // Each change lands while the pictures are being made.
        let export = |shown: &str, print: Option<Print>, changes: Vec<Change>| {
            let changes = std::cell::RefCell::new(changes);
            freeze("explained", Making::Guide, |film| {
                explain(film, shown, &store, &folder, print, |_| {
                    changes.take().into_iter().for_each(edit)
                })
            })
        };
        let empty = export("initial", None, vec![]);
        edit(guide(&["one", "secret", "three"]));
        // The film is the same: the page keeps the pictures it shows.
        assert_eq!(grant(), "initial");
        edit(Change::Remove(SECOND / 4..SECOND * 3 / 4));
        let stale = export("initial", None, vec![]);
        let sheets = std::cell::RefCell::new(vec![]);
        let print = |page: String, pictures: Vec<Vec<u8>>| {
            sheets.borrow_mut().push((page, pictures));
            Ok(b"%PDF-".to_vec())
        };
        let made = [None, Some(&print as Print), None].map(|print| export(&grant(), print, vec![]));
        let broken = export(&grant(), Some(&|_, _| Err("print failed".into())), vec![]);
        let reworded = export(&grant(), None, vec![guide(&["one", "", "3"])]);
        let excluded = export(&grant(), Some(&print), vec![guide(&["one"])]);
        let hidden = Change::Mask {
            index: None,
            span: 0..SECOND,
            rect: [0., 0., 90., 90.],
        };
        let hidden = export(&grant(), None, vec![hidden]);
        // What says nothing of the film or of the guide leaves it alone.
        let marked = export(
            &grant(),
            Some(&print),
            vec![Change::Waits(vec![0..1, 2..3])],
        );
        WINDOWS.lock().unwrap().retain(|s| s.label != "explained");
        let list = |path: &Path| {
            let entries = fs::read_dir(path).unwrap();
            let name = |entry: fs::DirEntry| entry.file_name().into_string().unwrap();
            let mut names: Vec<_> = entries.map(|entry| name(entry.unwrap())).collect();
            names.sort();
            names
        };
        assert_eq!(empty, Err("empty guide".into()));
        assert_eq!(stale, Err("expired project".into()));
        assert_eq!(
            [made, [marked.clone(), marked.clone(), marked]].concat(),
            [const { Ok(false) }; 6]
        );
        assert_eq!(broken, Err("print failed".into()));
        assert_eq!(
            [reworded, excluded, hidden],
            [const { Err::<bool, _>("guide changed") }; 3].map(|e| e.map_err(String::from))
        );
        let outputs = [
            "film - guide",
            "film - guide-2",
            "film - guide-2.pdf",
            "film - guide.pdf",
        ];
        assert_eq!(list(&folder), outputs);
        // The step of the passage that is removed leaves neither its words, its picture nor its number.
        let words = fs::read_to_string(folder.join("film - guide/guide.md")).unwrap();
        assert_eq!(
            words,
            "# Words\n\n1. one\n\n   ![1](1.jpg)\n\n2. three\n\n   ![2](2.jpg)\n"
        );
        assert_eq!(
            list(&folder.join("film - guide")),
            ["1.jpg", "2.jpg", "guide.md"]
        );
        let (page, pictures) = &sheets.borrow()[0];
        assert!(pictures.len() == 2 && page.contains("three") && !page.contains("secret"));
        let first = fs::read(folder.join("film - guide/1.jpg")).unwrap();
        assert!(first == pictures[0] && first.starts_with(&[0xff, 0xd8]));
        assert_eq!(fs::read_dir(data.join("video-exports")).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    /// It stands still in every passage that is tried, and is all noise between them.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_film_livelier_than_its_passages_keeps_to_its_rate() {
        let root = scratch("lively");
        let (work, folder) = (root.join("work"), root.join("exports"));
        let store = Storage {
            data: &root.join("data"),
            temp: &root.join("temp"),
        };
        for dir in [store.data, store.temp, &work, &folder] {
            fs::create_dir(dir).unwrap();
        }
        let mut session = owner(&work, "lively", 714);
        let source = work.join(crate::video_project::SOURCE);
        let mut writer =
            media::Writer::create(&source, (640, 360), (640, 360), 10, &[], 6.).unwrap();
        let mut noise = 1_u32;
        for n in 0..100 {
            let mut pixels = vec![40; 640 * 360 * 4];
            if !(4..16).contains(&(n % 20)) {
                pixels.fill_with(|| {
                    noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (noise >> 24) as u8
                });
            }
            writer.video(&pixels, n * SECOND / 10).unwrap();
        }
        writer.finish().unwrap();
        let project = Arc::make_mut(&mut session.project);
        project.audio.clear();
        project.size = (640, 360);
        project.duration = 10 * SECOND;
        project.sha256 = crate::video_project::digest(&fs::File::open(&source).unwrap()).unwrap();
        session.editor = Arc::new(Editor::new(&session.project));
        session.view.name = "film.mp4".into();
        session.screen.fps.store(10, Ordering::SeqCst);
        *session.source.write().unwrap() =
            Some(WorkingCopy::resume(&work, (*session.project).clone()).unwrap());
        WINDOWS.lock().unwrap().push(session);
        check("lively", "initial").unwrap();
        let (told, steady) = with_session("lively", |s| s.rate()).unwrap();
        assert_eq!(steady, Some(80));
        assert!(told < 500_000, "{told}");
        let told = std::cell::RefCell::new(Vec::new());
        make("lively", &store, &folder, None, |percent, again| {
            told.borrow_mut().push((again, percent));
        })
        .unwrap();
        // The page knows when it starts again, and why its progress goes back.
        let told = told.into_inner();
        assert!(told.is_sorted(), "{told:?}");
        assert!(told.contains(&(false, 0)) && told.contains(&(true, 0)));
        // The next one starts with what this one found.
        let next = with_session("lively", |s| s.rate()).unwrap();
        assert_eq!(next, (2_000_000, None));
        make("lively", &store, &folder, None, |_, again| assert!(!again)).unwrap();
        WINDOWS.lock().unwrap().retain(|s| s.draft != 714);
        // It ends as one that never tried anything else.
        let made = ["film.mp4", "film-2.mp4"].map(|n| fs::metadata(folder.join(n)).unwrap().len());
        assert!(made[0].abs_diff(made[1]) < made[1] / 10, "{made:?}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_read_only_poster_expires_when_its_owner_cuts_the_start() {
        let root = scratch("poster-grant");
        let session = owner(&root, "owner", 711);
        WINDOWS.lock().unwrap().push(session);
        let mut duplicate = existing(|s| s.label == "owner").unwrap().unwrap();
        duplicate.label = "duplicate".into();
        duplicate.view.preview = Some("copy".into());
        WINDOWS.lock().unwrap().push(duplicate);
        assert_eq!(poster("duplicate", "copy").unwrap(), [1]);
        with_session("owner", |s| {
            let next = Arc::make_mut(&mut s.editor)
                .apply(&s.project, Change::Remove(0..SECOND))
                .unwrap();
            s.project = Arc::new(next);
            s.png = Arc::new(vec![2]);
            s.view.preview = Some("current".into());
        })
        .unwrap();
        assert_eq!(poster("owner", "current").unwrap(), [2]);
        let expired = poster("duplicate", "copy");
        WINDOWS.lock().unwrap().retain(|s| s.draft != 711);
        fs::remove_dir_all(root).unwrap();
        assert!(expired.is_err());
    }

    #[test]
    fn a_history_entry_follows_the_latest_version_and_only_a_discarded_draft_gives_way() {
        let root = scratch("history-links");
        let store = Storage {
            data: &root.join("data"),
            temp: &root.join("temp"),
        };
        fs::create_dir(store.data).unwrap();
        fs::create_dir(store.temp).unwrap();
        let folder = |id: u128| root.join(format!("KeenShot-{id}"));
        let entry = |project: &str, saved: Option<&str>| Links {
            project: Some(project.into()),
            saved: saved.map(String::from),
        };
        // The history in memory: what `relink` changes even when its file cannot be written.
        let links = std::cell::RefCell::new(vec![Links::default()]);
        let locked = std::cell::Cell::new(false);
        let history: History = &|change| {
            for (id, links) in links.borrow_mut().iter_mut().enumerate() {
                change(id as u64, links);
            }
            if locked.get() {
                return Err("locked index".into());
            }
            Ok(())
        };
        let set = |to: Links| links.borrow_mut()[0] = to;
        let at = || links.borrow()[0].clone();
        // What Resume opens: nothing means the recording itself.
        let latest = || {
            let project = at().project?;
            store.latest(&project).unwrap().map(|entry| entry.folder)
        };
        let open = |source: &Path, previous: Option<&str>| {
            admit(&store, source, previous, history).unwrap().0
        };
        // Closed, then resumed: only what the draft holds is left.
        let save = |id| {
            let project = store.resume(id).unwrap().copy.project.clone();
            publish(&store, id, &project, &root, history).unwrap();
            let left = fs::read_dir(folder(id)).unwrap().count();
            assert_eq!(left, 3, "a private note left with the project");
            assert!(at().project != Some(id.to_string()) || at().saved.is_none());
        };
        let edit = |id: u128| {
            let mut project = store.resume(id).unwrap().copy.project.clone();
            project.revision += 1;
            project.silence.push(100..200);
            Slot::Recovery.save(&store.draft(id), &project).unwrap();
        };
        let start = || {
            let (id, draft) = store.begin(0).unwrap();
            Slot::Recovery.save(&draft, &fixture(&draft)).unwrap();
            edit(id);
            set(entry(&id.to_string(), None));
            id
        };

        // A draft from before the note opens and saves; then from the recent list, and back once discarded.
        let first = start();
        save(first);
        assert_eq!(latest(), Some(folder(first)));
        let second = open(&folder(first), Some(&first.to_string()));
        assert_eq!(latest(), Some(store.draft(second)));
        // Neither a draft that does not read for a moment nor a refused discard gives way.
        let slot = store.draft(second).join("project.json");
        fs::rename(&slot, root.join("aside")).unwrap();
        assert!(store.latest(&second.to_string()).is_err());
        fs::rename(root.join("aside"), &slot).unwrap();
        let before = at();
        use std::os::windows::fs::OpenOptionsExt;
        let busy = fs::File::options()
            .read(true)
            .share_mode(0)
            .custom_flags(0x0200_0000) // FILE_FLAG_BACKUP_SEMANTICS, to hold a folder
            .open(store.draft(second))
            .unwrap();
        assert!(discard(&store, second, history).is_err());
        drop(busy);
        assert_eq!(at(), before);
        discard(&store, second, history).unwrap();
        assert_eq!(latest(), Some(folder(first)));

        // Two drafts of one project, moved and opened by its file. The first is closed, resumed and saved.
        let moved = root.join("moved");
        fs::rename(folder(first), &moved).unwrap();
        let third = open(&moved, None);
        let other = open(&moved, None);
        assert_eq!(latest(), Some(store.draft(other)));
        edit(third);
        save(third);
        assert_eq!(latest(), Some(store.draft(other)));
        discard(&store, other, history).unwrap();
        assert_eq!(latest(), Some(folder(third)));
        // The other way round: the second is discarded before the first is saved.
        let fourth = open(&folder(third), Some(&third.to_string()));
        let other = open(&folder(third), None);
        discard(&store, other, history).unwrap();
        assert_eq!(latest(), Some(folder(third)));
        edit(fourth);
        save(fourth);
        assert_eq!(latest(), Some(folder(fourth)));
        store.forget(&fourth.to_string()).unwrap();
        assert_eq!(latest(), None);

        // Stopped once published, before the shelf knows: the recording, never the version before.
        let base = start();
        save(base);
        let index = store.data.join("video-recent.json");
        for discarded in [false, true] {
            set(entry(&base.to_string(), None));
            let stopped = open(&folder(base), None);
            let other = discarded.then(|| open(&folder(base), None));
            edit(stopped);
            let rows = fs::read(&index).unwrap();
            save(stopped);
            fs::write(&index, rows).unwrap();
            if let Some(other) = other {
                discard(&store, other, history).unwrap();
            }
            assert_eq!(latest(), None);
            // Nor does opening the older version bring the entry back to it.
            set(entry(&stopped.to_string(), Some(&base.to_string())));
            let older = open(&folder(base), None);
            assert_eq!(latest(), None);
            discard(&store, older, history).unwrap();
            assert_eq!(latest(), None);
        }

        // Another disk, and a film still read when the draft should go: saved all the same.
        let disk = std::env::current_exe().unwrap();
        let disk = disk
            .parent()
            .unwrap()
            .join(format!("links-{}", std::process::id()));
        let volume = |path: &Path| {
            path.canonicalize()
                .unwrap()
                .components()
                .next()
                .map(|c| c.as_os_str().to_owned())
        };
        if volume(disk.parent().unwrap()) != volume(&root) {
            fs::create_dir(&disk).unwrap();
            set(entry(&base.to_string(), None));
            let kept = open(&folder(base), None);
            edit(kept);
            let project = store.resume(kept).unwrap().copy.project.clone();
            let film = fs::File::options()
                .read(true)
                .share_mode(1)
                .open(store.draft(kept).join("source.mp4"))
                .unwrap();
            let saved = publish(&store, kept, &project, &disk, history);
            let found = latest();
            drop(film);
            assert!(store.sweep() && !store.draft(kept).exists());
            let public = disk.join(format!("KeenShot-{kept}"));
            let files = fs::read_dir(&public).unwrap().count();
            fs::remove_dir_all(&disk).unwrap();
            assert_eq!((saved, found, files), (Ok(None), Some(public), 3));
        } else {
            println!("One volume only: the move to another disk was not exercised.");
        }

        // Another film under the name of the first folder: its draft is not the entry's.
        set(entry(&base.to_string(), None));
        fs::rename(folder(base), root.join("elsewhere")).unwrap();
        fs::create_dir(folder(base)).unwrap();
        Slot::Saved
            .save(&folder(base), &fixture(&folder(base)))
            .unwrap();
        let stranger = open(&folder(base), None);
        assert_eq!((at(), latest()), (entry(&base.to_string(), None), None));
        discard(&store, stranger, history).unwrap();
        // Links written by an earlier version, on a discarded draft: the recording again.
        set(entry(&stranger.to_string(), Some(&fourth.to_string())));
        assert_eq!(latest(), None);

        // An index that cannot be written stops nothing, and the next try finds the same draft.
        let films = root.join("films");
        fs::create_dir(&films).unwrap();
        fs::copy(root.join("elsewhere/source.mp4"), films.join("0.mp4")).unwrap();
        locked.set(true);
        let draft = import(&store, &films, 0, history).unwrap();
        assert_eq!(latest(), Some(store.draft(draft)));
        let project = store.resume(draft).unwrap().copy.project.clone();
        reconnect(&store, draft, &folder(base), &project, history).unwrap();
        assert!(at().saved.is_some() && latest() == Some(store.draft(draft)));
        save(draft);
        let again = open(&folder(draft), None);
        assert_eq!(latest(), Some(store.draft(again)));

        // A drawing of a saved project is damaged: opened or found again, that project keeps its place and its entry.
        let drawn = start();
        let work = store.draft(drawn);
        let picture = drawings::tests::lay(&work, "rect", [0, 0, 9, 9], [255, 0, 0, 255]);
        let mut project = store.resume(drawn).unwrap().copy.project.clone();
        project.revision += 1;
        let span = 0..100;
        project.drawings.push(drawings::Drawing {
            span,
            picture,
            ..Default::default()
        });
        Slot::Recovery.save(&work, &project).unwrap();
        publish(&store, drawn, &project, &root, history).unwrap();
        let path = folder(drawn).join(drawings::NAME);
        let mut bytes = fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(path, bytes).unwrap();
        for again in ["opened", "reconnected"] {
            let id = open(&folder(drawn), None);
            let copy = store.resume(id).unwrap().copy;
            assert!(copy.lost && copy.project.drawings.is_empty());
            if again == "reconnected" {
                let found = copy.verify_location(&folder(drawn)).unwrap();
                reconnect(&store, id, &folder(drawn), &found, history).unwrap();
            }
            drop(copy);
            assert!(store.recent(&drawn.to_string(), None).is_ok(), "{again}");
            assert_eq!(latest(), Some(store.draft(id)), "{again}");
            discard(&store, id, history).unwrap();
            assert_eq!(latest(), Some(folder(drawn)), "{again}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_export_takes_the_whole_name_of_its_project() {
        for (name, expected) in [
            ("Demo v1.2 final", "Demo v1.2 final"),
            ("film.MP4", "film"),
            ("1797969.mp4", "KeenShot-1797969"),
            ("été", "été"),
        ] {
            assert_eq!(stem(name), expected);
        }
    }

    #[test]
    fn saved_descriptor_survives_a_failed_recent_update() {
        let root = scratch("missing-recent");
        let store = Storage {
            data: &root.join("data"),
            temp: &root.join("temp"),
        };
        fs::create_dir(store.data).unwrap();
        fs::create_dir(store.temp).unwrap();
        let (id, draft) = store.begin(0).unwrap();
        let project = fixture(&draft);
        Slot::Recovery.save(&draft, &project).unwrap();
        let index = store.data.join("video-recent.json");
        fs::create_dir(&index).unwrap();
        let result = save(&store, id, &project, &root);
        let saved = root.join(format!("KeenShot-{id}"));
        assert!(!draft.exists() && index.is_dir());
        assert_eq!(Slot::Saved.open(&saved).unwrap(), project);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(result, Ok(Some(saved.join("project.json"))));
    }

    /// A film with drawings goes at 30 pictures a second at least, however few its source has.
    #[test]
    fn a_poster_without_its_drawings_still_says_the_rate_of_the_film() {
        let root = scratch("poster-rate");
        let mut project = fixture(&root);
        let source = root.join(crate::video_project::SOURCE);
        let mut writer =
            media::Writer::create(&source, project.size, project.size, 12, &[1, 1], SCREEN_BPP)
                .unwrap();
        for i in 0..24 {
            let time = i * SECOND / 12;
            writer.video(&vec![40; 320 * 180 * 4], time).unwrap();
            for track in 0..2 {
                writer.audio(track, &[0; 4000], time).unwrap();
            }
        }
        writer.finish().unwrap();
        let film = fs::File::open(&source).unwrap();
        project.sha256 = crate::video_project::digest(&film).unwrap();
        let record = drawings::tests::sample("rect", [0, 0, 40, 40], [255, 0, 0, 255]);
        let picture = drawings::add(&root, &record, project.size).unwrap();
        let rate = |project: &Project, limit| {
            let copy = WorkingCopy::resume(&root, project.clone()).unwrap();
            let (_, fps, undrawn) = poster_within(&copy, project, limit).unwrap();
            (fps, undrawn)
        };
        assert_eq!(rate(&project, Duration::ZERO), (12, false));
        project.drawings.push(drawings::Drawing {
            span: 0..SECOND,
            picture,
            ..Default::default()
        });
        let rates = [Duration::from_secs(60), Duration::ZERO].map(|limit| rate(&project, limit));
        fs::remove_dir_all(root).unwrap();
        assert_eq!(rates, [(30, false), (30, true)]);
    }

    #[test]
    fn preview_masks_the_whole_frame_across_a_cut_and_refuses_a_mismatched_address() {
        let root = scratch("poster");
        let mut project = fixture(&root);
        project.masks.push((21..22, [30., 0., 40., 180.]));
        let draft = WorkingCopy::resume(&root, project).unwrap();
        let poster = image::load_from_memory(&poster_for(&draft, &draft.project).unwrap().0)
            .unwrap()
            .into_rgba8();
        assert_eq!(poster.get_pixel(1, 1).0, [0, 0, 0, 255]);
        assert!(poster.get_pixel(20, 1).0[0] > 20);
        assert_eq!(poster.get_pixel(31, 1).0, [0, 0, 0, 255]);
        assert!(super::poster("library", "unknown").is_err());
        drop(draft);
        fs::remove_dir_all(root).unwrap();
    }
}
