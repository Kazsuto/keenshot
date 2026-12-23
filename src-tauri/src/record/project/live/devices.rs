//! Windows adapters. The isolated UI test cannot instantiate these.
use super::*;
use crate::text;
use crate::video_project::gestures::{Button, Motion, Shape};
use pointer::Sample;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn watch_session(window: &WebviewWindow, hwnd: HWND) -> Result<(), String> {
    // SAFETY: the session window owns this HWND, with matching unregistration on destruction.
    unsafe { WTSRegisterSessionNotification(hwnd, 0) }.map_err(text)?;
    WATCHING.store(true, SeqCst);
    let id = hwnd.0 as isize;
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            WATCHING.store(false, SeqCst);
            // SAFETY: unregister only the HWND registered above.
            let _ = unsafe { WTSUnRegisterSessionNotification(HWND(id as *mut c_void)) };
        }
    });
    Ok(())
}

pub fn watch_bar(window: &WebviewWindow) {
    window.on_window_event(|event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            EPOCH.fetch_add(1, SeqCst);
        }
    });
}

pub use super::shown as visible;
use super::window::Film;
pub use super::window::Target;

pub fn manual(window: &WebviewWindow) -> bool {
    surfaces::manual_overlay(window.label()) && matches!(window.is_visible(), Ok(true))
}
pub fn paths(app: &AppHandle) -> Result<(PathBuf, PathBuf), String> {
    Ok((crate::data_dir(app)?, std::env::temp_dir()))
}
pub fn settings(app: &AppHandle) -> Settings {
    settings::get(app)
}
pub fn screen(window: &WebviewWindow) -> Result<(isize, f64, (u32, u32)), String> {
    let monitor = surfaces::monitor_of(window)?;
    let rect = crate::capture::monitor_rect(monitor)?;
    Ok((
        monitor,
        window.scale_factor().map_err(text)?,
        (
            (rect.right - rect.left) as u32,
            (rect.bottom - rect.top) as u32,
        ),
    ))
}
pub fn show(
    window: &WebviewWindow,
    request: &Request,
    isolated: bool,
    settings: &Settings,
) -> Result<(), String> {
    if isolated {
        // Nothing marks the area: the window can leave it.
        return surfaces::start_window_recording(
            window.app_handle(),
            request.monitor,
            request.rect,
        );
    }
    surfaces::start_recording(
        window.app_handle(),
        request.monitor,
        request.rect,
        Some(window.label().into()),
        settings,
    )
}
pub fn prompter(app: &AppHandle, request: &Request) -> Result<(), String> {
    surfaces::open_prompter(app, request.monitor, request.rect)
}
pub use crate::shortcuts::marking;
pub fn end(app: &AppHandle) {
    crate::record::end(app)
}
pub fn failed(app: &AppHandle, error: &str) {
    let message = if error == NO_WINDOW {
        "projectNoWindow"
    } else if error.starts_with(UNFINISHED) {
        "projectUnfinished"
    } else {
        "projectFailed"
    };
    surfaces::toast(app, message);
}

/// A message named by its key in `Toast.tsx`.
pub fn tell(app: &AppHandle, message: &str) {
    surfaces::toast(app, message);
}
pub use surfaces::check_toast;

pub fn undeleted(app: &AppHandle) {
    tell(app, "projectUndeleted");
}

pub fn edit(app: &AppHandle, draft: u128) {
    if let Err(error) = crate::retouch::studio::take(app, draft) {
        crate::commands::trace(format_args!("project open: {error}"));
        surfaces::toast(app, "projectOpenFailed");
    }
}

pub fn audio(_: &AppHandle, input: Input, id: Option<String>) -> Result<Source, String> {
    if let Input::Mic(chosen) = &input {
        let mics = audio::microphones()?;
        let mic = id.as_ref().or(chosen.as_ref()).or(mics.default.as_ref());
        if !mics.list.iter().any(|m| Some(&m.id) == mic && !m.muted) {
            return Err("microphone unavailable".into());
        }
        let endpoint = mic.cloned();
        return Source::timed(input, endpoint);
    }
    Source::timed(input, id)
}

pub fn apps() -> Result<Vec<audio::apps::Heard>, String> {
    audio::apps::heard()
}

pub fn included(apps: &[audio::apps::App]) -> Result<(Vec<Vec<String>>, bool), String> {
    audio::apps::included(apps)
}

pub fn closed(id: &str) -> bool {
    audio::apps::closed(id)
}

fn date() -> Option<i64> {
    let (mut counter, mut rate) = (0, 0);
    // SAFETY: both output pointers are writable local i64s.
    unsafe {
        QueryPerformanceCounter(&mut counter).ok()?;
        QueryPerformanceFrequency(&mut rate).ok()?;
    }
    (rate > 0).then(|| (i128::from(counter) * i128::from(SECOND) / i128::from(rate)) as i64)
}

enum Shots {
    Area { latest: Latest, _grab: Grabbing },
    Window(Film),
}

impl Shots {
    fn latest(&mut self) -> &Latest {
        match self {
            Shots::Area { latest, .. } => latest,
            Shots::Window(film) => film.latest(),
        }
    }
}

pub struct Video {
    shots: Shots,
    current: Latest,
}

