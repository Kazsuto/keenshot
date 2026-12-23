//! An isolated Tauri application. Device injection is below the command
//! handlers and transport. No ordinary startup, input hooks or desktop reads.
use super::*;
use crate::audio::{apps::App, tests::Feed};
use crate::{
    commands,
    video_project::gestures::{Motion, Shape},
};
use serde_json::json;
use std::io::BufRead;

static BAR_VISIBLE: AtomicBool = AtomicBool::new(true);
static MIC_PRESENT: AtomicBool = AtomicBool::new(true);
// "Musique" closes, and comes back as another application.
static MUSIC: AtomicU64 = AtomicU64::new(1);
// The browser starts another program during the take.
static PROGRAM_OPENED: AtomicBool = AtomicBool::new(false);
// What the applications contain cannot be read.
static UNREADABLE: AtomicBool = AtomicBool::new(false);
static SCREEN_PRESENT: AtomicBool = AtomicBool::new(true);
// "Musique" runs, but its sound does not open, or it has none left.
static MUSIC_MUTE: AtomicBool = AtomicBool::new(false);
static WEB_SILENT: AtomicBool = AtomicBool::new(false);
static MUSIC_SILENT: AtomicBool = AtomicBool::new(false);
// At the next picture, the draft can no longer be written, like a full disk; `STALE`: with no picture either.
static FULL: AtomicBool = AtomicBool::new(false);
static STALE: AtomicBool = AtomicBool::new(false);
static LOCKED: Mutex<Vec<fs::File>> = Mutex::new(Vec::new());
static VIDEO_PRESENT: AtomicBool = AtomicBool::new(true);
static SIGNALS: Mutex<Vec<(Feed, i16)>> = Mutex::new(Vec::new());
static DATE: AtomicU64 = AtomicU64::new(0);

pub fn manual(window: &WebviewWindow) -> bool {
    window.label() == "overlay-0"
}
pub fn visible(bar: isize) -> bool {
    bar != 0 && BAR_VISIBLE.load(SeqCst)
}
pub fn paths(app: &AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let root = app.state::<PathBuf>();
    Ok((root.join("drafts"), root.join("cache")))
}
pub fn settings(app: &AppHandle) -> Settings {
    settings::get(app)
}

fn initial() -> Settings {
    Settings {
        language: settings::Language::Fr,
        updates: false,
        agents: true,
        solid: true,
        freeze: false,
        hide_icons: false,
        loupe: false,
        video_fps: 30,
        rec_bar: false,
        rec_gif: true,
        rec_keys: true,
        keys_all: true,
        rec_clicks: true,
        rec_mic: false,
        rec_system: false,
        rec_countdown: true,
        rec_countdown_seconds: 1,
        ..Default::default()
    }
}
pub fn screen(_: &WebviewWindow) -> Result<(isize, f64, (u32, u32)), String> {
    Ok((0, 1., (1920, 1080)))
}

/// A window of the fixture alone, moved by the injected events.
#[derive(Clone)]
pub struct Target;
static WINDOW: Mutex<(Seen, (u32, u32))> = Mutex::new((Seen::Shown, (400, 300)));
impl Target {
    pub fn open(id: isize) -> Result<Self, String> {
        (id == 7).then_some(Target).ok_or("unknown window".into())
    }
    pub fn seen(&mut self) -> Seen {
        WINDOW.lock().unwrap().0
    }
    pub fn size(&self) -> Option<(u32, u32)> {
        Some(WINDOW.lock().unwrap().1)
    }
}

