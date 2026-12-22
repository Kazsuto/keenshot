//! An isolated Tauri application. Device injection is below the command
//! handlers and transport. No ordinary startup, input hooks or desktop reads.
use super::*;
use crate::audio::tests::Feed;
use crate::{
    commands,
    video_project::gestures::{Motion, Shape},
};
use serde_json::json;
use std::io::BufRead;

static BAR_VISIBLE: AtomicBool = AtomicBool::new(true);
static MIC_PRESENT: AtomicBool = AtomicBool::new(true);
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
pub fn show(_: &WebviewWindow, request: &Request, settings: &Settings) -> Result<(), String> {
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
pub fn end(app: &AppHandle) {
    crate::surfaces::trial_selection(false);
    modes::restore_icons();
    *LIVE.lock().unwrap() = None;
    app.emit("record:state", State::default()).unwrap();
    SIGNALS.lock().unwrap().clear();
    eprintln!("project ended");
}
pub fn failed(_: &AppHandle) {
    eprintln!("project error")
}

pub fn undeleted(app: &AppHandle) {
    failed(app)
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
    let level = if matches!(input, Input::Mic(_)) {
        4700
    } else {
        10200
    };
    feed.push(DATE.load(SeqCst) as i64, 0, &[level; 960]);
    let mut signals = SIGNALS.lock().unwrap();
    signals.retain(|(_, n)| *n != level);
    signals.push((feed, level));
    Ok(source)
}

pub struct Video(Latest, u64);
pub fn video(_: &AppHandle, request: &Request, _: &Settings) -> Result<Video, String> {
    if !VIDEO_PRESENT.load(SeqCst) {
        eprintln!("no fresh frame");
        return Err("video unavailable".into());
    }
    let (x, y, r, b) = request.rect;
    let bytes = ((r - x) * (b - y) * 4) as usize;
    eprintln!("fixture video");
    Ok(Video(Arc::new(Mutex::new((0, vec![64; bytes], None))), 0))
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
        Ok((&self.0, at + 99_999))
    }
}
pub struct Pointer(u32, u32);
impl Pointer {
    pub fn start(req: &Request) -> Result<Self, String> {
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
        "video-off" => VIDEO_PRESENT.store(false, SeqCst),
        "video-on" => VIDEO_PRESENT.store(true, SeqCst),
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
        fs::create_dir(dir.join(name)).unwrap();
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
                "overlay_windows"=>json!([]),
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
            for (label,route,w,h) in [
                ("overlay-0","overlay",1340.,760.),
                ("recbar-1","recbar",678.,208.),
                ("preferences","preferences&page=recording",1000.,820.),
            ]{
                let url=tauri::WebviewUrl::App(format!("index.html?surface={route}&studio=1").into());
                let window=tauri::WebviewWindowBuilder::new(app,label,url)
                    .visible(false).focused(false).focusable(false)
                    .skip_taskbar(true).decorations(false).resizable(false)
                    .disable_drag_drop_handler().data_directory(dir.join("profile"))
                    .inner_size(w,h).build()?;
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
    // SAFETY: a one-pixel window outside every screen, owned and destroyed by this thread.
    let seen = unsafe {
        let bar = CreateWindowExW(
            style, name, None, WS_POPUP, -32000, -32000, 1, 1, None, None, None, None,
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
