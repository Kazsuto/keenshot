//! Manual takes share the recording lock and transport with Quick. No
//! thumbnail, title, Marks, agent result or output action on this path.
use super::*;
use crate::audio::apps::{self, Heard};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use studio::{
    AppChoice, AppLevel, Control, Cursor, Framing, Inputs, Interruption, Levels, Plan, Probe,
    Status,
};
use tauri::{Manager, WebviewWindow};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, IsWindowVisible, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
    WM_DISPLAYCHANGE, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK,
    WTS_SESSION_UNLOCK,
};

#[cfg(not(test))]
mod devices;
#[cfg(test)]
#[path = "live/trial.rs"]
mod devices;
#[cfg(not(test))]
pub use devices::{watch_bar, watch_session};
mod board;
pub use board::{clipboard, draw, film, keep};
mod sheet;
mod window;
use window::Seen;

/// What the page and the messages tell apart from any other failure.
const NO_WINDOW: &str = "window unavailable";
/// The take stopped, but its file could not be closed: it stays among the interrupted ones.
const UNFINISHED: &str = "unfinished take";
/// Windows would show the tool in the film.
pub const EXPOSED: &str = "visible in captures";
/// In the data folder, while a take keeps the desktop icons hidden.
const ICONS_NOTE: &str = "icons-hidden";

static WATCHING: AtomicBool = AtomicBool::new(false);
static LOCKED: AtomicBool = AtomicBool::new(false);
static ASLEEP: AtomicBool = AtomicBool::new(false);
// Latch even a lock and unlock between two ticks. Never resume on a notification.
static EPOCH: AtomicU64 = AtomicU64::new(0);
// The label and window handle of the bar, and its last sign of life.
static BAR: Mutex<Option<(String, isize, Instant)>> = Mutex::new(None);

pub fn system_event(message: u32, value: u32) {
    match (message, value) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => LOCKED.store(true, SeqCst),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK) => LOCKED.store(false, SeqCst),
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => ASLEEP.store(true, SeqCst),
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => {
            ASLEEP.store(false, SeqCst)
        }
        (WM_DISPLAYCHANGE, _) => (),
        _ => return,
    }
    EPOCH.fetch_add(1, SeqCst);
}

fn available() -> bool {
    WATCHING.load(SeqCst) && !LOCKED.load(SeqCst) && !ASLEEP.load(SeqCst)
}

/// Asks Windows, not the UI thread. A closed bar has no visible window left, and `watch_bar` tells it too.
pub fn shown(bar: isize) -> bool {
    let bar = HWND(bar as *mut c_void);
    // SAFETY: both calls accept any value, even the handle of a window that no longer exists.
    unsafe { IsWindowVisible(bar).as_bool() && !IsIconic(bar).as_bool() }
}

/// Asked by the capture loop: never waits for the UI thread.
fn ready() -> bool {
    if !available() {
        return false;
    }
    let Some((_, handle, at)) = BAR.lock().unwrap_or_else(PoisonError::into_inner).clone() else {
        return false;
    };
    at.elapsed() < Duration::from_secs(1) && devices::visible(handle)
}

pub fn control(window: WebviewWindow, action: Control) -> Result<(), String> {
    let handle = window.hwnd().map_err(crate::text)?.0 as isize;
    let mut bar = BAR.lock().map_err(crate::text)?;
    let active = LIVE.lock().map_err(crate::text)?;
    let live = active
        .as_ref()
        .filter(|l| l.state.project.is_some())
        .ok_or(NO_BAR)?;
    if matches!(action, Control::Ready) {
        *bar = Some((window.label().into(), handle, Instant::now()));
        return Ok(());
    }
    if !bar
        .as_ref()
        .is_some_and(|(label, ..)| label == window.label())
    {
        return Err(NO_BAR.into());
    }
    if !live.state.recording {
        return Err("no active project".into());
    }
    if matches!(
        action,
        Control::Pen(_) | Control::Order(_) | Control::Release
    ) {
        let status = live.state.project.as_ref();
        let suspended = status.is_some_and(|status| status.interrupted.is_some());
        if suspended && !matches!(action, Control::Release) {
            return Err("suspended".into());
        }
        drop((bar, active));
        return board::order(window.app_handle(), action);
    }
    live.controls
        .as_ref()
        .ok_or(NO_BAR)?
        .send(match action {
            Control::Erase => Action::Erase,
            Control::Mark => Action::Mark,
            Control::Tools => Action::Tools,
            Control::Draw => Action::Draw,
            _ => Action::GesturesOff,
        })
        .map_err(crate::text)
}