pub fn show(
    _: &WebviewWindow,
    request: &Request,
    isolated: bool,
    settings: &Settings,
) -> Result<(), String> {
    eprintln!("isolated window {isolated}");
    let bar = crate::record::state().project.map(|p| p.bar());
    eprintln!("bar {bar:?}");
    assert!(settings.rec_bar && !settings.rec_keys && !settings.rec_clicks);
    assert!(!request.gif && request.agent.is_none());
    if !BAR_VISIBLE.load(SeqCst) {
        return Err(NO_BAR.into());
    }
    eprintln!(
        "bar required, no keys or click drawing, embedded cursor {}",
        settings.rec_cursor
    );
    Ok(())
}
static TAKEN: AtomicBool = AtomicBool::new(false);
pub fn marking(_: &AppHandle, on: bool) -> Option<&'static str> {
    eprintln!("mark shortcut {on}");
    (on && TAKEN.load(SeqCst)).then_some("projectMarkTaken")
}
/// The window is real, and so is what Windows says of it.
pub fn prompter(app: &AppHandle, _: &Request) -> Result<(), String> {
    let window = app.get_webview_window("prompter-1").unwrap();
    let hidden = crate::surfaces::excluded(window.hwnd().map_err(crate::text)?);
    eprintln!("prompter excluded {hidden}");
    hidden.then_some(()).ok_or(EXPOSED.into())
}
/// The window of the drawings is real, and shown by the real code where the script put it. Only the keyboard is not
/// taken, and Windows can neither click nor activate it.
pub fn board(app: &AppHandle, _: &Request, _: Option<&Target>) -> Result<String, String> {
    let window = match surfaces::boards(app).next() {
        Some(window) => window,
        None => again(app),
    };
    let handle = window.hwnd().map_err(crate::text)?;
    let hidden = surfaces::excluded(handle);
    eprintln!("drawings excluded {hidden}");
    if !hidden {
        return Err(EXPOSED.into());
    }
    let mut at = Default::default();
    // SAFETY: a window of this trial and a writable local.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(handle, &mut at) }
        .map_err(crate::text)?;
    PLACE.get_or_init(|| (at.left, at.top, at.right - at.left, at.bottom - at.top));
    sheet::adopt(&window)?;
    disable(app);
    Ok(window.label().into())
}
/// Tauri enables a window each time it changes its style. Runs right after, on the same thread.
fn disable(app: &AppHandle) {
    let ui = app.clone();
    let asked = app.run_on_main_thread(move || {
        for window in surfaces::boards(&ui) {
            // SAFETY: a window of this trial, on its own thread.
            let _ = unsafe {
                windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                    window.hwnd().unwrap(),
                    false,
                )
            };
        }
    });
    asked.unwrap();
}
static PLACE: std::sync::OnceLock<sheet::Place> = std::sync::OnceLock::new();
fn again(app: &AppHandle) -> WebviewWindow {
    let window = trial_window(app, "draw-2", "draw", (320., 180.)).unwrap();
    eprintln!("hidden draw-2 {}", window.hwnd().unwrap().0 as isize);
    window
}
fn trial_window(
    app: &AppHandle,
    label: &str,
    route: &str,
    (width, height): (f64, f64),
) -> tauri::Result<WebviewWindow> {
    let url = format!("index.html?surface={route}&studio=1");
    tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::App(url.into()))
        .visible(false)
        .focused(false)
        .focusable(false)
        .skip_taskbar(true)
        .decorations(false)
        .resizable(false)
        .disable_drag_drop_handler()
        .data_directory(app.state::<PathBuf>().join("profile"))
        .inner_size(width, height)
        .content_protected(label.starts_with("prompter-") || label.starts_with("draw-"))
        .build()
}
/// Hidden where the app closes it: the script knows this one.
fn put_away(app: &AppHandle) {
    sheet::forget();
    for window in surfaces::boards(app) {
        window.hide().unwrap();
    }
    disable(app);
}
static FOLLOWED: Mutex<Option<bool>> = Mutex::new(None);
pub fn follow(app: &AppHandle, _: &Request, _: Option<&Target>, seen: bool) {
    if FOLLOWED.lock().unwrap().replace(seen) != Some(seen) {
        eprintln!("drawings over the film {seen}");
    }
    sheet::lay(app, PLACE.get().copied().filter(|_| seen));
    disable(app);
}
pub fn unboard(app: &AppHandle) {
    eprintln!("drawings closed");
    put_away(app);
}
pub fn reach(app: &AppHandle, on: bool) {
    eprintln!("pointer draws {on}");
    sheet::reach(app, on);
    disable(app);
}
static TYPING: AtomicBool = AtomicBool::new(false);
pub fn typing() -> bool {
    TYPING.load(SeqCst)
}
pub fn keyboard(app: &AppHandle, on: bool) {
    eprintln!("keyboard in the drawings {on}");
    TYPING.store(on, SeqCst);
    sheet::open_to_keyboard(app, on);
    disable(app);
}
pub fn release(_: &AppHandle) {
    eprintln!("keyboard given back");
}
pub fn clipboard() -> Result<Option<image::RgbaImage>, String> {
    let green = image::Rgba([0, 200, 0, 255]);
    Ok(Some(image::RgbaImage::from_pixel(20, 10, green)))
}
pub fn fit(_: &AppHandle, size: (f64, f64)) {
    eprintln!("bar resized {size:?}");
}
pub fn end(app: &AppHandle) {
    put_away(app);
    crate::surfaces::trial_selection(false);
    modes::restore_icons();
    *LIVE.lock().unwrap() = None;
    app.emit("record:state", State::default()).unwrap();
    SIGNALS.lock().unwrap().clear();
    eprintln!("project ended");
}
pub fn failed(_: &AppHandle, error: &str) {
    eprintln!("project error {error}")
}

