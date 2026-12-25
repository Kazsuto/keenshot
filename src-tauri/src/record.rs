//! Screen recording: an area of a screen to an MP4 or a GIF, with the microphone and the PC's sound.
//! The frames come from Windows Graphics Capture, which leaves out KeenShot's own surfaces (the control
//! bar, the dimmed screens); `media.rs` writes them as they come, so a crash loses only the last seconds.

use std::ffi::c_void;
use std::fs;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings,
    Settings as CaptureSettings,
};

use crate::audio::{self, Input, Source, CHANNELS};
use crate::capture::Rect;
use crate::marks::Marks;
use crate::media::{self, GifOptions, Writer, RATE, SECOND};
use crate::settings::{self, Settings, VideoMax};
use crate::{modes, shell, surfaces, thumbs};

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) mod project;
pub(crate) mod studio;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// What the control bar, the tray menu and the shortcuts ask of a recording.
#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Stop,
    /// Pauses, or resumes when paused.
    Pause,
    /// Throws away what was recorded and starts again.
    Restart,
    /// Stops and throws the recording away.
    Abandon,
    /// An agent's recording reached its longest time; never sent by the bar.
    #[serde(skip)]
    Limit,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    #[serde(skip)]
    GesturesOff,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    #[serde(skip)]
    Erase,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    #[serde(skip)]
    Mark,
    /// Shows or hides the drawing tools of a project's take.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    #[serde(skip)]
    Tools,
    /// Draws on the film, or uses the application under it.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    #[serde(skip)]
    Draw,
    /// The drawings, or what they are made with, changed.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    #[serde(skip)]
    Drawn,
}

/// A recording to start: a rectangle of a monitor (`HMONITOR`), in physical pixels of that monitor.
#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub monitor: isize,
    pub rect: Rect,
    pub scale: f64,
    pub gif: bool,
    pub mic: bool,
    pub system: bool,
    /// Seconds the capture bar asked to wait, counted instead of the settings' countdown; 0 for none.
    pub delay: u8,
    /// Set for an agent's recording: the longest it records, in seconds. It writes none of the user's settings, shows
    /// its bar whatever they say, and starts without a countdown.
    pub agent: Option<u32>,
}

/// What the control bar shows.
#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub recording: bool,
    pub paused: bool,
    /// Recorded time, pauses left out.
    pub elapsed_ms: u64,
    pub gif: bool,
    /// The recording stopped and its file is being made (a GIF takes a while).
    pub converting: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<studio::Status>,
}

/// How an agent's last recording ended, as `get_recording` tells it.
#[derive(Serialize, Clone, Default, Debug)]
pub struct Outcome {
    /// `stopped`, `max_reached`, `abandoned` or `failed`.
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Outcome {
    fn ended(state: &'static str) -> Outcome {
        Outcome {
            state,
            ..Default::default()
        }
    }
}

/// The outcome of the last agent's recording, emptied when another starts.
static OUTCOME: Mutex<Option<Outcome>> = Mutex::new(None);

/// Written next to a recording in progress: what a recovery needs to finish it.
#[derive(Serialize, Deserialize, Clone)]
struct Meta {
    name: String,
    gif: bool,
    /// Started by an agent: a crash discards it rather than offering it to the user. Absent from older notes.
    #[serde(default)]
    agent: bool,
    /// The program filmed, for the history; empty when unknown. Absent from older notes.
    #[serde(default)]
    app: String,
}

/// The recording in progress, `None` when there is none. Set from the panel's start to the file's delivery.
static LIVE: Mutex<Option<Live>> = Mutex::new(None);

struct Live {
    /// `None` during the countdown.
    controls: Option<mpsc::Sender<Action>>,
    state: State,
    /// An agent's recording: its longest time, in seconds.
    agent: Option<u32>,
    /// Abandon was asked: kept until the file is delivered, for an order that comes before the recording takes orders
    /// or while its file is being made.
    abandon: bool,
}

/// Why an agent's recording does not start: its control bar, which lets the user stop it, could not open.
pub const NO_BAR: &str = "the recording's control bar could not open";

/// Whether the recording in progress was abandoned.
fn abandoned() -> bool {
    LIVE.lock()
        .unwrap()
        .as_ref()
        .is_some_and(|live| live.abandon)
}

/// A delay chosen on the bar replaces the saved countdown for this take.
fn countdown(delay: u8, settings: &Settings) -> u8 {
    if delay == 0 && settings.rec_countdown {
        settings.rec_countdown_seconds
    } else {
        delay
    }
}

/// True from the start of a recording (its countdown included) until its file is delivered.
pub fn busy() -> bool {
    LIVE.lock().unwrap().is_some()
}

pub fn state() -> State {
    LIVE.lock()
        .unwrap()
        .as_ref()
        .map(|live| live.state.clone())
        .unwrap_or_default()
}

/// The agent's recording in progress: its state, its longest time in seconds, and whether it takes orders yet (not
/// while it starts). `None` without one, and while the recording in progress is the user's.
pub fn agents() -> Option<(State, u32, bool)> {
    let live = LIVE.lock().unwrap();
    let live = live.as_ref()?;
    Some((live.state.clone(), live.agent?, live.controls.is_some()))
}

/// How the last agent's recording ended; `None` while one runs, and before any.
pub fn outcome() -> Option<Outcome> {
    OUTCOME.lock().unwrap().clone()
}

fn set_state(app: &AppHandle, change: impl FnOnce(&mut State)) {
    let state = {
        let mut live = LIVE.lock().unwrap();
        let Some(live) = live.as_mut() else { return };
        change(&mut live.state);
        live.state.clone()
    };
    let _ = app.emit("record:state", state);
}

/// The recording leaves: the screens and the bar come back to normal, and the record shortcuts start a new one.
fn end(app: &AppHandle) {
    // Even after a panic poisoned the lock: `busy()` would refuse every capture until a restart.
    *LIVE.lock().unwrap_or_else(PoisonError::into_inner) = None;
    LIVE.clear_poison();
    let _ = app.emit("record:state", State::default());
    surfaces::end_recording(app);
    modes::restore_icons();
}

/// Where recordings in progress are written, outside the temporary folder that each launch empties.
fn work_folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(crate::data_dir(app)?.join("recording"))
}