/// What the prompter shows. Private: it lives here alone, never in a file, a log, a broadcast or an answer to an
/// agent, and leaves with KeenShot.
static PROMPTER: Mutex<String> = Mutex::new(String::new());
const PROMPTER_LIMIT: usize = 100_000;

/// The text, after `new` took its place when the selection's bar sends one.
pub fn prompter(window: WebviewWindow, new: Option<String>) -> Result<String, String> {
    let owner = manual(&window);
    if !owner && (new.is_some() || !window.label().starts_with("prompter-")) {
        return Err("manual selection required".into());
    }
    let mut text = PROMPTER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(new) = new {
        if new.len() > PROMPTER_LIMIT {
            return Err("text too long".into());
        }
        *text = new;
    }
    Ok(text.clone())
}

struct Preview {
    owner: String,
    inputs: Inputs,
    mic: Option<Source>,
    system: Option<Source>,
    apps: Vec<Heard>,
    /// Theirs, in the same order.
    sounds: Vec<Option<Source>>,
    /// When what they contain was last read.
    read: Instant,
    last: Instant,
    opened: Instant,
    epoch: u64,
}

/// Reads again what the chosen applications contain, from their own processes: they need no sound of their own.
fn refresh(chosen: &mut [Heard]) {
    let apps: Vec<_> = chosen.iter().map(|heard| heard.app.clone()).collect();
    let read = devices::included(&apps);
    if let Err(error) = &read {
        eprintln!("programs included: {error}");
    }
    let (names, complete) = read.map_or((None, false), |(names, all)| (Some(names), all));
    for (index, heard) in chosen.iter_mut().enumerate() {
        heard.stale = !complete;
        if let Some(now) = names.as_ref().and_then(|names| names.get(index)) {
            // The new ones first: the control bar has little room.
            let known = std::mem::take(&mut heard.contains);
            let new = now.iter().filter(|name| !known.contains(name));
            let old = known.iter().filter(|name| now.contains(name));
            heard.contains = new.chain(old).cloned().collect();
        }
    }
}

fn level_of(heard: &Heard, level: Option<f32>) -> AppLevel {
    AppLevel {
        name: heard.app.name.clone(),
        level,
        contains: heard.contains.clone(),
        stale: heard.stale,
        closed: level.is_none() && devices::closed(&heard.app.id),
    }
}

/// The chosen applications and when what they contain was last read, by a thread of its own.
type Chosen = Arc<Mutex<(Vec<Heard>, Instant)>>;

/// As they are now, or marked when nothing was read for too long.
fn latest(chosen: &Chosen) -> Vec<Heard> {
    let (mut apps, read) = chosen
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    if read.elapsed() > Duration::from_secs(4) {
        apps.iter_mut().for_each(|heard| heard.stale = true);
    }
    apps
}

/// Away from the capture loop: reading every process takes several milliseconds.
fn watch(chosen: &Chosen) {
    let watched = Arc::downgrade(chosen);
    thread::spawn(move || {
        while let Some(chosen) = watched.upgrade() {
            let (mut apps, _) = chosen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            refresh(&mut apps);
            *chosen.lock().unwrap_or_else(PoisonError::into_inner) = (apps, Instant::now());
            drop(chosen);
            thread::sleep(Duration::from_secs(1));
        }
    });
}

static PROBE: Mutex<Option<Preview>> = Mutex::new(None);
pub fn close_probe() {
    // Called on the UI thread, which the async device checks can be waiting on.
    if let Ok(mut slot) = PROBE.try_lock() {
        slot.take();
    }
}

fn manual(window: &WebviewWindow) -> bool {
    available()
        && devices::manual(window)
        && !modes::for_agent()
        && !crate::agent::waiting()
        && !crate::links::running()
        && !busy()
        && !crate::scroll::busy()
}

/// As many as the control bar can name.
const MAX_APPS: usize = 3;

impl Inputs {
    fn valid(&self) -> bool {
        self.device
            .as_ref()
            .is_none_or(|id| !id.is_empty() && id.len() <= 1024 && !id.contains('\0'))
            && self
                .apps
                .as_ref()
                .is_none_or(|ids| self.system && (1..=MAX_APPS).contains(&ids.len()))
    }
}

