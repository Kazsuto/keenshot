//! Manual takes share the recording lock and transport with Quick. No
//! thumbnail, title, Marks, agent result or output action on this path.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use studio::{Control, Inputs, Levels, Plan, Probe, Status};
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
    live.controls
        .as_ref()
        .ok_or(NO_BAR)?
        .send(if matches!(action, Control::Erase) {
            Action::Erase
        } else {
            Action::GesturesOff
        })
        .map_err(crate::text)
}

struct Preview {
    owner: String,
    inputs: Inputs,
    mic: Option<Source>,
    system: Option<Source>,
    last: Instant,
    opened: Instant,
    epoch: u64,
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

impl Inputs {
    fn valid(&self) -> bool {
        self.device
            .as_ref()
            .is_none_or(|id| !id.is_empty() && id.len() <= 1024 && !id.contains('\0'))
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
        let system = if inputs.system {
            open(Input::System)
        } else {
            None
        };
        if !manual(&window) || epoch != EPOCH.load(SeqCst) {
            return Err("interrupted".into());
        }
        let opened = Instant::now();
        *slot = Some(Preview {
            owner: window.label().into(),
            inputs,
            mic,
            system,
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
        folder: None,
    };
    if p.inputs.mic && levels.mic.is_none() || p.inputs.system && levels.system.is_none() {
        slot.take();
    }
    Ok(levels)
}

#[derive(Default)]
struct Endpoints {
    mic: Option<String>,
    system: Option<String>,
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
        system: endpoint(p.system, inputs.system)?,
    })
}

fn rectangle(plan: &Plan, screen: (u32, u32)) -> Result<Rect, String> {
    let (x, y, w, h) = (plan.x, plan.y, plan.width, plan.height);
    if !plan.inputs.valid()
        || plan.delay > 60
        || w < 2
        || h < 2
        || w % 2 != 0
        || h % 2 != 0
        || w > screen.0.saturating_sub(x)
        || h > screen.1.saturating_sub(y)
        || u64::from(w) * u64::from(h) > 8192 * 4096
    {
        return Err("invalid project selection".into());
    }
    Ok((x, y, x + w, y + h))
}

pub fn start(window: WebviewWindow, plan: Plan) -> Result<(), String> {
    let app = window.app_handle().clone();
    if !manual(&window) {
        return Err("manual selection required".into());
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
    let targets = endpoints(&window, &plan.inputs)?;
    let settings = Settings {
        rec_bar: true,
        rec_keys: false,
        rec_clicks: false,
        rec_cursor: plan.cursor,
        rec_mic_device: plan.inputs.device,
        ..devices::settings(&app)
    };
    let (data, temp) = devices::paths(&app)?;
    let (tx, rx) = mpsc::channel();
    let delay = crate::record::countdown(request.delay, &settings);
    let status = Status {
        gestures: plan.gestures,
        countdown: delay,
        mic: request.mic,
        system: request.system,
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
    if let Err(e) = devices::show(&window, &request, &settings) {
        cleanup(&app);
        return Err(e);
    }
    set_state(&app, |_| {});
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
            devices::failed(&app);
        }
    }) {
        cleanup(&app);
        return Err(crate::text(error));
    }
    Ok(())
}

fn cleanup(app: &AppHandle) {
    *BAR.lock().unwrap_or_else(PoisonError::into_inner) = None;
    devices::end(app);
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
    rx: mpsc::Receiver<Action>,
    status: Status,
    epoch: u64,
}