/// Runs an action of the bar, the tray menu or a shortcut on the recording in progress.
pub fn act(app: &AppHandle, action: Action) {
    crate::commands::trace(format_args!("record {action:?}"));
    let controls = LIVE.lock().unwrap().as_mut().map(|live| {
        live.abandon |= action == Action::Abandon;
        live.controls.clone()
    });
    match controls {
        Some(Some(controls)) => {
            let _ = controls.send(action);
        }
        #[cfg(any(test, all(debug_assertions, feature = "studio")))]
        Some(None) if matches!(action, Action::Tools | Action::Draw | Action::Drawn) => {}
        // During the countdown, every action but pause cancels it.
        Some(None) if action != Action::Pause => {
            modes::cancel_timer(app);
        }
        _ => {}
    }
}

fn quick_screen(settings: &Settings, monitor: isize, scale: f64, rect: Rect) -> Request {
    Request {
        monitor,
        rect,
        scale,
        gif: settings.rec_gif,
        mic: settings.rec_mic,
        system: settings.rec_system,
        delay: 0,
        agent: None,
    }
}

/// The shortcut "record the screen": stops the recording in progress, or records the whole screen under the
/// pointer at once, with the sound switches of the capture bar's Video mode.
pub fn toggle_screen(app: &AppHandle) {
    if busy() {
        return act(app, Action::Stop);
    }
    let settings = settings::get(app);
    let start = || -> Result<(), String> {
        let (monitor, scale) = modes::screen_under_pointer(app)?;
        let screen = crate::capture::monitor_rect(monitor)?;
        let rect = (
            0,
            0,
            (screen.right - screen.left) as u32,
            (screen.bottom - screen.top) as u32,
        );
        let request = quick_screen(&settings, monitor, scale, rect);
        start(app, request, None)
    };
    if let Err(error) = start() {
        eprintln!("record screen: {error}");
    }
}

/// The shortcut "record an area": stops the recording in progress, or opens the capture bar in Video mode.
pub fn toggle_area(app: &AppHandle) {
    if busy() {
        return act(app, Action::Stop);
    }
    if let Err(error) =
        surfaces::toggle_overlays(app, surfaces::Start::Record, crate::modes::Then::Settings)
    {
        eprintln!("record area: {error}");
    }
}

/// Starts a recording: the panel's switches are kept for the next one, the microphone is checked, the
/// screens dim around the area (`overlay`: the label of the overlay it was chosen on), then the bar's delay or
/// the countdown the settings want, never both, then the recording itself, on a thread of its own.
pub fn start(app: &AppHandle, request: Request, overlay: Option<String>) -> Result<(), String> {
    // Read before taking `LIVE`: `scroll::start` reads `busy()` while it holds its own lock.
    if crate::scroll::busy() {
        return Err("a scrolling capture is in progress".into());
    }
    {
        let mut live = LIVE.lock().unwrap();
        if live.is_some() {
            return Err("a recording is in progress".into());
        }
        *live = Some(Live {
            controls: None,
            state: State {
                gif: request.gif,
                ..Default::default()
            },
            agent: request.agent,
            abandon: false,
        });
    }
    if request.agent.is_some() {
        *OUTCOME.lock().unwrap() = None;
    }
    // Without a selection, which reads the window in front as it opens, the name's {app} and {title} are read here.
    if overlay.is_none() {
        surfaces::set_source(crate::shell::foreground());
    }
    crate::commands::trace(format_args!("record start {request:?}"));
    let settings = match request.agent {
        // An agent changes none of the user's settings, and its bar, shown at once, tells the user it records. The
        // keys typed are never drawn: they would show what is typed anywhere, outside the area filmed too.
        Some(_) => Settings {
            rec_bar: true,
            rec_countdown: false,
            rec_keys: false,
            ..settings::get(app)
        },
        // A settings file that cannot be written does not stop the recording, which is live already: the switches
        // are kept in memory, only not for the next launch.
        None => settings::update(app, |settings| {
            (settings.rec_gif, settings.rec_mic, settings.rec_system) =
                (request.gif, request.mic, request.system);
        })
        .unwrap_or_else(|error| {
            eprintln!("record settings: {error}");
            settings::get(app)
        }),
    };
    // A GIF is silent; an agent never hears the microphone.
    let mic = request.mic && !request.gif && request.agent.is_none();
    if mic {
        match audio::microphones() {
            Ok(audio::Microphones { list: all, default }) => {
                let chosen = settings.rec_mic_device.clone().or(default);
                if let Some(key) = mic_warning(&all, chosen.as_deref()) {
                    surfaces::toast(app, key);
                }
            }
            Err(error) => eprintln!("microphones: {error}"),
        }
    }
    if let Err(error) =
        surfaces::start_recording(app, request.monitor, request.rect, overlay, &settings)
    {
        eprintln!("{error}");
        // An agent's recording is never made without the bar that lets the user stop it.
        if request.agent.is_some() {
            end(app);
            return Err(NO_BAR.into());
        }
    }
    let app = app.clone();
    thread::spawn(move || {
        let seconds = countdown(request.delay, &settings);
        // A panic still ends the recording below: otherwise `busy()` would refuse every capture until a restart.
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
            match seconds == 0 || modes::count_down(&app, seconds) {
                true => record(&app, request, mic, &settings),
                false => Ok(Outcome::ended("abandoned")),
            }
        }))
        .unwrap_or_else(|_| Err("the recording thread panicked".into()));
        let outcome = result.unwrap_or_else(|error| {
            eprintln!("recording: {error}");
            surfaces::toast(&app, "recordFailed");
            Outcome {
                error: Some(error),
                ..Outcome::ended("failed")
            }
        });
        // Before `end`: once `busy()` is false, an agent waiting for the end reads it.
        if request.agent.is_some() {
            *OUTCOME.lock().unwrap() = Some(outcome);
        }
        end(&app);
    });
    Ok(())
}

/// The message a recording with the microphone starts with, for the microphone `chosen` among `all`:
/// none when it is there and on.
fn mic_warning(all: &[audio::Microphone], chosen: Option<&str>) -> Option<&'static str> {
    match all
        .iter()
        .find(|microphone| Some(microphone.id.as_str()) == chosen)
    {
        None => Some("micMissing"),
        Some(microphone) if microphone.muted => Some("micMuted"),
        Some(_) => None,
    }
}