pub fn tell(_: &AppHandle, message: &str) {
    eprintln!("message {message}");
}

pub fn check_toast(_: &AppHandle) {
    eprintln!("messages checked, icons left {}", modes::icons_left());
}

pub fn undeleted(app: &AppHandle) {
    failed(app, "undeleted")
}

pub fn edit(app: &AppHandle, id: u128) {
    let (data, temp) = paths(app).unwrap();
    let storage = Storage {
        data: &data,
        temp: &temp,
    };
    assert!(storage.draft(id).join("recovery.json").is_file());
    eprintln!("fixture editor requested for private draft");
    if app.get_webview_window("library").is_some() {
        crate::retouch::studio::take(app, id).unwrap();
    }
}

pub fn audio(_: &AppHandle, input: Input, id: Option<String>) -> Result<Source, String> {
    eprintln!("fixture audio {input:?} {id:?}");
    if matches!(input, Input::Mic(_)) && !MIC_PRESENT.load(SeqCst) {
        return Err("absent".into());
    }
    let feed = Feed::default();
    let source = feed.timed();
    let level = match &input {
        Input::Mic(_) => 4700,
        Input::System => 10200,
        Input::App(app) if app.name == "Musique" => {
            if MUSIC_MUTE.load(SeqCst) || app.id != format!("music-{}", MUSIC.load(SeqCst)) {
                return Err("closed".into());
            }
            MUSIC_LEVEL
        }
        Input::App(_) => 6100,
    };
    feed.push(DATE.load(SeqCst) as i64, 0, &[level; 960]);
    let mut signals = SIGNALS.lock().unwrap();
    signals.retain(|(_, n)| *n != level);
    signals.push((feed, level));
    Ok(source)
}

const MUSIC_LEVEL: i16 = 8200;

pub fn apps() -> Result<Vec<apps::Heard>, String> {
    let music = format!("music-{}", MUSIC.load(SeqCst));
    let one = |id: &str, name: &str, level, related: &[&str], contains: &[&str]| {
        let mut app = App::fixture(id);
        app.name = name.into();
        apps::Heard {
            app,
            level,
            related: related.iter().map(|id| id.to_string()).collect(),
            contains: contains.iter().map(|name| name.to_string()).collect(),
            stale: false,
        }
    };
    let mut all = vec![
        one("web", "Navigateur", 0.2, &["web-helper"], &["Assistant"]),
        one("web-helper", "Assistant", 0., &["web"], &[]),
    ];
    if !music.ends_with("-0") && !MUSIC_SILENT.load(SeqCst) {
        all.push(one(&music, "Musique", 0.5, &[], &[]));
    }
    all.retain(|heard| heard.app.id != "web" || !WEB_SILENT.load(SeqCst));
    Ok(all)
}

pub fn included(chosen: &[App]) -> Result<(Vec<Vec<String>>, bool), String> {
    if UNREADABLE.load(SeqCst) {
        return Err("unreadable".into());
    }
    let started: &[&str] = if PROGRAM_OPENED.load(SeqCst) {
        &["Assistant", "Lecteur"]
    } else {
        &["Assistant"]
    };
    let of = |app: &App| {
        let web = app.id == "web";
        started
            .iter()
            .filter(|_| web)
            .map(|name| name.to_string())
            .collect()
    };
    Ok((chosen.iter().map(of).collect(), true))
}

pub fn closed(id: &str) -> bool {
    id.starts_with("music-") && id != format!("music-{}", MUSIC.load(SeqCst))
}