pub fn probe(window: WebviewWindow, probe: Probe) -> Result<Levels, String> {
    let app = window.app_handle();
    let mut slot = PROBE.lock().map_err(crate::text)?;
    if matches!(probe, Probe::Close) {
        if slot.as_ref().is_some_and(|p| p.owner == window.label()) {
            slot.take();
        }
        return Ok(Levels::default());
    }
    if !manual(&window) {
        return Err("manual selection required".into());
    }
    if matches!(probe, Probe::Inspect) {
        return Ok(Levels {
            folder: Some(devices::paths(app)?.0.join("video-drafts")),
            ..Default::default()
        });
    }
    if let Probe::Apps(ids) = probe {
        let choices = devices::apps()?.into_iter().map(|heard| AppChoice {
            id: heard.app.id,
            name: heard.app.name,
            level: heard.level,
            related: heard.related,
            contains: heard.contains,
            stale: heard.stale,
        });
        return Ok(Levels {
            choices: Some(choices.collect()),
            closed: ids.into_iter().filter(|id| devices::closed(id)).collect(),
            ..Default::default()
        });
    }
    if let Probe::Window(id) = probe {
        let (_, scale, _) = devices::screen(&window)?;
        let (_, _, right, bottom) = devices::Target::open(id)
            .and_then(|mut target| frame_of(&mut target))
            .map_err(no_window)?;
        let source = (right, bottom);
        return Ok(Levels {
            window: Some(Framing {
                source,
                encoded: output_size(source, scale, &settings::get(app)),
            }),
            ..Default::default()
        });
    }
    if let Probe::Test(inputs) = probe {
        slot.take();
        if !inputs.valid() {
            return Err("invalid device".into());
        }
        let epoch = EPOCH.load(SeqCst);
        let open = |input| devices::audio(app, input, None).ok();
        let mic = if inputs.mic {
            open(Input::Mic(inputs.device.clone()))
        } else {
            None
        };
        let system = if inputs.system && inputs.apps.is_none() {
            open(Input::System)
        } else {
            None
        };
        let apps = match &inputs.apps {
            Some(ids) => apps::choose(devices::apps()?, ids, devices::closed)?,
            None => Vec::new(),
        };
        let sounds = apps
            .iter()
            .map(|heard| open(Input::App(heard.app.clone())))
            .collect();
        if !manual(&window) || epoch != EPOCH.load(SeqCst) {
            return Err("interrupted".into());
        }
        let opened = Instant::now();
        *slot = Some(Preview {
            owner: window.label().into(),
            inputs,
            mic,
            system,
            apps,
            sounds,
            read: opened,
            last: opened,
            opened,
            epoch,
        });
        // Close sources even if the page dies without sending Close.
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(200));
            let mut slot = PROBE.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(p) = slot.as_ref() else { break };
            if p.opened != opened {
                break;
            }
            if p.last.elapsed() > Duration::from_secs(2) || p.epoch != EPOCH.load(SeqCst) {
                slot.take();
                break;
            }
        });
    }
    let p = slot
        .as_mut()
        .filter(|p| p.owner == window.label() && p.epoch == EPOCH.load(SeqCst))
        .ok_or("test ended")?;
    p.last = Instant::now();
    if !p.apps.is_empty() && p.read.elapsed() > Duration::from_secs(1) {
        refresh(&mut p.apps);
        p.read = Instant::now();
    }
    let level = |source: &mut Option<Source>| {
        if source.as_ref().is_some_and(Source::lost) {
            source.take();
        }
        source.as_ref().map(|s| {
            s.packets();
            s.level()
        })
    };
    let levels = Levels {
        mic: level(&mut p.mic),
        system: level(&mut p.system),
        apps: p
            .apps
            .iter()
            .zip(&mut p.sounds)
            .map(|(heard, source)| level_of(heard, level(source)))
            .collect(),
        ..Default::default()
    };
    let whole = p.inputs.system && p.inputs.apps.is_none();
    if p.inputs.mic && levels.mic.is_none()
        || whole && levels.system.is_none()
        || levels.apps.iter().any(|app| app.level.is_none())
    {
        slot.take();
    }
    Ok(levels)
}

#[derive(Default)]
struct Endpoints {
    mic: Option<String>,
    system: Option<String>,
    apps: Vec<Heard>,
}

fn endpoints(window: &WebviewWindow, inputs: &Inputs) -> Result<Endpoints, String> {
    let mut slot = PROBE.lock().map_err(crate::text)?;
    let preview = slot.take();
    if !inputs.mic && !inputs.system {
        return Ok(Endpoints::default());
    }
    let p = preview
        .filter(|p| {
            p.owner == window.label() && p.inputs == *inputs && p.epoch == EPOCH.load(SeqCst)
        })
        .ok_or("test required")?;
    let endpoint = |source: Option<Source>, requested| match (requested, source) {
        (true, Some(s)) if !s.lost() => Ok(Some(s.endpoint.clone())),
        (true, _) => Err("source unavailable"),
        _ => Ok(None),
    };
    Ok(Endpoints {
        mic: endpoint(p.mic, inputs.mic)?,
        system: endpoint(p.system, inputs.system && inputs.apps.is_none())?,
        apps: p
            .apps
            .into_iter()
            .zip(p.sounds)
            .map(|(heard, source)| endpoint(source, true).map(|_| heard))
            .collect::<Result<_, _>>()?,
    })
}

