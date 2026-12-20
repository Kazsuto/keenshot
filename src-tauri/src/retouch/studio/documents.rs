use crate::retouch::*;
pub use crate::video_project::shelf::Entry;
use crate::video_project::{shelf::Draft, storage::Storage, Project, WorkingCopy};
use std::sync::Arc;
use tauri::Manager;
use windows::core::GUID;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Open {
    Pick,
    Library(String),
    Draft(String),
    Recent(String),
    Locate(String),
    Forget(String),
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Info,
    Save,
    Keep,
    Discard,
    Reconnect,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct View {
    name: String,
    size: (u32, u32),
    duration_ms: i64,
    tracks: usize,
    recovered: bool,
    read_only: bool,
    preview: Option<String>,
}

#[derive(Clone)]
struct Session {
    label: String,
    origin: Option<PathBuf>,
    draft: u128,
    project: Arc<Project>,
    png: Arc<Vec<u8>>,
    view: View,
}

// Serialize admission, index changes and retirement on background threads.
// Destruction and tile reads must never wait for I/O on the UI thread.
static OPERATIONS: Mutex<()> = Mutex::new(());
static WINDOWS: Mutex<Vec<Session>> = Mutex::new(Vec::new());

fn profile(
    app: &AppHandle,
    run: impl FnOnce(Storage<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let (data, temp) = paths(app)?;
    let _operation = OPERATIONS.lock().map_err(text)?;
    run(Storage {
        data: &data,
        temp: &temp,
    })
}

#[cfg(not(test))]
fn paths(app: &AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let data = crate::data_dir(app)?;
    fs::create_dir_all(&data).map_err(text)?;
    Ok((data, std::env::temp_dir()))
}
#[cfg(test)]
fn paths(app: &AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let root = app.state::<PathBuf>();
    Ok((root.join("drafts"), root.join("cache")))
}

#[cfg(not(test))]
fn choose(window: &WebviewWindow, save: bool) -> Result<Option<PathBuf>, String> {
    let owner = window.hwnd().map_err(text)?.0 as isize;
    if save {
        shell::pick_folder(owner, window.app_handle().path().video_dir().map_err(text)?)
    } else {
        shell::pick_video_project(owner)
    }
}
#[cfg(test)]
fn choose(window: &WebviewWindow, save: bool) -> Result<Option<PathBuf>, String> {
    let root = window.state::<PathBuf>();
    let name = if save { "save.txt" } else { "pick.txt" };
    Ok(fs::read_to_string(root.join(name))
        .map_err(text)?
        .lines()
        .next()
        .map(PathBuf::from))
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
    let (data, temp) = paths(app)?;
    let _operation = OPERATIONS.lock().map_err(text)?;
    Storage {
        data: &data,
        temp: &temp,
    }
    .entries()
}

pub fn open(window: &WebviewWindow, request: Open) -> Result<(), String> {
    let app = window.app_handle();
    match request {
        Open::Pick => {
            if let Some(path) = choose(window, false)? {
                open_file(app, path)?
            }
        }
        Open::Library(name) => {
            if name.contains(['/', '\\', ':']) || !shell::has_extension(Path::new(&name), &["mp4"])
            {
                return Err("invalid library video".into());
            }
            open_file(app, settings::folder(app)?.join(name))?;
        }
        Open::Draft(id) => {
            if crate::record::busy() {
                return Err("recording".into());
            }
            take(app, id.parse().map_err(text)?)?;
        }
        Open::Forget(id) => profile(app, |store| store.forget(&id))?,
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
    let (id, copy) = store.receive(source)?;
    store.remember(source, &copy.project, previous)?;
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
        },
        Some(source.to_owned()),
        name,
    )
}

pub fn take(app: &AppHandle, id: u128) -> Result<(), String> {
    profile(app, |store| {
        if let Some(session) = existing(|s| s.draft == id)? {
            return show(app, session);
        }
        present(app, store.resume(id)?, None, id.to_string())
    })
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

// Use the same source clock and masks as the renderer. The first frame
// can extend beyond a cut. Protect its entire span before scaling.
fn first(copy: &WorkingCopy) -> Result<Vec<u8>, String> {
    let project = &copy.project;
    let timeline = project.timeline()?;
    let kept = &timeline.segments().first().ok_or("empty project")?.source;
    let mut frames = media::Frames::decode(&copy.source, None, true)?;
    if (frames.width, frames.height) != project.size {
        return Err("video changed".into());
    }
    if kept.start > 0 {
        frames.seek(kept.start - 1)?;
    }
    let (time, mut pixels) = frames
        .next_bgra(kept.start)?
        .filter(|(at, _)| *at < kept.end)
        .ok_or("no visible frame")?;
    let until = frames.next_bgra(i64::MIN)?.map_or(i64::MAX, |(t, _)| t);
    if until <= time {
        return Err("invalid frame order".into());
    }
    media::mask_picture(&project.masks, &mut pixels, project.size, kept.start..until)?;
    crate::capture::opaque_rgba(&mut pixels);
    let image =
        image::RgbaImage::from_raw(frames.width, frames.height, pixels).ok_or("invalid frame")?;
    let scale = (960.0 / f64::from(frames.width.max(frames.height))).min(1.0);
    crate::output::encode(
        &thumbs::scaled(&image, scale),
        crate::output::Format::Png,
        100,
    )
}

fn present(
    app: &AppHandle,
    draft: Draft,
    origin: Option<PathBuf>,
    name: String,
) -> Result<(), String> {
    let png = first(&draft.copy)?;
    let p = draft.copy.project;
    let view = View {
        name,
        size: p.size,
        duration_ms: p.timeline()?.duration() / (SECOND / 1000),
        tracks: p.audio.len(),
        recovered: draft.recovered,
        read_only: false,
        preview: None,
    };
    show(
        app,
        Session {
            label: String::new(),
            origin,
            draft: draft.id,
            project: Arc::new(p),
            png: Arc::new(png),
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
}

pub fn poster(label: &str, token: &str) -> Result<Vec<u8>, String> {
    let sessions = WINDOWS.lock().map_err(text)?;
    let s = sessions
        .iter()
        .find(|s| s.label == label && s.view.preview.as_deref() == Some(token))
        .ok_or("expired preview")?;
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

pub fn document(window: &WebviewWindow, action: Action) -> Result<Option<View>, String> {
    let label = window.label();
    let app = window.app_handle();
    if action == Action::Info {
        return with_session(label, |s| Some(s.view.clone()));
    }
    if action != Action::Keep && with_session(label, |s| s.view.read_only)? {
        return Err("read only".into());
    }
    let path = match action {
        Action::Save | Action::Reconnect => match choose(window, action == Action::Save)? {
            Some(path) => Some(path),
            None => return with_session(label, |s| Some(s.view.clone())),
        },
        _ => None,
    };
    profile(app, |store| {
        let session = with_session(label, |s| {
            if action == Action::Reconnect {
                s.view.preview = None;
                s.png = Arc::default();
            }
            s.clone()
        })?;
        let id = session.draft;
        match action {
            Action::Save => {
                if session.view.preview.is_none() {
                    return Err("review protections".into());
                }
                let parent = path.as_deref().ok_or("missing destination")?;
                let name = format!("KeenShot-{id}");
                store.save_current(id, &session.project, parent, &name)?;
                store.remember(&parent.join(name), &session.project, None)?;
            }
            Action::Discard => store.abandon(id)?,
            Action::Reconnect => {
                let source = folder(path.as_deref().ok_or("missing project")?)?;
                let draft = store.resume(id)?;
                if draft.copy.project != *session.project {
                    return Err("stale draft".into());
                }
                let project = draft.copy.verify_location(source)?;
                let png = first(&draft.copy)?;
                let next = token()?;
                store.remember(source, &project, None)?;
                return with_session(label, |s| {
                    s.view.preview = Some(next);
                    s.png = Arc::new(png);
                    s.origin = Some(source.to_owned());
                });
            }
            Action::Keep => (),
            Action::Info => return Err("invalid operation".into()),
        }
        closed(app, label);
        Ok(())
    })?;
    if action == Action::Reconnect {
        return with_session(label, |s| Some(s.view.clone()));
    }
    window.destroy().map_err(text)?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::tests::{fixture, scratch};

    #[test]
    fn preview_masks_the_whole_frame_across_a_cut_and_refuses_a_mismatched_address() {
        let root = scratch("poster");
        let mut project = fixture(&root);
        project.masks.push((21..22, [30., 0., 40., 180.]));
        let draft = WorkingCopy::resume(&root, project).unwrap();
        let poster = image::load_from_memory(&first(&draft).unwrap())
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