/// Holds every file of the drafts against any other handle: writing to them really fails.
fn lock_drafts(root: &std::path::Path) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{LockFileEx, LOCKFILE_EXCLUSIVE_LOCK};
    for draft in fs::read_dir(root.join("drafts/video-drafts")).unwrap() {
        for name in ["source.mp4", "gestures.jsonl"] {
            let Ok(file) = fs::File::open(draft.as_ref().unwrap().path().join(name)) else {
                continue;
            };
            let mut from = windows::Win32::System::IO::OVERLAPPED::default();
            // SAFETY: `file` is open and `from` lives through the call.
            unsafe {
                LockFileEx(
                    HANDLE(file.as_raw_handle()),
                    LOCKFILE_EXCLUSIVE_LOCK,
                    None,
                    u32::MAX,
                    u32::MAX,
                    &mut from,
                )
            }
            .unwrap();
            eprintln!("fixture locks {name}");
            LOCKED.lock().unwrap().push(file);
        }
    }
}

pub struct Video(Latest, u64, PathBuf);
pub fn video(
    app: &AppHandle,
    request: &Request,
    _: &Settings,
    _: Option<&Target>,
) -> Result<Video, String> {
    if !VIDEO_PRESENT.load(SeqCst) {
        eprintln!("no fresh frame");
        return Err("video unavailable".into());
    }
    let (x, y, r, b) = request.rect;
    let bytes = ((r - x) * (b - y) * 4) as usize;
    eprintln!("fixture video");
    let root = app.state::<PathBuf>().inner().clone();
    Ok(Video(
        Arc::new(Mutex::new((0, vec![64; bytes], None))),
        0,
        root,
    ))
}

impl Video {
    pub fn tick(&mut self) -> Result<(&Latest, i64), String> {
        let at = DATE.fetch_add(100_000, SeqCst) as i64;
        let mut frame = self.0.lock().unwrap();
        frame.0 += 1;
        frame.1[0] = (frame.0 % 256) as u8;
        frame.2 = Some(at);
        for (feed, n) in SIGNALS.lock().unwrap().iter() {
            let mut data = [*n; 960];
            for chunk in data.chunks_exact_mut(if *n == 4700 { 80 } else { 40 }) {
                let half = chunk.len() / 2;
                chunk[half..].fill(-*n);
            }
            feed.push(at, self.1, &data);
        }
        self.1 += 480;
        if FULL.swap(false, SeqCst) {
            lock_drafts(&self.2);
            if STALE.swap(false, SeqCst) {
                frame.2 = None;
            }
        }
        Ok((&self.0, at + 99_999))
    }
}
pub struct Pointer(u32, u32);
impl Pointer {
    pub fn start(req: &Request, target: Option<&Target>) -> Result<Self, String> {
        // Its number is of no screen here, as when the screen of the start is gone.
        if !SCREEN_PRESENT.load(SeqCst) {
            window::origin(req.monitor, target.is_some())?;
        }
        eprintln!("gesture input on");
        Ok(Self(req.rect.0 + 1, req.rect.1 + 1))
    }
    pub fn flush(&mut self, take: &mut Take<'_>, now: i64) -> Result<(), String> {
        take.gesture(
            now - 1,
            pointer::Sample::Chart(self.0, self.1, Shape::Arrow, Motion::Move),
        )
    }
}
impl Drop for Pointer {
    fn drop(&mut self) {
        eprintln!("gesture input off")
    }
}