fn rectangle(plan: &Plan, screen: (u32, u32)) -> Result<Rect, String> {
    let (x, y, w, h) = (plan.x, plan.y, plan.width, plan.height);
    if !plan.inputs.valid()
        || plan.delay > 60
        || w % 2 != 0
        || h % 2 != 0
        || w > screen.0.saturating_sub(x)
        || h > screen.1.saturating_sub(y)
        || !crate::video_project::valid_size((w, h))
    {
        return Err("invalid project selection".into());
    }
    Ok((x, y, x + w, y + h))
}

fn no_window(error: String) -> String {
    eprintln!("window: {error}");
    NO_WINDOW.into()
}

/// The film of an isolated window: its size now, for the whole take.
fn frame_of(target: &mut devices::Target) -> Result<Rect, String> {
    if target.seen() != Seen::Shown {
        return Err("the window is gone".into());
    }
    let (w, h) = target.size().ok_or("the window has no size")?;
    let (w, h) = (w & !1, h & !1);
    if !crate::video_project::valid_size((w, h)) {
        return Err("invalid window size".into());
    }
    Ok((0, 0, w, h))
}

pub fn start(window: WebviewWindow, plan: Plan) -> Result<(), String> {
    let app = window.app_handle().clone();
    if !manual(&window) {
        return Err("manual selection required".into());
    }
    if plan.cursor == Cursor::Rebuilt && !plan.gestures {
        return Err("the pointer needs the gestures".into());
    }
    let (monitor, scale, screen) = devices::screen(&window)?;
    let request = Request {
        monitor,
        scale,
        rect: rectangle(&plan, screen)?,
        mic: plan.inputs.mic,
        system: plan.inputs.system,
        gif: false,
        agent: None,
        delay: plan.delay,
    };
    let target = plan
        .window
        .map(|id| {
            let mut target = devices::Target::open(id)?;
            frame_of(&mut target).map(|_| target)
        })
        .transpose()
        .map_err(no_window)?;
    let targets = endpoints(&window, &plan.inputs)?;
    let own = settings::get(&app);
    // The profile changes this take, and nothing the user set for the others.
    let demo = own.demo.on.then(|| own.demo.clone());
    let settings = Settings {
        rec_countdown: demo.as_ref().map_or(own.rec_countdown, |d| d.seconds > 0),
        rec_countdown_seconds: demo
            .as_ref()
            .map_or(own.rec_countdown_seconds, |d| d.seconds),
        hide_icons: demo.as_ref().map_or(own.hide_icons, |d| d.hide_icons),
        rec_bar: true,
        rec_keys: false,
        rec_clicks: false,
        rec_cursor: plan.cursor == Cursor::Filmed,
        rec_mic_device: plan.inputs.device,
        ..own
    };
    let (data, temp) = devices::paths(&app)?;
    let (tx, rx) = mpsc::channel();
    let delay = crate::record::countdown(request.delay, &settings);
    let layout = demo.as_ref().map(|d| d.bar).unwrap_or_default();
    let mut status = Status {
        layout,
        gestures: plan.gestures,
        rebuilt: plan.cursor == Cursor::Rebuilt,
        isolated: target.is_some(),
        countdown: delay,
        mic: request.mic,
        system: request.system,
        levels: Levels {
            apps: unheard(&targets.apps),
            ..Default::default()
        },
        ..Default::default()
    };
    if !manual(&window) {
        return Err("manual selection required".into());
    }
    let epoch = EPOCH.load(SeqCst);
    {
        let mut bar = BAR.lock().map_err(crate::text)?;
        let mut live = LIVE.lock().map_err(crate::text)?;
        if live.is_some() {
            return Err("recording busy".into());
        }
        *bar = None;
        *live = Some(Live {
            controls: Some(tx),
            state: State {
                project: Some(status.clone()),
                ..Default::default()
            },
            agent: None,
            abandon: false,
        });
    }
    // Before the bar: the take starts only once it is up, and the desktop has long been drawn again.
    if let Err(error) = modes::take_icons(data.join(ICONS_NOTE), settings.hide_icons) {
        eprintln!("desktop icons: {error}");
        devices::tell(&app, "projectIconsKept");
    }
    // The button does the same.
    if let Some(message) = devices::marking(&app, true) {
        devices::tell(&app, message);
    }
    if demo.as_ref().is_some_and(|d| d.aids) {
        use crate::shortcuts::Action::{
            RecordDraw, RecordMark, RecordPause, RecordScreen, RecordTools,
        };
        status.aids = crate::shortcuts::working(
            &app,
            &[
                RecordScreen,
                RecordPause,
                RecordMark,
                RecordTools,
                RecordDraw,
            ],
        );
        set_state(&app, |s| s.project = Some(status.clone()));
    }
    if let Err(e) = devices::show(&window, &request, target.is_some(), &settings) {
        cleanup(&app);
        // The selection is gone: its page can no longer say it.
        if e.contains(EXPOSED) {
            devices::tell(&app, "projectExposed");
        }
        return Err(e);
    }
    let text = !PROMPTER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .trim()
        .is_empty();
    if demo.is_some_and(|d| d.prompter) {
        if !text {
            // As after each launch: the text is in memory alone.
            devices::tell(&app, "projectPrompterEmpty");
        } else if let Err(error) = devices::prompter(&app, &request) {
            eprintln!("prompter: {error}");
            devices::tell(
                &app,
                if error.contains(EXPOSED) {
                    "projectPrompterExposed"
                } else {
                    "projectPrompterFailed"
                },
            );
        }
    }
    set_state(&app, |_| {});
    let chosen = Arc::new(Mutex::new((targets.apps.clone(), Instant::now())));
    if !targets.apps.is_empty() {
        watch(&chosen);
    }
    let task = app.clone();
    if let Err(error) = thread::Builder::new().spawn(move || {
        let app = task;
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let storage = Storage {
                data: &data,
                temp: &temp,
            };
            let mut session = Session {
                app: &app,
                request,
                settings,
                storage,
                targets,
                chosen,
                target,
                rx,
                status,
                epoch,
            };
            session.run()
        }))
        .unwrap_or_else(|_| Err("project thread failed".into()));
        cleanup(&app);
        if let Err(error) = result {
            eprintln!("project: {error}");
            devices::failed(&app, &error);
        }
    }) {
        cleanup(&app);
        return Err(crate::text(error));
    }
    Ok(())
}