pub fn video(
    _: &AppHandle,
    request: &Request,
    settings: &Settings,
    target: Option<&Target>,
) -> Result<Video, String> {
    let interval = Some(Duration::from_secs_f64(0.5 / f64::from(settings.video_fps)));
    let (_, _, right, bottom) = request.rect;
    let mut shots = match target {
        Some(target) => Shots::Window(Film::open(
            target,
            (right, bottom),
            settings.rec_cursor,
            interval,
        )?),
        None => {
            let (grab, latest) =
                Grab::open(request.monitor, request.rect, settings.rec_cursor, interval)?;
            Shots::Area {
                latest,
                _grab: grab,
            }
        }
    };
    first_frame(shots.latest()).ok_or("missing first frame")?;
    Ok(Video {
        shots,
        current: Default::default(),
    })
}

impl Video {
    pub fn tick(&mut self) -> Result<(&Latest, i64), String> {
        let mut next = self.shots.latest().lock().map_err(text)?;
        let mut current = self.current.lock().map_err(text)?;
        if (next.0, next.2) != (current.0, current.2) {
            std::mem::swap(&mut current.1, &mut next.1);
            current.0 = next.0;
            current.2 = next.2;
        }
        Ok((
            &self.current,
            date().ok_or("performance counter unavailable")?,
        ))
    }
}

struct Accepted {
    origin: (i32, i32),
    rect: Rect,
    /// Points are then counted from its corner, wherever it is.
    target: Option<Target>,
    epoch: u64,
    pressed: Option<Button>,
    queue: std::collections::VecDeque<(i64, Sample)>,
}
static EVENTS: Mutex<Option<Accepted>> = Mutex::new(None);

impl Accepted {
    fn sample(&mut self, point: windows::Win32::Foundation::POINT, message: u32) -> Sample {
        let (x, y) = match &self.target {
            Some(target) => match target.local(point) {
                Some(local) => local,
                None => return Sample::Outside,
            },
            None => (
                point.x.wrapping_sub(self.origin.0) as u32,
                point.y.wrapping_sub(self.origin.1) as u32,
            ),
        };
        let (l, t, r, b) = self.rect;
        if !(l..r).contains(&x) || !(t..b).contains(&y) {
            return Sample::Outside;
        }
        let mut pid = 0;
        // SAFETY: point is passed by value, pid is writable. Reject unknown windows too.
        unsafe { GetWindowThreadProcessId(WindowFromPoint(point), Some(&mut pid)) };
        if pid == 0 || pid == std::process::id() {
            return Sample::Control;
        }
        let motion = match message {
            WM_LBUTTONDOWN => Motion::Down(Button::Left),
            WM_LBUTTONUP => Motion::Up(Button::Left),
            WM_RBUTTONDOWN => Motion::Down(Button::Right),
            WM_RBUTTONUP => Motion::Up(Button::Right),
            WM_MBUTTONDOWN => Motion::Down(Button::Middle),
            WM_MBUTTONUP => Motion::Up(Button::Middle),
            _ => Motion::Move,
        };
        let mut info = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: initialized output with correct size. System cursors are shared, never copied.
        let shape = unsafe {
            if GetCursorInfo(&mut info).is_err() || info.flags != CURSOR_SHOWING {
                return Sample::Outside;
            }
            [
                (IDC_HAND, Shape::Hand),
                (IDC_IBEAM, Shape::Text),
                (IDC_CROSS, Shape::Cross),
            ]
            .into_iter()
            .find(|(id, _)| LoadCursorW(None, *id).ok() == Some(info.hCursor))
            .map_or(Shape::Arrow, |(_, s)| s)
        };
        Sample::Chart(x, y, shape, motion)
    }
}

unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        if let Some(stream) = EVENTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .filter(|s| s.epoch == EPOCH.load(SeqCst))
        {
            if let Some(at) = date() {
                // SAFETY: a low-level mouse callback with non-negative code supplies this structure.
                let event =
                    stream.sample(unsafe { (*(l.0 as *const MSLLHOOKSTRUCT)).pt }, w.0 as u32);
                if stream.queue.len() >= 254 {
                    stream.queue.clear();
                    stream.pressed = None;
                    stream.queue.push_back((at, Sample::Outside));
                }
                stream.queue.push_back((at, event));
                match event {
                    Sample::Chart(_, _, _, Motion::Down(button)) => stream.pressed = Some(button),
                    Sample::Chart(x, y, shape, Motion::Up(button)) => {
                        if stream.pressed.take() == Some(button) {
                            stream
                                .queue
                                .push_back((at, Sample::Chart(x, y, shape, Motion::Click(button))))
                        }
                    }
                    Sample::Outside | Sample::Control => stream.pressed = None,
                    _ => {}
                }
            }
        }
    }
    // SAFETY: unchanged arguments from this hook.
    unsafe { CallNextHookEx(None, code, w, l) }
}

pub struct Pointer {
    _listener: crate::marks::Listener,
}

impl Pointer {
    pub fn start(request: &Request, target: Option<&Target>) -> Result<Self, String> {
        let origin = super::window::origin(request.monitor, target.is_some())?;
        let listener = crate::marks::Listener::start(false, Some(mouse))?;
        *EVENTS.lock().map_err(text)? = Some(Accepted {
            origin,
            rect: request.rect,
            target: target.cloned(),
            epoch: EPOCH.load(SeqCst),
            pressed: None,
            queue: Default::default(),
        });
        Ok(Self {
            _listener: listener,
        })
    }
    pub fn flush(&mut self, take: &mut Take<'_>, now: i64) -> Result<(), String> {
        let events = {
            let mut slot = EVENTS.lock().map_err(text)?;
            let stream = slot.as_mut().ok_or("no gesture listener")?;
            let n = stream.queue.partition_point(|(at, _)| *at < now);
            stream.queue.drain(..n).collect::<Vec<_>>()
        };
        for (at, event) in events {
            take.gesture(at, event)?;
        }
        Ok(())
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        EVENTS.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}