fn inject(app: &AppHandle, event: &str) {
    if event == "show" {
        modes::hide_icons(&settings(app), false);
        crate::surfaces::trial_selection(true);
    }
    match event {
        "library" => {
            let root = app.state::<PathBuf>();
            let source = root.join("received");
            let captures = root.join("captures");
            fs::create_dir(&source).unwrap();
            fs::create_dir(&captures).unwrap();
            let fixture = crate::video_project::tests::fixture(&source);
            crate::video_project::Slot::Saved
                .save(&source, &fixture)
                .unwrap();
            fs::copy(source.join("source.mp4"), captures.join("example.mp4")).unwrap();
            settings::update(app, |s| s.folder = Some(captures)).unwrap();
            let url = tauri::WebviewUrl::App("index.html?surface=library&studio=1".into());
            let window = tauri::WebviewWindowBuilder::new(app, "library", url)
                .visible(false)
                .focused(false)
                .focusable(false)
                .skip_taskbar(true)
                .decorations(false)
                .resizable(false)
                .disable_drag_drop_handler()
                .data_directory(root.join("profile"))
                .inner_size(1040., 640.)
                .build()
                .unwrap();
            eprintln!("hidden library {}", window.hwnd().unwrap().0 as isize);
        }
        "history" => {
            let root = app.state::<PathBuf>();
            let source = root.join("captures/example.mp4");
            let folder = crate::data_dir(app).unwrap().join("history");
            fs::create_dir(&folder).unwrap();
            let old = crate::history::now_id() - 2 * 86_400_000;
            fs::copy(&source, folder.join(format!("{old}.mp4"))).unwrap();
            crate::history::init(app);
            crate::history::record_file(
                app,
                source,
                "example.mp4".into(),
                300,
                false,
                String::new(),
            );
            let url = tauri::WebviewUrl::App("index.html?surface=history&studio=1".into());
            let window = tauri::WebviewWindowBuilder::new(app, "history", url)
                .visible(false)
                .focused(false)
                .focusable(false)
                .skip_taskbar(true)
                .decorations(false)
                .resizable(false)
                .drag_and_drop(false)
                .disable_drag_drop_handler()
                .data_directory(root.join("profile"))
                .inner_size(1088., 368.)
                .build()
                .unwrap();
            crate::editor::file_drop::install(&window).unwrap();
            eprintln!("hidden history {}", window.hwnd().unwrap().0 as isize);
        }
        "drop-video" | "drop-project" | "drop-invalid" => {
            let window = app.get_webview_window("history").unwrap();
            let path = app.state::<PathBuf>().join(match event {
                "drop-video" => r"captures\example.mp4",
                "drop-project" => r"received\project.json",
                _ => r"invalid\truncated\project.json",
            });
            app.run_on_main_thread(move || crate::editor::file_drop::trial_drop(window, path))
                .unwrap();
        }
        "private" => {
            assert!(!settings(app).updates);
            assert_eq!(
                crate::agent::search(app, json!({"query":"source.mp4"})).unwrap(),
                json!({"captures":[]})
            );
            assert!(crate::agent::latest(app).is_err());
            eprintln!("agent search empty, latest absent");
        }
        "show" => app
            .emit(
                "overlay:show",
                json!({"host":"overlay-0","start":"record","area":[24,24,320,180],"link":false}),
            )
            .unwrap(),
        "hide" => BAR_VISIBLE.store(false, SeqCst),
        "restore" => BAR_VISIBLE.store(true, SeqCst),
        "lock" => system_event(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK),
        "unlock" => system_event(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK),
        "sleep" => system_event(WM_POWERBROADCAST, PBT_APMSUSPEND),
        "wake" => system_event(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC),
        "absent" => MIC_PRESENT.store(false, SeqCst),
        "present" => MIC_PRESENT.store(true, SeqCst),
        "window-hidden" => WINDOW.lock().unwrap().0 = Seen::Hidden,
        "window-shown" => WINDOW.lock().unwrap().0 = Seen::Shown,
        "window-closed" => WINDOW.lock().unwrap().0 = Seen::Closed,
        "window-larger" => WINDOW.lock().unwrap().1 = (800, 600),
        // The screen of the start is unplugged: Windows moves the window to another one, at another scale.
        "screen-lost" => {
            SCREEN_PRESENT.store(false, SeqCst);
            WINDOW.lock().unwrap().1 = (600, 450);
            system_event(WM_DISPLAYCHANGE, 0);
        }
        "screen-back" => SCREEN_PRESENT.store(true, SeqCst),
        "program-opened" => PROGRAM_OPENED.store(true, SeqCst),
        "programs-unreadable" => UNREADABLE.store(true, SeqCst),
        "programs-readable" => UNREADABLE.store(false, SeqCst),
        "music-closed" => {
            MUSIC.store(0, SeqCst);
            for (feed, level) in SIGNALS.lock().unwrap().iter() {
                if *level == MUSIC_LEVEL {
                    feed.unplug();
                }
            }
        }
        "music-again" => MUSIC.store(2, SeqCst),
        "music-mute" => MUSIC_MUTE.store(true, SeqCst),
        "web-silent" => WEB_SILENT.store(true, SeqCst),
        "music-silent" => MUSIC_SILENT.store(true, SeqCst),
        "disk-full" => FULL.store(true, SeqCst),
        "disk-full-stale" => {
            STALE.store(true, SeqCst);
            FULL.store(true, SeqCst);
        }
        "disk-free" => LOCKED.lock().unwrap().clear(),
        "video-off" => VIDEO_PRESENT.store(false, SeqCst),
        "video-on" => VIDEO_PRESENT.store(true, SeqCst),
        "mark" => crate::record::act(app, Action::Mark),
        "tools" => crate::record::act(app, Action::Tools),
        "draw" => crate::record::act(app, Action::Draw),
        "mark-taken" => TAKEN.store(true, SeqCst),
        // What Windows answers when it refuses.
        "prompter-exposed" | "prompter-hidden" => app
            .get_webview_window("prompter-1")
            .unwrap()
            .set_content_protected(event == "prompter-hidden")
            .unwrap(),
        "board-exposed" | "board-hidden" => app
            .get_webview_window("draw-1")
            .unwrap()
            .set_content_protected(event == "board-hidden")
            .unwrap(),
        "draw-closed" => surfaces::close(app, "draw"),
        "desktop-hidden" => modes::desktop::show_icons(false),
        "desktop-away" => *modes::desktop::SHOWN.lock().unwrap() = None,
        "desktop-back" => *modes::desktop::SHOWN.lock().unwrap() = Some(true),
        // A photo taken during the take.
        "capture" => {
            modes::hide_icons(&Settings::default(), false);
            modes::restore_icons();
        }
        "agent" => modes::expect(modes::Then::Agent),
        "manual" => modes::forget_agent(),
        "revoke" => {
            assert!(busy() && agents().is_none());
            assert!(
                crate::agent::record_start(app, json!({"max_seconds":60,"project":true})).is_err()
            );
            assert!(
                crate::agent::record_control(app, json!({"action":"abandon"}), &|| false).is_err()
            );
            assert_eq!(
                crate::agent::record_get(&json!({})),
                json!({"state":"none"})
            );
            crate::agent::revoke(app);
            assert!(busy() && !abandoned());
            eprintln!("agent project start, read and discard refused, revoke kept manual project");
        }
        "english" => {
            let mut next = settings(app);
            next.language = settings::Language::En;
            app.emit("settings:changed", next).unwrap();
        }
        _ => panic!("unexpected trial event"),
    }
    eprintln!("injected {event}");
}