/// The size a recording of `width` by `height` pixels is encoded at: the settings' largest size and scale,
/// even sides as H.264 needs, at most 4096 wide.
pub fn output_size((width, height): (u32, u32), scale: f64, settings: &Settings) -> (u32, u32) {
    let mut fit: f64 = 1.0;
    if settings.video_downscale && scale > 1.0 {
        fit = 1.0 / scale;
    }
    let (box_w, box_h) = match settings.video_max {
        VideoMax::Origin => (4096.0, 4096.0),
        VideoMax::P1080 => (1920.0, 1080.0),
        VideoMax::P720 => (1280.0, 720.0),
    };
    // A tall area fits the box turned on its side.
    let (box_w, box_h) = if height > width {
        (box_h, box_w)
    } else {
        (box_w, box_h)
    };
    fit = fit.min(box_w / width as f64).min(box_h / height as f64);
    let even = |length: u32| ((length as f64 * fit) as u32 & !1).max(2);
    (even(width), even(height))
}

/// Keeps the newest frame of the area, cropped, as BGRA rows, and counts them. The scrolling capture reads it too.
pub(crate) struct Grab {
    rect: Rect,
    latest: Latest,
    /// A window can change size: what `rect` asks and the frame does not have is black.
    margins: bool,
    scratch: Vec<u8>,
}

/// The newest frame a `Grab` keeps, and how many it has seen.
pub(crate) type Latest = Arc<Mutex<Newest>>;
type Newest = (u64, Vec<u8>, Option<i64>);