/// The chosen applications before they are listened to.
fn unheard(apps: &[Heard]) -> Vec<AppLevel> {
    apps.iter().map(|heard| level_of(heard, None)).collect()
}

fn cleanup(app: &AppHandle) {
    *BAR.lock().unwrap_or_else(PoisonError::into_inner) = None;
    devices::marking(app, false);
    board::end(app);
    devices::end(app);
    modes::release_icons();
    devices::check_toast(app);
    if modes::icons_left() {
        bring_back(app, 2);
    }
}

/// At launch, after a take that was killed. At sign-in the desktop can come up long after KeenShot.
pub fn recover_desktop(app: &AppHandle) {
    bring_back(app, 29);
}

/// Tries to show the icons a take left hidden until they are back, whoever brings them, and says it at the try numbered
/// `patience`.
fn bring_back(app: &AppHandle, patience: usize) {
    let Ok(note) = devices::paths(app).map(|(data, _)| data.join(ICONS_NOTE)) else {
        return;
    };
    if !note.exists() {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        for turn in 0.. {
            match modes::recover_icons(&note) {
                Ok(()) => return devices::check_toast(&app),
                Err(error) if turn == patience => eprintln!("desktop icons: {error}"),
                Err(_) => {}
            }
            if turn == patience {
                devices::tell(&app, "projectIconsLeft");
            }
            thread::sleep(Duration::from_secs(2));
        }
    });
}

pub fn retry_removals(app: &AppHandle) {
    let Ok((data, temp)) = devices::paths(app) else {
        return;
    };
    let storage = Storage {
        data: &data,
        temp: &temp,
    };
    if !storage.sweep() {
        devices::undeleted(app);
    }
}

struct Session<'a> {
    app: &'a AppHandle,
    request: Request,
    settings: Settings,
    storage: Storage<'a>,
    targets: Endpoints,
    /// The applications of `targets`, with what they contain now.
    chosen: Chosen,
    target: Option<devices::Target>,
    rx: mpsc::Receiver<Action>,
    status: Status,
    epoch: u64,
}

