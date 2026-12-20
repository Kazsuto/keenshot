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
    History(u64),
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
    SaveAs,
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
    destination: Option<PathBuf>,
    saved: Option<PathBuf>,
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
    let (data, temp) = settings::roots(app)?;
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
                let (path, linked) = crate::history::video(app, id)?;
                if let Some(linked) = linked {
                    if let Some(entry) = store.entries()?.into_iter().find(|row| row.id == linked) {
                        if entry.bytes.is_some() {
                            return resume(app, &store, linked.parse().map_err(text)?);
                        }
                        let (source, _lock) = store.recent(&linked, None)?;
                        return receive(app, &store, &source, Some(&linked));
                    }
                }
                let draft = store.import(
                    path.parent().ok_or("missing history")?,
                    &format!("{id}.mp4"),
                )?;
                crate::history::associate(app, id, draft)?;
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
    // Opening a checked descriptor is also the recovery path when the
    // recent index is unavailable. The private copy is already durable.
    if let Err(error) = store.remember(source, &copy.project, previous, None) {
        eprintln!("video recent update failed: {error}");
    }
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
    profile(app, |store| resume(app, &store, id))
}

fn resume(app: &AppHandle, store: &Storage<'_>, id: u128) -> Result<(), String> {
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
        // Changing preferences must never redirect an open document.
        destination: settings::get(app).project_folder,
        saved: None,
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
        Action::Save => with_session(label, |s| s.view.destination.clone())?,
        _ => None,
    };
    let path =
        if path.is_none() && matches!(action, Action::Save | Action::SaveAs | Action::Reconnect) {
            match choose(window, action != Action::Reconnect)? {
                Some(path) => Some(path),
                None => return with_session(label, |s| Some(s.view.clone())),
            }
        } else {
            path
        };
    let mut report_save = false;
    profile(app, |store| {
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
        match action {
            Action::Save | Action::SaveAs => {
                if session.view.preview.is_none() {
                    return Err("review protections".into());
                }
                let parent = path.as_deref().ok_or("missing destination")?;
                if let Some(saved) = save(&store, id, &session.project, parent)? {
                    report_save = true;
                    return with_session(label, |s| {
                        s.view.saved = Some(saved);
                        s.view.read_only = true;
                    });
                }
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
                store.remember(source, &project, None, None)?;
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
    if report_save || action == Action::Reconnect {
        return with_session(label, |s| Some(s.view.clone()));
    }
    window.destroy().map_err(text)?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::tests::{fixture, scratch};
    use crate::video_project::Slot;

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