/// Takes a newer picture without copying it: the capture gets the spare buffer.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn advance(current: &mut Newest, next: &mut Newest) {
    if (next.0, next.2) != (current.0, current.2) {
        std::mem::swap(&mut current.1, &mut next.1);
        (current.0, current.2) = (next.0, next.2);
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
fn capture_frame(
    latest: &Latest,
    bytes: usize,
    now: i64,
    previous: Option<(u64, i64)>,
) -> Option<(u64, i64, Option<Vec<u8>>)> {
    let frame = latest.lock().unwrap();
    frame
        .2
        .filter(|&at| at >= 0 && at <= now && frame.0 > 0 && frame.1.len() == bytes)
        .map(|at| {
            let changed = Some((frame.0, at)) != previous;
            (frame.0, at, changed.then(|| frame.1.clone()))
        })
}

/// The newest frame and its number, if it is newer than `seen`.
pub(crate) fn take_new(latest: &Latest, seen: u64) -> Option<(u64, Vec<u8>)> {
    let latest = latest.lock().unwrap();
    (latest.0 > seen && !latest.1.is_empty()).then(|| (latest.0, latest.1.clone()))
}

/// The first frame of a grab, which comes within a few frames; `None` when none came in 2 s.
pub(crate) fn first_frame(latest: &Latest) -> Option<(u64, Vec<u8>)> {
    let waited = Instant::now();
    loop {
        if let Some(frame) = take_new(latest, 0) {
            return Some(frame);
        }
        if waited.elapsed() > Duration::from_secs(2) {
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// A grab running; dropped, it stops. The capture's own control has no `Drop`: an early return would
/// otherwise leave the screen captured until KeenShot quits.
pub(crate) struct Grabbing(Option<windows_capture::capture::CaptureControl<Grab, Error>>);

impl Drop for Grabbing {
    fn drop(&mut self) {
        if let Some(control) = self.0.take() {
            let _ = control.stop();
        }
    }
}

impl Grab {
    /// Starts grabbing `rect` of a screen, with the pointer if `cursor`, a frame every `interval` at most
    /// (as the screen draws them without one). Returns the grab, which stops when dropped, and where its frames go.
    pub(crate) fn open(
        monitor: isize,
        rect: Rect,
        cursor: bool,
        interval: Option<Duration>,
    ) -> Result<(Grabbing, Latest), String> {
        Self::grab(
            Monitor::from_raw_hmonitor(monitor as *mut c_void),
            SecondaryWindowSettings::Default,
            rect,
            false,
            cursor,
            interval,
        )
    }

    /// As `open`, for one window alone, its separate menus and dialogs left out: a picture of `size`, the
    /// window at its top left corner whatever its own size becomes.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub(crate) fn window(
        window: isize,
        size: (u32, u32),
        cursor: bool,
        interval: Option<Duration>,
    ) -> Result<(Grabbing, Latest), String> {
        use windows_capture::graphics_capture_api::GraphicsCaptureApi;
        // A Windows without this setting never adds them.
        let secondary = match GraphicsCaptureApi::is_secondary_windows_supported() {
            Ok(true) => SecondaryWindowSettings::Exclude,
            _ => SecondaryWindowSettings::Default,
        };
        Self::grab(
            windows_capture::window::Window::from_raw_hwnd(window as *mut c_void),
            secondary,
            (0, 0, size.0, size.1),
            true,
            cursor,
            interval,
        )
    }

    fn grab<T>(
        item: T,
        secondary: SecondaryWindowSettings,
        rect: Rect,
        margins: bool,
        cursor: bool,
        interval: Option<Duration>,
    ) -> Result<(Grabbing, Latest), String>
    where
        T: TryInto<GraphicsCaptureItemType> + Send + 'static,
    {
        let latest = Latest::default();
        let capture = CaptureSettings::new(
            item,
            if cursor {
                CursorCaptureSettings::WithCursor
            } else {
                CursorCaptureSettings::WithoutCursor
            },
            DrawBorderSettings::WithoutBorder,
            secondary,
            interval.map_or(
                MinimumUpdateIntervalSettings::Default,
                MinimumUpdateIntervalSettings::Custom,
            ),
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            (rect, margins, latest.clone()),
        );
        Ok((
            Grabbing(Some(
                Grab::start_free_threaded(capture).map_err(crate::text)?,
            )),
            latest,
        ))
    }
}

impl GraphicsCaptureApiHandler for Grab {
    type Flags = (Rect, bool, Latest);
    type Error = Error;

    fn new(context: Context<Self::Flags>) -> Result<Self, Error> {
        let (rect, margins, latest) = context.flags;
        Ok(Grab {
            rect,
            latest,
            margins,
            scratch: Vec::new(),
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _: InternalCaptureControl,
    ) -> Result<(), Error> {
        let (left, top, mut right, mut bottom) = self.rect;
        let size = (right - left, bottom - top);
        if self.margins {
            (right, bottom) = (right.min(frame.width()), bottom.min(frame.height()));
        }
        if right > frame.width() || bottom > frame.height() {
            self.latest.lock().unwrap().2 = None;
            return Ok(()); // the screen changed size: keep the last frame
        }
        #[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
        let at = None;
        // Windows can date a picture from the moment the screen will show it, a few milliseconds from now.
        #[cfg(any(test, all(debug_assertions, feature = "studio")))]
        let at = (frame.timestamp().ok().zip(date())).map(|(time, now)| time.Duration.min(now));
        let buffer = frame.buffer_crop(left, top, right, bottom)?;
        let rows = buffer.as_nopadding_buffer(&mut self.scratch);
        let mut latest = self.latest.lock().unwrap();
        place(rows, (right - left, bottom - top), size, &mut latest.1);
        latest.0 += 1;
        latest.2 = at;
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Error> {
        self.latest.lock().unwrap().2 = None;
        Ok(())
    }
}

/// Now, on the clock of the pictures and the sound.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn date() -> Option<i64> {
    let (mut counter, mut rate) = (0, 0);
    // SAFETY: both output pointers are writable local i64s.
    unsafe {
        QueryPerformanceCounter(&mut counter).ok()?;
        QueryPerformanceFrequency(&mut rate).ok()?;
    }
    (rate > 0).then(|| (i128::from(counter) * i128::from(SECOND) / i128::from(rate)) as i64)
}

/// BGRA rows of `got` pixels at the top left corner of a picture of `size`, never smaller. The rest is black.
fn place(rows: &[u8], got: (u32, u32), size: (u32, u32), into: &mut Vec<u8>) {
    into.clear();
    if got == size {
        return into.extend_from_slice(rows);
    }
    into.resize(size.0 as usize * size.1 as usize * 4, 0);
    let (from, to) = (got.0 as usize * 4, size.0 as usize * 4);
    for (row, out) in rows.chunks_exact(from).zip(into.chunks_exact_mut(to)) {
        out[..from].copy_from_slice(row);
    }
}

/// Recorded time, pauses left out, in 100 ns units.
struct Clock {
    started: Instant,
    paused_for: Duration,
    paused_at: Option<Instant>,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            started: Instant::now(),
            paused_for: Duration::ZERO,
            paused_at: None,
        }
    }

    fn active(&self) -> i64 {
        self.active_at(Instant::now())
    }

    fn active_at(&self, now: Instant) -> i64 {
        let end = self.paused_at.unwrap_or(now);
        let active = end
            .duration_since(self.started)
            .saturating_sub(self.paused_for);
        (active.as_nanos() / 100) as i64
    }

    /// Pauses, or resumes.
    fn toggle_at(&mut self, now: Instant) {
        match self.paused_at.take() {
            Some(at) => self.paused_for += now.duration_since(at),
            None => self.paused_at = Some(now),
        }
    }
}

fn inputs(mic: bool, system: bool, settings: &Settings) -> Vec<Input> {
    let mic = mic.then(|| Input::Mic(settings.rec_mic_device.clone()));
    mic.into_iter()
        .chain(system.then_some(Input::System))
        .collect()
}

/// The sound of one source waiting to be written, interleaved stereo.
struct Pending {
    source: Source,
    input: Input,
    samples: Vec<i16>,
}

// Keep the successful opens in writer order. A lost source keeps its
// slot: give() fills the gap with silence without rerouting its neighbour.
fn open_sources(
    inputs: Vec<Input>,
    mut start: impl FnMut(Input) -> Result<Source, String>,
    mut missing: impl FnMut(&Input, String) -> Result<(), String>,
) -> Result<Vec<Pending>, String> {
    let mut sources = Vec::new();
    for input in inputs {
        match start(input.clone()) {
            Ok(source) => sources.push(Pending {
                source,
                input,
                samples: Vec::new(),
            }),
            Err(error) => missing(&input, error)?,
        }
    }
    Ok(sources)
}

fn poll_sources(sources: &mut [Pending], paused: bool, mut lost: impl FnMut(&Input)) {
    for pending in sources {
        if pending.source.lost() {
            lost(&pending.input);
        }
        let taken = pending.source.take();
        if !paused {
            pending.samples.extend(taken);
        }
    }
}

fn track_layout(count: usize, separate: bool, channels: u32) -> Vec<u32> {
    vec![channels; if separate { count } else { count.min(1) }]
}

/// Exactly `frames` frames of `samples`: what came, then silence if the source gave less (the PC's sound
/// gives nothing while nothing plays). A source far ahead loses its oldest samples, to stay in sync.
fn give(samples: &mut Vec<i16>, frames: usize) -> Vec<i16> {
    let wanted = frames * CHANNELS;
    let ahead = samples
        .len()
        .saturating_sub(wanted + RATE as usize * CHANNELS / 2);
    samples.drain(..ahead);
    let taken = wanted.min(samples.len());
    let mut out: Vec<i16> = samples.drain(..taken).collect();
    out.resize(wanted, 0);
    out
}

/// Mixes stereo tracks into one, in mono if `channels` is 1.
fn mix(tracks: &[Vec<i16>], channels: u32) -> Vec<i16> {
    let length = tracks.iter().map(Vec::len).max().unwrap_or(0);
    let mixed: Vec<i16> = (0..length)
        .map(|index| {
            tracks
                .iter()
                .map(|track| track.get(index).copied().unwrap_or(0) as i32)
                .sum::<i32>()
        })
        .map(|sum| sum.clamp(i16::MIN as i32, i16::MAX as i32) as i16)
        .collect();
    match channels {
        1 => mixed
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[left, right]| ((*left as i32 + *right as i32) / 2) as i16)
            .collect(),
        _ => mixed,
    }
}

/// How far the sound is written behind the picture, so that late packets still land in time.
const SOUND_LAG: i64 = SECOND / 5;

/// Records until stopped or abandoned, again from zero on each restart, then makes and delivers the file.
fn record(
    app: &AppHandle,
    request: Request,
    mic: bool,
    settings: &Settings,
) -> Result<Outcome, String> {
    let folder = work_folder(app)?;
    fs::create_dir_all(&folder).map_err(crate::text)?;
    let (left, top, _, _) = request.rect;
    // An agent's file is named by its id: its name uses up none of the user's counter.
    let name = match request.agent {
        Some(_) => crate::output::name_for(settings, surfaces::source()),
        None => thumbs::next_name(app, surfaces::source()),
    };
    let meta = Meta {
        name,
        gif: request.gif,
        agent: request.agent.is_some(),
        app: surfaces::source().0,
    };
    // Orders are taken from here: one given while the recording started was kept, and an abandon ends it now.
    let (controls, orders) = mpsc::channel();
    let abandon = match LIVE.lock().unwrap().as_mut() {
        Some(live) => {
            live.controls = Some(controls);
            live.state.recording = true;
            live.abandon
        }
        None => false,
    };
    // Agents turned off while this one was starting, before `revoke` could see it: it never records.
    if abandon || request.agent.is_some() && !settings::get(app).agents {
        return Ok(Outcome::ended("abandoned"));
    }
    // Clicks and keys are noted from here to the end, takes and pauses included.
    let screen = crate::capture::monitor_rect(request.monitor)?;
    let mut marks = Marks::start(
        settings,
        (screen.left + left as i32, screen.top + top as i32),
        request.scale,
    );

    // The screen stays awake while recording.
    // SAFETY: flags only, for this thread; reset to ES_CONTINUOUS when the recording ends below.
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
    let outcome = loop {
        let id = crate::history::now_id();
        let work = folder.join(format!("{id}.mp4"));
        let note = work.with_extension("json");
        fs::write(&note, serde_json::to_vec(&meta).map_err(crate::text)?).map_err(crate::text)?;
        let ended = take(app, &request, mic, settings, &work, &orders, &mut marks);
        match ended {
            Ok(order @ (Action::Restart | Action::Abandon)) => {
                abandon_take(&work);
                if matches!(order, Action::Abandon) {
                    break Ok(None);
                }
            }
            Ok(order) => break Ok(Some((work, order))),
            Err(error) => {
                // An agent's take is no recording of the user's: without its note, the next launch would offer it.
                if meta.agent {
                    abandon_take(&work);
                } else {
                    let _ = fs::remove_file(&note);
                }
                break Err(error);
            }
        }
    };
    // The hooks go now, not after the GIF's conversion.
    drop(marks);
    // What this thread held until now: the proof the screen stayed awake (`powercfg /requests` needs an administrator).
    // SAFETY: flags only: clears what this thread asked for above.
    let held = unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    crate::commands::trace(format_args!("record awake held {:#x}", held.0));
    let Some((work, order)) = outcome? else {
        return Ok(Outcome::ended("abandoned"));
    };
    set_state(app, |state| {
        (state.recording, state.converting) = (false, true)
    });
    surfaces::undim(app);
    let Some((path, duration)) = finish(app, &work, &meta, settings)? else {
        return Ok(Outcome::ended("abandoned"));
    };
    Ok(Outcome {
        path: Some(path),
        duration_ms: Some(duration),
        ..Outcome::ended(match order {
            Action::Limit => "max_reached",
            _ => "stopped",
        })
    })
}

/// One take, from zero, until an order other than pause ends it. Returns that order.
fn take(
    app: &AppHandle,
    request: &Request,
    mic: bool,
    settings: &Settings,
    work: &Path,
    orders: &mpsc::Receiver<Action>,
    marks: &mut Option<Marks>,
) -> Result<Action, String> {
    let (left, top, right, bottom) = request.rect;
    // H.264 wants even sides: the area loses its last odd row or column.
    let source = ((right - left) & !1, (bottom - top) & !1);
    let rect = (left, top, left + source.0, top + source.1);
    let size = output_size(source, request.scale, settings);
    let fps = settings.video_fps as u32;
    let open = || {
        Grab::open(
            request.monitor,
            rect,
            settings.rec_cursor,
            Some(Duration::from_millis(1000 / fps as u64)),
        )
    };
    let (grabbing, mut latest) = open()?;
    let mut grabbing = Some(grabbing);

    let channels = if settings.audio_mono { 1 } else { 2 };
    let mut sources = open_sources(
        inputs(mic, request.system && !request.gif, settings),
        Source::start,
        |input, error| {
            match input {
                Input::Mic(_) => eprintln!("microphone: {error}"),
                _ => eprintln!("PC sound: {error}"),
            }
            Ok(())
        },
    )?;
    let separate = settings.audio_separate && sources.len() == 2;
    let tracks = track_layout(sources.len(), separate, channels);
    let mut writer = Writer::create(work, source, size, fps, &tracks, media::SCREEN_BPP)?;

    // Time starts with the first frame.
    let _ = first_frame(&latest);
    for pending in &mut sources {
        pending.source.take();
    }
    let interval = SECOND / fps as i64;
    let mut clock = Clock::new();
    let (mut next, mut seen, mut frame, mut marked) = (0i64, 0u64, Vec::new(), Vec::new());
    let mut sound_written = 0i64; // in frames of audio
    let mut told = Instant::now();
    set_state(app, |state| (state.paused, state.elapsed_ms) = (false, 0));
    let order = loop {
        // Paused, the clock stands still: a frame already due would keep the wait at zero and spin the loop, so it
        // wakes every 50 ms, enough to drop what the sources hear meanwhile.
        let wait = match clock.paused_at {
            Some(_) => SECOND / 20,
            None => (next * interval - clock.active()).clamp(0, SECOND / 20),
        };
        match orders.recv_timeout(Duration::from_nanos(wait as u64 * 100)) {
            Ok(Action::Pause) => {
                clock.toggle_at(Instant::now());
                let paused = clock.paused_at.is_some();
                // Paused, the screen is not grabbed at all: its frames would only be copied for nothing. Resumed, a
                // new grab gives a fresh frame, and the one from before the pause is never written again.
                if paused {
                    grabbing = None;
                } else {
                    // A screen that cannot be grabbed again (unplugged during the pause) keeps its last frame, as a
                    // grab that stops sending did before: the recording goes on rather than fail.
                    match open() {
                        Ok((again, fresh)) => {
                            (grabbing, latest, seen) = (Some(again), fresh, 0);
                            frame.clear();
                        }
                        Err(error) => eprintln!("record resume: {error}"),
                    }
                    if let Some(marks) = marks.as_ref() {
                        marks.clear();
                    }
                }
                set_state(app, |state| state.paused = paused);
            }
            Ok(order) => break order,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break Action::Stop,
        }
        let now = clock.active();
        if request
            .agent
            .is_some_and(|max| now >= i64::from(max) * SECOND)
        {
            break Action::Limit;
        }
        if told.elapsed() >= Duration::from_millis(250) {
            told = Instant::now();
            set_state(app, |state| state.elapsed_ms = (now / 10_000) as u64);
        }
        poll_sources(&mut sources, clock.paused_at.is_some(), |input| {
            if matches!(input, Input::Mic(_)) {
                surfaces::toast(app, "micStopped");
            }
        });
        if clock.paused_at.is_some() {
            continue;
        }
        if now >= next * interval {
            {
                // Swapped, not copied: the capture thread waits on this lock, and gets the old buffer to refill.
                let mut latest = latest.lock().unwrap();
                if latest.0 != seen {
                    seen = latest.0;
                    std::mem::swap(&mut frame, &mut latest.1);
                }
            }
            if !frame.is_empty() {
                let drawn = marks
                    .as_mut()
                    .is_some_and(|marks| marks.draw(&frame, &mut marked, source, Instant::now()));
                writer.video(if drawn { &marked } else { &frame }, next * interval)?;
            }
            // Behind by more than a frame: skip to now rather than catch up.
            next = (next + 1).max(now / interval);
        }
        sound_written = write_sound(
            &mut writer,
            &mut sources,
            separate,
            channels,
            sound_written,
            now - SOUND_LAG,
        )?;
    };
    drop(grabbing);
    if matches!(order, Action::Stop | Action::Limit) {
        write_sound(
            &mut writer,
            &mut sources,
            separate,
            channels,
            sound_written,
            clock.active(),
        )?;
    }
    drop(sources);
    writer.finish()?;
    Ok(order)
}

/// Writes the sound up to `until` (100 ns units); returns how many frames of sound are written now.
fn write_sound(
    writer: &mut Writer,
    sources: &mut [Pending],
    separate: bool,
    channels: u32,
    written: i64,
    until: i64,
) -> Result<i64, String> {
    let target = until.max(0) * RATE as i64 / SECOND;
    let frames = (target - written).max(0) as usize;
    if sources.is_empty() || frames < RATE as usize / 100 {
        return Ok(written);
    }
    let at = written * SECOND / RATE as i64;
    let given: Vec<Vec<i16>> = sources
        .iter_mut()
        .map(|pending| give(&mut pending.samples, frames))
        .collect();
    if separate {
        for (track, samples) in given.iter().enumerate() {
            writer.audio(track, &mix(std::slice::from_ref(samples), channels), at)?;
        }
    } else {
        writer.audio(0, &mix(&given, channels), at)?;
    }
    Ok(written + frames as i64)
}

/// Makes the file of a recording written at `work`: a plain MP4, or a GIF (with the MP4 kept beside it if
/// the settings say so), then hands it to the stack of thumbnails and to the history. An agent's goes to its folder
/// and to the history, marked, nowhere else, unless it was abandoned while it was being made: then `None`, and its
/// file is gone. Returns the file and its duration in ms.
fn finish(
    app: &AppHandle,
    work: &Path,
    meta: &Meta,
    settings: &Settings,
) -> Result<Option<(PathBuf, u64)>, String> {
    let agent = meta.agent;
    let started = Instant::now();
    let id = crate::history::now_id();
    let stem = Path::new(&meta.name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("KeenShot")
        .to_string();
    // An agent's file is named by its id, as its captures are.
    let (folder, file_stem) = match agent {
        true => (crate::agent::folder(app)?, id.to_string()),
        false => (thumbs::temp().join(format!("rec-{id}")), stem.clone()),
    };
    fs::create_dir_all(&folder).map_err(crate::text)?;
    let mp4 = folder.join(format!("{file_stem}.mp4"));
    // The recording is the MP4 already, complete, or readable up to the crash that cut it short. It leaves the
    // work folder only once it is read: one that fails stays there, offered for recovery at the next launch.
    let (poster, duration) = media::probe(work)?;
    let gif = meta.gif.then(|| folder.join(format!("{file_stem}.gif")));
    if let Some(gif) = &gif {
        let options = GifOptions {
            fps: settings.gif_fps as u32,
            width: settings.gif_width as u32,
            optimize: settings.gif_optimize,
            quality: settings.gif_quality,
        };
        media::gif(work, gif, options)?;
    }
    crate::retouch::move_file(work, &mp4)?;
    let file = gif.unwrap_or_else(|| mp4.clone());
    crate::commands::trace(format_args!(
        "record finish {} {}x{} {duration} ms in {:.1} s",
        file.display(),
        poster.width(),
        poster.height(),
        started.elapsed().as_secs_f64()
    ));
    if agent {
        // An agent's GIF keeps no MP4 beside it: no thumbnail holds it.
        if file != mp4 {
            let _ = fs::remove_file(&mp4);
        }
        if abandoned() {
            let _ = fs::remove_file(&file);
            let _ = fs::remove_file(work.with_extension("json"));
            return Ok(None);
        }
    } else {
        let raw = raw_for_thumb(mp4, meta.gif, settings.gif_keep_mp4);
        thumbs::add_recording(app, file.clone(), raw, poster, duration, true);
    }
    let extension = if meta.gif { "gif" } else { "mp4" };
    let name = format!("{stem}.{extension}");
    crate::history::record_file(app, file.clone(), name, duration, agent, meta.app.clone());
    let _ = fs::remove_file(work.with_extension("json"));
    Ok(Some((file, duration)))
}

fn raw_for_thumb(mp4: PathBuf, gif: bool, keep: bool) -> Option<PathBuf> {
    if gif && !keep {
        if let Err(error) = fs::remove_file(&mp4) {
            eprintln!("discard {}: {error}", mp4.display());
        }
    }
    (gif && keep).then_some(mp4)
}

/// Keep both provenance and the discard decision until deletion succeeds.
fn abandon_take(work: &Path) {
    let marker = work.with_extension("discard");
    if let Err(error) = fs::remove_file(work) {
        if error.kind() != std::io::ErrorKind::NotFound {
            if let Err(mark) = fs::File::create_new(marker) {
                if mark.kind() != std::io::ErrorKind::AlreadyExists {
                    eprintln!("discard {}: {error}, marker: {mark}", work.display());
                }
            }
            return;
        }
    }
    let _ = fs::remove_file(work.with_extension("json"));
    let _ = fs::remove_file(marker);
}

/// The note written next to a recording, if it can be read.
fn meta_of(work: &Path) -> Option<Meta> {
    let bytes = fs::read(work.with_extension("json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Leftovers, oldest first: recoverable recordings, then agents' and discarded takes.
fn leftovers(app: &AppHandle) -> (Vec<PathBuf>, Vec<PathBuf>) {
    work_folder(app)
        .map(|folder| leftovers_in(&folder))
        .unwrap_or_default()
}

fn leftovers_in(folder: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut found: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "mp4"))
        .collect();
    found.sort();
    found.into_iter().partition(|work| {
        !work.with_extension("discard").exists() && !meta_of(work).is_some_and(|meta| meta.agent)
    })
}

/// Puts an interrupted recording in the recycle bin, its note deleted.
fn discard(work: &Path) -> Result<(), String> {
    shell::recycle(work)?;
    let _ = fs::remove_file(work.with_extension("json"));
    Ok(())
}

/// At launch: a recording that a crash interrupted is offered for recovery. An agent's is deleted unasked, not put
/// in the recycle bin: it is no recording of the user's, and no agent's file outlives the history.
pub fn init(app: &AppHandle) {
    #[cfg(all(not(test), debug_assertions, feature = "studio"))]
    {
        project::live::retry_removals(app);
        project::live::recover_desktop(app);
    }
    let (mine, discarded) = leftovers(app);
    for work in discarded {
        abandon_take(&work);
    }
    if !mine.is_empty() {
        surfaces::toast(app, "recovery");
    }
}

/// Recovers the interrupted recordings (`keep`), or puts them in the recycle bin. One that fails does not
/// stop the others; the first error is returned once all were tried.
pub fn recover(app: &AppHandle, keep: bool) -> Result<(), String> {
    // The recording in progress writes to the same folder: its file is no leftover. The interrupted ones are
    // offered again at the next launch.
    if busy() {
        return Err("a recording is in progress".into());
    }
    let settings = settings::get(app);
    let mut failed = Ok(());
    for work in leftovers(app).0 {
        let meta = meta_of(&work).unwrap_or_else(|| Meta {
            name: thumbs::next_name(app, Default::default()),
            gif: false,
            agent: false,
            app: String::new(),
        });
        let done = match keep {
            true => finish(app, &work, &meta, &settings).map(drop),
            false => discard(&work),
        };
        if let Err(error) = done {
            eprintln!("recover {}: {error}", work.display());
            failed = failed.and(Err(error));
        }
    }
    failed
}

/// The microphone heard by the capture bar in Video mode, for its level.
static METER: Mutex<Option<Source>> = Mutex::new(None);

/// Starts listening to a microphone (`None`: the default one) for the panel's level, or stops (`on` false).
pub fn meter(on: bool, device: Option<String>) -> Result<(), String> {
    let source = match on {
        true => Some(Source::start(Input::Mic(device))?),
        false => None,
    };
    *METER.lock().unwrap() = source;
    Ok(())
}

/// The loudest sound the panel's microphone heard since the last call, 0 to 1. Its samples are thrown
/// away, or they would pile up for as long as the panel listens.
pub fn level() -> f32 {
    METER.lock().unwrap().as_ref().map_or(0.0, |source| {
        source.take();
        source.level()
    })
}

#[cfg(test)]
mod tests {
    /// A window that shrank leaves none of its older, larger picture in the margins.
    #[test]
    fn margins_of_a_smaller_window_are_black() {
        let mut film = vec![9; 7];
        super::place(&[5; 4 * 3 * 4], (4, 3), (4, 3), &mut film);
        assert_eq!(film, [5; 48]);
        super::place(&[7; 2 * 2 * 4], (2, 2), (4, 3), &mut film);
        let row = [[7; 8], [0; 8]].concat();
        assert_eq!(film, [row.clone(), row, vec![0; 16]].concat());
    }

    #[test]
    fn explicit_delay_replaces_the_default_countdown() {
        let mut settings = crate::settings::Settings::default();
        assert_eq!(super::countdown(0, &settings), 0);
        settings.rec_countdown = true;
        assert_eq!(super::countdown(0, &settings), 3);
        assert_eq!(super::countdown(5, &settings), 5);
    }
    #[test]
    fn quick_screen_retains_manual_switches_and_excludes_project_actions() {
        for gif in [false, true] {
            for mic in [false, true] {
                let quick = super::Settings {
                    rec_gif: gif,
                    rec_mic: mic,
                    rec_system: !mic,
                    rec_keys: true,
                    ..Default::default()
                };
                let request = super::quick_screen(&quick, 123, 1.5, (0, 0, 640, 360));
                assert_eq!((request.gif, request.mic, request.system), (gif, mic, !mic));
                assert!(request.agent.is_none() && request.delay == 0);
            }
        }
        for command in ["erase", "gestures_off", "limit"] {
            assert!(serde_json::from_value::<super::Action>(serde_json::json!(command)).is_err());
        }
    }
    use super::*;

    #[test]
    fn project_recording_needs_pixels_and_a_valid_capture_date() {
        let latest = Latest::default();
        assert!(capture_frame(&latest, 4, 9, None).is_none());
        *latest.lock().unwrap() = (1, vec![1; 4], Some(10));
        assert!(capture_frame(&latest, 4, 9, None).is_none());
        assert!(capture_frame(&latest, 8, 10, None).is_none());
        assert_eq!(
            capture_frame(&latest, 4, 11, None),
            Some((1, 10, Some(vec![1; 4])))
        );
        assert_eq!(
            capture_frame(&latest, 4, 11, Some((1, 10))),
            Some((1, 10, None))
        );
        latest.lock().unwrap().2 = Some(11);
        assert_eq!(
            capture_frame(&latest, 4, 11, Some((1, 10))),
            Some((1, 11, Some(vec![1; 4])))
        );
        latest.lock().unwrap().2 = None;
        assert!(capture_frame(&latest, 4, 12, None).is_none());
        assert_eq!(take_new(&latest, 0), Some((1, vec![1; 4])));
    }

    #[test]
    fn quick_tracks_still_honor_the_mix_setting() {
        let mut settings = Settings::default();
        assert_eq!(track_layout(2, settings.audio_separate, 2), [2]);
        settings.audio_separate = true;
        assert_eq!(track_layout(2, settings.audio_separate, 1), [1, 1]);
        for separate in [false, true] {
            assert_eq!(track_layout(1, separate, 2), [2]);
            assert!(track_layout(0, separate, 2).is_empty());
        }
    }

    #[test]
    fn video_trial_clock_spans_pauses_and_long_captures() {
        for seconds in [1800, 7202] {
            let mut clock = Clock::new();
            let started = clock.started;
            let mut paused = 0;
            // Skip directly to the markers, including both sides of each hour.
            for second in [1, 900, 1799, 1800, 3599, 3600, 7199, 7200, 7201, 7202] {
                if second > seconds {
                    break;
                }
                let now = started + Duration::from_secs(second + paused);
                let at = clock.active_at(now);
                assert_eq!(at, second as i64 * 10_000_000);
                if seconds == 1800 && matches!(second, 1 | 900) {
                    clock.toggle_at(now);
                    let resume = now + Duration::from_secs(3);
                    assert_eq!(clock.active_at(resume), at);
                    clock.toggle_at(resume);
                    paused += 3;
                    assert_eq!(clock.active_at(resume + Duration::from_nanos(100)), at + 1);
                }
            }
        }
    }

    #[test]
    fn files_locked_abandoned_takes_skip_recovery_until_removed() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("discard-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mine = dir.join("3.mp4");
        fs::write(&mine, b"recover").unwrap();
        for agent in [true, false] {
            let work = dir.join(if agent { "1.mp4" } else { "2.mp4" });
            let note = work.with_extension("json");
            fs::write(&work, b"discard").unwrap();
            fs::write(
                &note,
                format!(r#"{{"name":"take","gif":false,"agent":{agent}}}"#),
            )
            .unwrap();
            let held = fs::File::options()
                .read(true)
                .share_mode(0)
                .open(&work)
                .unwrap();
            abandon_take(&work);
            assert_eq!(leftovers_in(&dir), (vec![mine.clone()], vec![work.clone()]));
            assert_eq!(meta_of(&work).unwrap().agent, agent);
            drop(held);
            abandon_take(&work);
            assert!(!work.exists() && !note.exists());
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn files_only_requested_raw_video_survives_gif_delivery() {
        let mp4 = std::env::temp_dir().join(format!("raw-{}.mp4", std::process::id()));
        fs::File::create_new(&mp4).unwrap();
        assert_eq!(raw_for_thumb(mp4.clone(), false, false), None);
        assert!(mp4.is_file());
        assert_eq!(raw_for_thumb(mp4.clone(), true, true), Some(mp4.clone()));
        assert!(mp4.is_file());
        assert_eq!(raw_for_thumb(mp4.clone(), true, false), None);
        assert!(!mp4.exists(), "unwanted raw MP4 still present");
    }

    #[test]
    fn the_output_size_follows_the_settings() {
        let mut settings = Settings::default();
        assert_eq!(output_size((3840, 2160), 1.5, &settings), (3840, 2160));
        assert_eq!(
            output_size((801, 601), 1.0, &settings),
            (800, 600),
            "even sides"
        );
        settings.video_max = VideoMax::P1080;
        assert_eq!(output_size((3840, 2160), 1.5, &settings), (1920, 1080));
        assert_eq!(
            output_size((1000, 2000), 1.0, &settings),
            (960, 1920),
            "a tall area fits 1080 by 1920"
        );
        settings.video_max = VideoMax::Origin;
        settings.video_downscale = true;
        assert_eq!(output_size((1200, 900), 1.5, &settings), (800, 600));
    }

    #[test]
    fn the_microphone_warning_says_missing_muted_or_nothing() {
        let microphone = |id: &str, muted| audio::Microphone {
            id: id.into(),
            name: id.into(),
            muted,
        };
        let all = [microphone("on", false), microphone("off", true)];
        assert_eq!(mic_warning(&all, Some("on")), None);
        assert_eq!(mic_warning(&all, Some("off")), Some("micMuted"));
        assert_eq!(mic_warning(&all, Some("gone")), Some("micMissing"));
        assert_eq!(
            mic_warning(&all, None),
            Some("micMissing"),
            "no default microphone"
        );
        assert_eq!(mic_warning(&[], None), Some("micMissing"));
    }

    #[test]
    fn sound_is_mixed_padded_and_kept_in_sync() {
        assert_eq!(mix(&[vec![1000, -1000], vec![500, 500]], 2), [1500, -500]);
        assert_eq!(
            mix(&[vec![30000, 30000], vec![30000, 30000]], 2),
            [i16::MAX, i16::MAX],
            "no wrap around"
        );
        assert_eq!(mix(&[vec![100, 300, 10, 20]], 1), [200, 15]);

        let mut short = vec![1, 2];
        assert_eq!(give(&mut short, 2), [1, 2, 0, 0], "silence after what came");
        let mut on_time = vec![1, 2, 3, 4, 5, 6];
        assert_eq!(give(&mut on_time, 2), [1, 2, 3, 4]);
        assert_eq!(on_time, [5, 6], "the rest waits");
        // Half a second ahead is kept; beyond, the oldest samples go.
        let mut edge = vec![1];
        edge.resize(4 + RATE as usize, 2);
        assert_eq!(
            give(&mut edge, 2),
            [1, 2, 2, 2],
            "nothing dropped at the limit"
        );
        let mut ahead = vec![1; 10];
        ahead.resize(4 + RATE as usize + 10, 2);
        assert_eq!(give(&mut ahead, 2), [2, 2, 2, 2], "the 10 oldest dropped");
        assert_eq!(ahead.len(), RATE as usize);
    }

    #[test]
    fn an_agent_recording_cut_short_is_never_offered_for_recovery() {
        let folder = std::env::temp_dir().join(format!("keenshot-left-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let leave = |stem: &str, note: Option<Vec<u8>>| {
            fs::write(folder.join(format!("{stem}.mp4")), b"").unwrap();
            if let Some(note) = note {
                fs::write(folder.join(format!("{stem}.json")), note).unwrap();
            }
        };
        let meta = |agent| {
            let name = "KeenShot.png".into();
            serde_json::to_vec(&Meta {
                name,
                gif: false,
                agent,
                app: String::new(),
            })
            .unwrap()
        };
        leave("1", Some(br#"{"name":"KeenShot.png","gif":true}"#.to_vec()));
        leave("2", Some(meta(true)));
        leave("3", Some(meta(false)));
        leave("4", None);
        let (mine, agents) = leftovers_in(&folder);
        let paths = |stems: &[&str]| -> Vec<PathBuf> {
            stems
                .iter()
                .map(|stem| folder.join(format!("{stem}.mp4")))
                .collect()
        };
        assert_eq!(agents, paths(&["2"]), "the agent's is discarded");
        assert_eq!(
            mine,
            paths(&["1", "3", "4"]),
            "a note without the mark, or no note, is the user's"
        );
        fs::remove_dir_all(folder).unwrap();
    }
}