#[test]
#[ignore = "requires isolated guarded debug windows"]
fn studio_trial() {
    assert!(cfg!(debug_assertions) && !tauri::is_dev());
    let dir = PathBuf::from(std::env::var_os("KEENSHOT_PREVIEW_TRIAL").unwrap());
    for name in ["drafts", "cache", "profile"] {
        fs::create_dir_all(dir.join(name)).unwrap();
    }
    let mut context = tauri::generate_context!();
    assert!(context.config().app.windows.is_empty());
    context.config_mut().identifier.push_str(&format!(
        ".dev.studio-{:?}",
        windows::core::GUID::new().unwrap()
    ));
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        commands::project_open,
        commands::project_list,
        commands::project_document,
        commands::project_player,
        commands::library_list,
        commands::history_list,
        commands::history_clear,
        commands::folder_info,
        commands::folder_pick,
        commands::settings_get,
        commands::settings_set,
        commands::preferences_open,
        commands::project_probe,
        commands::project_start,
        commands::project_control,
        commands::project_prompter,
        commands::project_draw,
        commands::project_drawing,
        commands::project_paste,
        commands::record_do,
        commands::record_state
    ];
    tauri::Builder::default().any_thread().manage(dir.clone())
        .manage(settings::trial_store(initial()))
        .manage(crate::thumbs::Thumbs::default())
        .register_asynchronous_uri_scheme_protocol("asset",|context, request, responder| {
            let label=context.webview_label().to_owned();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(crate::library::project_preview(&label,&request));
            });
        })
        .register_asynchronous_uri_scheme_protocol("tile", |context, request, responder| {
            let app = context.app_handle().clone();
            let label = context.webview_label().to_owned();
            thread::spawn(move || {
                let result = crate::library::tile(&app, &label, &request.uri().to_string());
                let status = if result.is_ok() { 200 } else { 404 };
                let (body, kind) = result.unwrap_or_default();
                responder.respond(tauri::http::Response::builder().status(status).header("Content-Type", kind).body(body).unwrap());
            });
        })
        .invoke_handler(move |invoke|{
            let command=invoke.message.command();
            let reply=match command {
                "record_microphones"=>json!({"default":"fixture","list":[{"id":"fixture","name":"Mic A","muted":false}]}),
                "overlay_windows"=>json!([[7,100,100,400,300]]),
                "overlay_ready"|"overlay_mode"|"overlay_text"=>{eprintln!("{command}");json!(null)}
                "updates_state"=>json!({"current":env!("CARGO_PKG_VERSION"),"available":null,"store":false}),
                "glass_backdrop"=>{invoke.resolver.reject("solid trial");return true}
                _=>return handler(invoke),
            };
            invoke.resolver.resolve(reply);
            true
        })
        .setup(move |app|{
            WATCHING.store(true,SeqCst);
            retry_removals(app.handle());
            recover_desktop(app.handle());
            for (label,route,w,h) in [
                ("overlay-0","overlay",1340.,760.),
                ("recbar-1","recbar",678.,212.),
                ("prompter-1","prompter",560.,260.),
                ("draw-1","draw",320.,180.),
                ("preferences","preferences&page=recording",1000.,820.),
            ]{
                let window=trial_window(app.handle(),label,route,(w,h))?;
                eprintln!("hidden {label} {}",window.hwnd()?.0 as isize);
            }
            let handle=app.handle().clone();
            thread::spawn(move || {
                for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                    inject(&handle,&line);
                }
            });
            Ok(())
        })
        .run(context).unwrap();
}