impl Session<'_> {
    /// Before the first image every action but pause cancels the take, as `record::act` does for Quick.
    fn cancelled(&self) -> bool {
        self.rx
            .recv_timeout(Duration::from_millis(20))
            .is_ok_and(|action| action != Action::Pause)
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
            let seconds = countdown
                .saturating_duration_since(Instant::now())
                .as_secs()
                + 1;
            if self.status.countdown != seconds as u8 {
                self.status.countdown = seconds as u8;
                set_state(self.app, |s| s.project = Some(self.status.clone()));
            }
            if self.cancelled() {
                return Ok(());
            }
        }
        self.status.countdown = 0;
        loop {
            if !ready() || self.epoch != EPOCH.load(SeqCst) {
                return Err(NO_BAR.into());
            }
            let app = self.app;
            let targets = &self.targets;
            let storage = Storage {
                data: self.storage.data,
                temp: self.storage.temp,
            };
            let mut take = Take::begin(
                &storage,
                &self.request,
                &self.settings,
                0,
                |input, _| {
                    let endpoint = match input {
                        Input::Mic(_) => targets.mic.clone(),
                        Input::System => targets.system.clone(),
                    };
                    devices::audio(app, input, Some(endpoint.ok_or("untested source")?))
                },
                |_, e| Err(e),
            )?;
            if !self.status.gestures {
                take.stop_gestures()?
            }
            let id = take.id;
            let action = drive(self, &mut take)?;
            match action {
                Action::Restart | Action::Abandon => {
                    drop(take);
                    self.storage.abandon(id)?;
                    if action == Action::Abandon {
                        return Ok(());
                    }
                }
                _ => {
                    set_state(app, |s| {
                        s.recording = false;
                        s.converting = true;
                    });
                    let last = take.last;
                    let draft = take.finish(last, |_| {})?;
                    if self.settings.edit_project {
                        devices::edit(app, draft);
                    }
                    return Ok(());
                }
            }
        }
    }
}

fn drive(session: &mut Session<'_>, take: &mut Take<'_>) -> Result<Action, String> {
    let app = session.app;
    let mut frames = None;
    let mut pointer = None;
    let mut publish = Instant::now();
    let mut starting = true;
    loop {
        let order = session.rx.recv_timeout(Duration::from_millis(6)).ok();
        let epoch = EPOCH.load(SeqCst);
        let safe = ready();
        let interrupted = !safe || epoch != session.epoch;
        session.epoch = epoch;
        let status = &mut session.status;
        let mut refresh = order.is_some() || starting;
        match order {
            Some(action @ (Action::Stop | Action::Abandon | Action::Restart)) => {
                if action == Action::Stop && take.previous.is_none() && take.next == 0 {
                    return Ok(Action::Abandon);
                }
                return Ok(action);
            }
            Some(Action::GesturesOff | Action::Erase) => {
                pointer.take();
                status.gestures = false;
                if order == Some(Action::Erase) {
                    status.erase_failed = take.erase_gestures().is_err();
                    status.erased = !status.erase_failed;
                } else {
                    take.stop_gestures()?;
                }
            }
            _ => {}
        }
        let toggle = order == Some(Action::Pause);
        if take.armed && (interrupted || toggle) {
            pointer.take();
            frames.take();
            take.pause(take.last.max(0), |_| {})?;
            status.interrupted = interrupted;
            refresh = true;
        } else if !interrupted && (starting || (toggle && !take.armed)) {
            let opened = devices::video(app, &session.request, &session.settings);
            if let Ok(source) = opened {
                if !take.armed {
                    take.resume(|input, id| devices::audio(app, input, id), |_| {})?;
                }
                if epoch == EPOCH.load(SeqCst) && ready() {
                    frames = Some(source);
                    status.interrupted = false;
                }
            }
            if frames.is_none() {
                if take.armed {
                    take.pause(take.last.max(0), |_| {})?;
                }
                status.interrupted = true;
            }
        }
        starting = false;
        if let Some(video) = frames.as_mut() {
            let (latest, now) = video.tick()?;
            if epoch != EPOCH.load(SeqCst) {
                continue;
            }
            if let Err(e) = take.frame(latest, now, |_| {}) {
                if take.armed {
                    return Err(e);
                }
                pointer.take();
                frames.take();
                status.interrupted = true;
                refresh = true;
            } else if status.gestures {
                if pointer.is_none() {
                    pointer = Some(devices::Pointer::start(&session.request)?);
                }
                if let Some(listener) = &mut pointer {
                    listener.flush(take, now)?;
                }
            }
        }
        if refresh || publish.elapsed() >= Duration::from_millis(100) {
            status.levels = Levels::default();
            for track in &take.sources {
                let level = track.source.as_ref().map(Source::level);
                match track.input {
                    Input::Mic(_) => status.levels.mic = level,
                    Input::System => status.levels.system = level,
                }
            }
            let elapsed = take.active_at(take.last).unwrap_or(take.clock.elapsed);
            set_state(app, |s| {
                s.recording = true;
                s.paused = !take.armed;
                s.elapsed_ms = (elapsed / 10000) as u64;
                s.project = Some(status.clone());
            });
            publish = Instant::now();
        }
    }
}