impl Session<'_> {
    /// Before the first image every action but pause cancels the take, as `record::act` does for Quick.
    fn cancelled(&self) -> bool {
        self.rx
            .recv_timeout(Duration::from_millis(20))
            .is_ok_and(|action| {
                !matches!(
                    action,
                    Action::Pause | Action::Mark | Action::Tools | Action::Draw | Action::Drawn
                )
            })
    }

    fn run(&mut self) -> Result<(), String> {
        let wait = Instant::now();
        while !ready() {
            if wait.elapsed() > Duration::from_secs(3) || self.epoch != EPOCH.load(SeqCst) {
                return Err(NO_BAR.into());
            }
            if self.cancelled() {
                return Ok(());
            }
        }
        let countdown = Instant::now() + Duration::from_secs(self.status.countdown.into());
        while Instant::now() < countdown {
            if !ready() || self.epoch != EPOCH.load(SeqCst) {
                return Err(NO_BAR.into());
            }
            // A window closed now is never replaced by another that takes its handle.
            if self
                .target
                .as_mut()
                .is_some_and(|t| t.seen() == Seen::Closed)
            {
                return Err(NO_WINDOW.into());
            }
            let seconds = countdown
                .saturating_duration_since(Instant::now())
                .as_secs()
                + 1;
            if self.status.countdown != seconds as u8 {
                self.status.countdown = seconds as u8;
                self.status.levels.apps = unheard(&latest(&self.chosen));
                set_state(self.app, |s| s.project = Some(self.status.clone()));
            }
            if self.cancelled() {
                return Ok(());
            }
        }
        self.status.countdown = 0;
        let storage = Storage {
            data: self.storage.data,
            temp: self.storage.temp,
        };
        self.request = self.framed()?;
        let mut take = self.open(&storage, &self.request)?;
        board::begin(storage.draft(take.id), take.picture.encoded);
        let mut film = None;
        loop {
            match drive(self, &mut take, film.take()) {
                Action::Restart => {
                    // Its sources are released first, but the take goes only once the next one films.
                    if take.armed {
                        halt(&mut take);
                    }
                    match self.replacement(&storage) {
                        Ok((next, video)) => {
                            film = Some(video);
                            board::begin(storage.draft(next.id), next.picture.encoded);
                            self.status.interrupted = None;
                            self.discard(&storage, std::mem::replace(&mut take, next));
                        }
                        Err(error) => {
                            eprintln!("restart: {error}");
                            self.status.interrupted = Some(Interruption::Restart);
                        }
                    }
                }
                Action::Abandon => {
                    self.discard(&storage, take);
                    return Ok(());
                }
                _ => {
                    set_state(self.app, |s| {
                        s.recording = false;
                        s.converting = true;
                    });
                    let last = take.last;
                    let draft = take
                        .finish(last, |_| {})
                        .map_err(|error| format!("{UNFINISHED}: {error}"))?;
                    // Before the montage, which keeps the keyboard.
                    board::end(self.app);
                    if self.settings.edit_project {
                        devices::edit(self.app, draft);
                    }
                    return Ok(());
                }
            }
        }
    }

    fn discard(&self, storage: &Storage, take: Take<'_>) {
        let id = take.id;
        drop(take);
        if let Err(error) = storage.abandon(id) {
            eprintln!("take not removed: {error}");
            devices::undeleted(self.app);
        }
    }

    /// The request of a take that starts now: an isolated window can have another size.
    fn framed(&mut self) -> Result<Request, String> {
        if !ready() || self.epoch != EPOCH.load(SeqCst) {
            return Err(NO_BAR.into());
        }
        let mut request = self.request;
        if let Some(target) = &mut self.target {
            request.rect = frame_of(target).map_err(no_window)?;
        }
        Ok(request)
    }

    /// Another take that already films: its picture and its sources are open, and its first picture is in.
    /// Refused, it leaves nothing behind, and the request of the current take is the same.
    fn replacement<'s>(
        &mut self,
        storage: &'s Storage<'s>,
    ) -> Result<(Take<'s>, devices::Video), String> {
        let request = self.framed()?;
        let mut take = self.open(storage, &request)?;
        let target = self.target.as_ref();
        let mut video = match devices::video(self.app, &request, &self.settings, target) {
            Ok(video) => video,
            Err(error) => {
                self.discard(storage, take);
                return Err(error);
            }
        };
        let mut lost = false;
        let first = video
            .tick()
            .and_then(|(latest, now)| take.frame(latest, now, |_| lost = true));
        let checked = first.and_then(|()| match lost {
            true => Err("source lost".into()),
            false => self.framed(),
        });
        if let Err(error) = checked {
            self.discard(storage, take);
            return Err(error);
        }
        self.request = request;
        Ok((take, video))
    }

    fn open<'s>(&self, storage: &'s Storage<'s>, request: &Request) -> Result<Take<'s>, String> {
        let (app, targets) = (self.app, &self.targets);
        let mut inputs = inputs(
            request.mic,
            request.system && targets.apps.is_empty(),
            &self.settings,
        );
        inputs.extend(targets.apps.iter().map(|one| Input::App(one.app.clone())));
        let mut take = Take::open(
            storage,
            request,
            &self.settings,
            0,
            inputs,
            |input, _| {
                let endpoint = match &input {
                    Input::Mic(_) => targets.mic.clone(),
                    Input::System => targets.system.clone(),
                    Input::App(app) => Some(app.id.clone()),
                };
                devices::audio(app, input, Some(endpoint.ok_or("untested source")?))
            },
            |_, e| Err(e),
        )?;
        if self.status.rebuilt {
            take.rebuild_pointer(request.scale);
        }
        if !self.status.gestures {
            take.stop_gestures()?
        }
        Ok(take)
    }
}