#[test]
fn studio_validates_the_frame_and_rejects_agent_fields() {
    let inputs = json!({"mic":false,"system":false,"device":null});
    let mut plan = json!({"x":0,"y":0,"width":320,"height":180,"delay":0,"cursor":true,"gestures":true,"inputs":inputs});
    for x in [0, 1, u32::MAX] {
        plan["x"] = json!(x);
        let parsed: Plan = serde_json::from_value(plan.clone()).unwrap();
        assert_eq!(rectangle(&parsed, (320, 180)).is_ok(), x == 0);
    }
    // An empty or useless choice of applications is never read as the whole PC.
    plan["x"] = json!(0);
    for (system, apps, valid) in [
        (true, json!(null), true),
        (true, json!(["a"]), true),
        (true, json!([]), false),
        (false, json!(["a"]), false),
        (true, json!(["a", "b", "c", "d"]), false),
    ] {
        plan["inputs"] = json!({"mic":false,"system":system,"device":null,"apps":apps});
        let parsed: Plan = serde_json::from_value(plan.clone()).unwrap();
        assert_eq!(rectangle(&parsed, (320, 180)).is_ok(), valid, "{plan}");
    }
    plan["agent"] = json!(5);
    assert!(serde_json::from_value::<Plan>(plan).is_err());
}

/// The bar is an ordinary window of the app: hidden, minimised or closed, it stops the take.
#[test]
fn a_bar_counts_only_while_it_is_on_screen() {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, ShowWindow, SW_HIDE, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    let style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
    let name = windows::core::w!("STATIC");
    let (_, screen) = crate::capture::tests::test_monitor();
    let (x, y) = (screen.right - 360, screen.top + 600);
    // SAFETY: a one-pixel window on the test monitor, owned and destroyed by this thread.
    let seen = unsafe {
        let bar = CreateWindowExW(
            style, name, None, WS_POPUP, x, y, 1, 1, None, None, None, None,
        )
        .unwrap();
        let id = bar.0 as isize;
        let mut seen = vec![shown(id)];
        for order in [
            SW_SHOWNOACTIVATE,
            SW_SHOWMINNOACTIVE,
            SW_SHOWNOACTIVATE,
            SW_HIDE,
        ] {
            let _ = ShowWindow(bar, order);
            seen.push(shown(id));
        }
        let _ = ShowWindow(bar, SW_SHOWNOACTIVATE);
        DestroyWindow(bar).unwrap();
        seen.push(shown(id));
        seen
    };
    assert_eq!(seen, [false, true, false, true, false, false]);
    assert!(!shown(0));
}