/// Stops filming and listening, whatever fails. A take that cannot be closed cannot be written either.
fn halt(take: &mut Take<'_>) {
    if let Err(error) = take.pause(take.last.max(0), |_| {}) {
        eprintln!("project pause: {error}");
        take.failed = true;
        take.armed = false;
        for track in &mut take.sources {
            track.source = None;
        }
    }
}

/// What a take may still write between two looks at the disk, with room for the other programs.
const SPARE: u64 = 512 * 1024 * 1024;

/// Returns only what the user asked for: a failure suspends the take and says why, it never ends it.
/// `frames`: the pictures of a take that already films.
fn drive(
    session: &mut Session<'_>,
    take: &mut Take<'_>,
    mut frames: Option<devices::Video>,
) -> Action {
    let app = session.app;
    let mut fitted = session.status.bar();
    let mut pointer = None;
    let mut publish = Instant::now();
    let mut starting = take.armed && frames.is_none();
    let mut refresh = true;
    let mut room = take.storage.room(take.id, SPARE);
    let mut measured = Instant::now();
    loop {
        let order = session.rx.recv_timeout(Duration::from_millis(6)).ok();
        let epoch = EPOCH.load(SeqCst);
        let safe = ready();
        let hidden = session
            .target
            .as_mut()
            .and_then(|target| match target.seen() {
                Seen::Shown => None,
                Seen::Hidden => Some(Interruption::Hidden),
                Seen::Closed => Some(Interruption::Closed),
            });
        if measured.elapsed() >= Duration::from_secs(1) {
            room = take.storage.room(take.id, SPARE);
            measured = Instant::now();
        }
        let interrupted = if !safe || epoch != session.epoch {
            Some(Interruption::Session)
        } else {
            hidden.or((!room).then_some(Interruption::Space))
        };
        session.epoch = epoch;
        let status = &mut session.status;
        refresh |= order.is_some();
        match order {
            // The take is kept: there is no window to start again with, or nothing can be written.
            Some(Action::Restart) if hidden.is_some() || take.failed => {}
            Some(action @ (Action::Stop | Action::Abandon | Action::Restart)) => {
                if action == Action::Stop && take.previous.is_none() && take.next == 0 {
                    return Action::Abandon;
                }
                return action;
            }
            Some(Action::GesturesOff | Action::Erase) => {
                pointer.take();
                status.gestures = false;
                // What suspended the take is out of the way.
                if status.interrupted == Some(Interruption::Gestures) {
                    status.interrupted = None;
                }
                if order == Some(Action::Erase) {
                    status.erase_failed = take.erase_gestures().is_err();
                    status.erased = !status.erase_failed;
                } else if let Err(error) = take.stop_gestures() {
                    // Nothing follows the pointer any more. A write that failed suspends the take below.
                    eprintln!("gestures: {error}");
                }
            }
            Some(Action::Mark) => take.mark(),
            // Suspended, the pointer belongs to what the user has to sort out.
            Some(action @ (Action::Tools | Action::Draw))
                if interrupted.is_none() && status.interrupted.is_none() && !take.failed =>
            {
                board::toggle(app, action, &session.request, session.target.as_ref())
            }
            _ => {}
        }
        let toggle = order == Some(Action::Pause);
        if take.armed && (interrupted.is_some() || toggle) {
            pointer.take();
            frames.take();
            halt(take);
            status.interrupted = interrupted;
            refresh = true;
        } else if toggle && take.failed {
        } else if toggle && interrupted.is_some() {
            status.interrupted = interrupted;
        } else if starting || toggle {
            // The sound first, as in a new take: the film goes on from the date of the picture.
            let heard = take.armed
                || take
                    .resume(|input, id| devices::audio(app, input, id), |_| {})
                    .inspect_err(|error| eprintln!("resume: {error}"))
                    .is_ok();
            if heard {
                let opened = devices::video(
                    app,
                    &session.request,
                    &session.settings,
                    session.target.as_ref(),
                );
                match opened {
                    Ok(source) if epoch == EPOCH.load(SeqCst) && ready() => {
                        frames = Some(source);
                        status.interrupted = None;
                    }
                    Ok(_) => {}
                    Err(error) => eprintln!("project picture: {error}"),
                }
            }
            if frames.is_none() {
                if take.armed {
                    halt(take);
                }
                status.interrupted = Some(Interruption::Picture);
            }
        }
        starting = false;
        if let Some(shown) = board::changed() {
            take.draw(&shown);
            board::taken(take.drawings.iter().map(|d| d.picture.clone()));
        }
        if let Some(video) = frames.as_mut() {
            // A picture taken while the window was leaving the screen is never written.
            let mut gone = || {
                let target = session.target.as_mut();
                epoch != EPOCH.load(SeqCst) || target.is_some_and(|t| t.seen() != Seen::Shown)
            };
            let filmed = match video.tick() {
                Ok(_) if gone() => continue,
                Ok((latest, now)) => take.frame(latest, now, |_| {}).map(|()| now),
                Err(error) => Err(error),
            }
            .map_err(|error| (Interruption::Picture, error));
            let followed = filmed.and_then(|now| {
                if !status.gestures {
                    return Ok(());
                }
                if pointer.is_none() {
                    pointer = Some(
                        devices::Pointer::start(
                            &session.request,
                            session.target.as_ref(),
                            take.since(),
                        )
                        .map_err(|error| (Interruption::Gestures, error))?,
                    );
                }
                match &mut pointer {
                    Some(listener) => listener.flush(take, now),
                    None => Ok(()),
                }
                .map_err(|error| (Interruption::Gestures, error))
            });
            if let Err((why, error)) = followed {
                eprintln!("project suspended: {error}");
                pointer.take();
                frames.take();
                if take.armed {
                    halt(take);
                }
                status.interrupted = Some(why);
                refresh = true;
            }
        }
        if take.failed {
            // Above any other reason, and for good: what the take holds can only be kept.
            pointer.take();
            frames.take();
            if take.armed {
                halt(take);
            }
            refresh |= status.interrupted != Some(Interruption::Failed);
            status.interrupted = Some(Interruption::Failed);
        } else if !take.armed {
            // Paused, the bar still says what became of the window.
            let now = match (hidden, status.interrupted) {
                (Some(why), _) => Some(why),
                (None, Some(Interruption::Hidden)) => Some(Interruption::Back),
                (None, same) => same,
            };
            refresh |= now != status.interrupted;
            status.interrupted = now;
        }
        if refresh || publish.elapsed() >= Duration::from_millis(100) {
            if status.interrupted.is_some() {
                board::calm(app);
            }
            devices::follow(
                app,
                &session.request,
                session.target.as_ref(),
                hidden.is_none(),
            );
            status.board = board::state();
            if fitted != status.bar() {
                fitted = status.bar();
                devices::fit(app, fitted);
            }
            let chosen = latest(&session.chosen);
            status.levels = Levels::default();
            for track in &take.sources {
                let level = track.source.as_ref().map(Source::level);
                match &track.input {
                    Input::Mic(_) => status.levels.mic = level,
                    Input::System => status.levels.system = level,
                    Input::App(app) => status.levels.apps.extend(
                        chosen
                            .iter()
                            .find(|heard| heard.app.id == app.id)
                            .map(|heard| level_of(heard, level)),
                    ),
                }
            }
            status.picture = Some(take.picture.clone());
            status.marks = take.marks.len();
            if let Some((w, h)) = session.target.as_ref().and_then(|target| target.size()) {
                let (_, _, right, bottom) = session.request.rect;
                status.cropped = w & !1 > right || h & !1 > bottom;
            }
            let elapsed = take.active_at(take.last).unwrap_or(take.clock.elapsed);
            set_state(app, |s| {
                s.recording = true;
                s.paused = !take.armed;
                s.elapsed_ms = (elapsed / 10000) as u64;
                s.project = Some(status.clone());
            });
            publish = Instant::now();
            refresh = false;
        }
    }
}
