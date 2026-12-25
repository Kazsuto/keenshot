//! The WebView schedules protected audio. A single render thread per document
//! uses the same cached portions and an absolute Windows performance counter.
use super::*;
use crate::retouch::studio::{
    decoder::Decoder,
    native::{Device, Surface},
};
use playback::Listen;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::time::Duration;
use tauri::ipc::Channel;
use windows::core::w;
use windows::Win32::{
    Foundation::{HWND, RECT},
    System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    UI::WindowsAndMessaging::*,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Order {
    Arm {
        rect: [i32; 4],
        listen: Listen,
        running: bool,
    },
    Clip {
        start: i64,
        end: i64,
        repeat: bool,
        last: bool,
    },
    Start(i64),
    Clock,
    Stop,
}

#[derive(Default)]
pub(super) struct Screen {
    pub(super) blocked: AtomicBool,
    state: Mutex<State>,
    render: Mutex<Option<Device>>,
    pub(super) fps: AtomicU32,
}

pub(super) struct Suspension(Arc<Screen>);

impl Drop for Suspension {
    fn drop(&mut self) {
        self.0.blocked.store(false, Ordering::SeqCst);
    }
}

// Document operations are serialized. Retire the playback identity before
// dispatching the hide so even a queued reveal cannot outlive this barrier.
pub(super) fn suspend(window: &WebviewWindow) -> Result<Suspension, String> {
    let guard = with_session(window.label(), |s| {
        s.screen.blocked.store(true, Ordering::SeqCst);
        s.playback = Arc::default();
        Suspension(s.screen.clone())
    })?;
    let screen = guard.0.clone();
    let owner = window.clone();
    let (send, recv) = sync_channel(1);
    window
        .run_on_main_thread(move || {
            let result = screen
                .state
                .lock()
                .map_err(text)
                .and_then(|mut state| state.hide(&owner));
            let _ = send.send(result);
        })
        .map_err(text)?;
    recv.recv().map_err(text)??;
    Ok(guard)
}

impl Screen {
    pub(super) fn new(fps: u32) -> Self {
        Self {
            fps: fps.into(),
            ..Self::default()
        }
    }
}

#[derive(Default)]
struct State {
    child: usize,
    id: u64,
    queue: Option<SyncSender<Order>>,
    start: Option<SyncSender<i64>>,
}

impl State {
    fn hide(&mut self, owner: &WebviewWindow) -> Result<(), String> {
        self.queue = None;
        self.start = None;
        if self.child != 0 {
            let child = HWND(self.child as *mut _);
            let parent = owner.hwnd().map_err(text)?;
            // SAFETY: Validate parentage on the owning UI thread before hiding.
            unsafe {
                if !IsChild(parent, child).as_bool() {
                    return Err("missing child".into());
                }
                let _ = ShowWindow(child, SW_HIDE);
                let style = GetWindowLongW(child, GWL_STYLE) as u32;
                if style == 0 || style & WS_VISIBLE.0 != 0 || IsWindowVisible(child).as_bool() {
                    return Err("video still visible".into());
                }
            }
        }
        Ok(())
    }
}

fn counter() -> Result<i64, String> {
    let mut now = 0;
    // SAFETY: One local integer for the counter.
    unsafe {
        QueryPerformanceCounter(&mut now).map_err(text)?;
    }
    Ok(now)
}

fn check_rect(parent: HWND, [x, y, w, h]: [i32; 4]) -> Result<(), String> {
    let mut client = RECT::default();
    // SAFETY: Read the calling window's current client area only.
    unsafe {
        GetClientRect(parent, &mut client).map_err(text)?;
        if IsIconic(parent).as_bool()
            || !IsWindowVisible(parent).as_bool()
            || x < 0
            || y < 0
            || w <= 0
            || h <= 0
            || w > client.right - x
            || h > client.bottom - y
        {
            return Err("invalid film area".into());
        }
    }
    Ok(())
}

pub fn control(
    window: WebviewWindow,
    preview: String,
    id: u64,
    order: Order,
    events: Option<tauri::ipc::JavaScriptChannelId>,
) -> Result<(i64, i64), String> {
    // Hiding is always safe. A failed save can drop the grant the page still
    // holds, and the window must remain closable.
    let grant = (!matches!(order, Order::Stop)).then_some(preview.as_str());
    let session = playback::session(window.label(), grant, id)?;
    let mut hz = 0;
    // SAFETY: A local output, no retained references.
    unsafe {
        QueryPerformanceFrequency(&mut hz).map_err(text)?;
    }
    if matches!(order, Order::Clock) {
        return Ok((counter()?, hz));
    }

    let mut state = session.screen.state.lock().map_err(text)?;
    if id < state.id {
        return Err("expired seek".into());
    }
    match order {
        Order::Stop => {
            session.playback.seek.fetch_max(id + 1, Ordering::SeqCst);
            state.id = id;
            state.hide(&window)?;
        }
        Order::Arm {
            rect,
            listen,
            running,
        } => {
            if state.id == id {
                return Err("duplicate seek".into());
            }
            let events = events.ok_or("missing playback channel")?;
            let parent = window.hwnd().map_err(text)?;
            check_rect(parent, rect)?;
            if listen
                .solo
                .is_some_and(|id| !session.project.audio.iter().any(|a| a.stream == id))
            {
                return Err("invalid seek".into());
            }
            if session.playback.seek.fetch_max(id, Ordering::SeqCst) > id {
                return Err("invalid seek".into());
            }
            state.id = id;
            state.hide(&window)?;
            let events = events.channel_on(window.as_ref().clone());
            let [x, y, width, height] = rect;
            // SAFETY: Created on the parent's window thread. Windows destroys
            // this disabled child with its parent. It stays hidden until black.
            unsafe {
                if state.child == 0 {
                    let child = CreateWindowExW(
                        WS_EX_NOACTIVATE,
                        w!("STATIC"),
                        None,
                        WS_CHILD | WS_DISABLED,
                        x,
                        y,
                        width,
                        height,
                        Some(parent),
                        None,
                        None,
                        None,
                    )
                    .map_err(text)?;
                    state.child = child.0 as usize;
                }
                SetWindowPos(
                    HWND(state.child as *mut _),
                    Some(HWND_TOP),
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE,
                )
                .map_err(text)?;
            }
            let (tx, rx) = sync_channel(3);
            state.queue = Some(tx);
            let (start_tx, start) = sync_channel(1);
            state.start = Some(start_tx);
            let run = Run {
                window,
                id,
                rect,
                hz,
                listen,
                running,
                events,

                child: state.child,
                screen: session.screen.clone(),
                playback: session.playback,
            };
            drop(state);
            tauri::async_runtime::spawn_blocking(move || {
                let result = run.play(rx, start);
                if let Err(e) = result {
                    run.fail(e);
                }
            });
        }
        Order::Start(time) if id == state.id => {
            state
                .start
                .take()
                .ok_or("no clock")?
                .try_send(time)
                .map_err(text)?;
        }
        _ => {
            if id != state.id {
                return Err("expired seek".into());
            }
            state
                .queue
                .as_ref()
                .ok_or("no playback")?
                .try_send(order)
                .map_err(text)?;
        }
    }
    Ok((counter()?, hz))
}

struct Run {
    window: WebviewWindow,
    id: u64,
    rect: [i32; 4],
    hz: i64,
    listen: Listen,
    running: bool,
    events: Channel<String>,

    child: usize,
    screen: Arc<Screen>,
    playback: Arc<playback::Playback>,
}

struct Picture {
    ticks: i64,
    pixels: Arc<Vec<u8>>,
}

enum Delivery {
    Image(Picture),
    End(i64),
}

/// Seconds without a single picture handed to Windows before playback stops.
/// Twice the longest gap a film can ask for, a one-second loop of one image.
const STALL: i64 = 2;
/// For the page to prepare the next portion. Leaving or seeking ends that wait at once.
const PREPARE: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq)]
enum Pace {
    Show,
    Skip,
    Stop,
}

/// The origin never moves, so a skipped picture leaves the next one on time.
fn pace(now: i64, due: i64, period: i64, limit: i64) -> Pace {
    if now <= due + period {
        Pace::Show
    } else if now <= limit {
        Pace::Skip
    } else {
        Pace::Stop
    }
}

/// Whether a decoded picture still belongs to its clip of `span` ticks. The MP4
/// time scale rounds dates: a picture next to an edge can repeat the previous
/// date, or land on the end, where the next clip already shows it.
fn follows(next: i64, previous: i64, span: i64) -> Result<bool, String> {
    if next < previous {
        return Err("invalid picture date".into());
    }
    Ok(next < span)
}

impl Run {
    fn fail(&self, error: String) {
        if !self.current() {
            return;
        }
        eprintln!("video presentation: {error}");
        // Retire queued reveals even if the page never receives the failure.
        self.playback.seek.fetch_max(self.id + 1, Ordering::SeqCst);
        let window = self.window.clone();
        let screen = self.screen.clone();
        let id = self.id;
        // A delayed failure must never hide a newer seek on the same child.
        let hide = self.window.run_on_main_thread(move || {
            let result = screen.state.lock().map_err(text).and_then(|mut state| {
                if state.id == id {
                    state.hide(&window)?;
                }
                Ok(())
            });
            if let Err(e) = result {
                eprintln!("hide failed video: {e}");
            }
        });
        crate::report("dispatch video hide", hide);
        crate::report("stop video audio", self.events.send("failed".into()));
    }

    fn current(&self) -> bool {
        self.playback.seek.load(Ordering::SeqCst) == self.id
            && with_session(self.window.label(), |s| {
                Arc::ptr_eq(&s.playback, &self.playback)
            })
            .unwrap_or(false)
    }

    fn check(&self) -> Result<(), String> {
        if self.current() {
            Ok(())
        } else {
            Err("expired seek".into())
        }
    }

    fn reveal(&self) -> Result<(), String> {
        let (send, recv) = sync_channel(1);
        let (child, rect, id, label, playback) = (
            self.child,
            self.rect,
            self.id,
            self.window.label().to_owned(),
            self.playback.clone(),
        );
        let parent = self.window.hwnd().map_err(text)?.0 as usize;
        self.window
            .run_on_main_thread(move || {
                let show = || -> Result<(), String> {
                    if playback.seek.load(Ordering::SeqCst) != id
                        || !with_session(&label, |s| Arc::ptr_eq(&playback, &s.playback))?
                    {
                        return Err("expired seek".into());
                    }
                    let parent = HWND(parent as *mut _);
                    check_rect(parent, rect)?;
                    // SAFETY: Revalidate parentage on the owning thread before showing.
                    unsafe {
                        let child = HWND(child as *mut _);
                        if !IsChild(parent, child).as_bool() {
                            return Err("missing child".into());
                        }
                        SetWindowPos(
                            child,
                            Some(HWND_TOP),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE,
                        )
                        .map_err(text)?;
                    }
                    Ok(())
                };
                let _ = send.send(show());
            })
            .map_err(text)?;
        recv.recv_timeout(Duration::from_secs(2)).map_err(text)?
    }

    // The rendezvous has no queue. Once the renderer accepts a picture,
    // decode just its successor, including across clip boundaries.
    fn decode(
        &self,
        rx: Receiver<Order>,
        size: (u32, u32),
        tx: &SyncSender<Result<Delivery, String>>,
    ) -> Result<(), String> {
        let _com = media::init_thread()?;
        let mut elapsed = 0;
        let mut sent = false;
        let mut primed = false;
        let prepare = |order: Order| {
            let Order::Clip {
                start,
                end,
                repeat,
                last,
            } = order
            else {
                return Err(String::from("missing clip"));
            };
            self.check()?;
            let data = self.playback.cached(start..end, self.listen)?;
            let decoder = Decoder::open(&data, size.0, size.1).map_err(text)?;
            decoder.limit_workers().map_err(text)?;
            Ok((start, end, repeat, last, decoder))
        };
        let mut prepared = None;
        loop {
            let (start, end, repeat, last, decoder) = match prepared.take() {
                Some(clip) => clip,
                None => prepare(rx.recv_timeout(PREPARE).map_err(text)?)?,
            };
            self.check()?;
            let mut frame = decoder.decode().map_err(text)?.ok_or("missing picture")?;
            if frame.0 != 0 {
                return Err("missing first picture".into());
            }
            loop {
                self.check()?;
                let (pts, pixels) = frame;
                let pixels = Arc::new(pixels);
                let mut send = |ticks| {
                    // The second picture, even at the same date. The page
                    // waits for it before the start order that frees the first.
                    if sent && !primed {
                        self.events.send("buffered".into()).map_err(text)?;
                        primed = true;
                    }
                    sent = true;
                    tx.send(Ok(Delivery::Image(Picture {
                        ticks,
                        pixels: pixels.clone(),
                    })))
                    .map_err(text)
                };
                send(elapsed + pts)?;
                if !self.running {
                    return Ok(());
                }
                // Open the next reader while this frame is being shown.
                // Do not request its first sample until the last frame
                // has passed through the zero-capacity rendezvous.
                if !last && !repeat && prepared.is_none() {
                    if let Ok(order) = rx.try_recv() {
                        prepared = Some(prepare(order)?);
                    }
                }
                let mut next = decoder.decode().map_err(text)?;
                if let Some((date, _)) = &next {
                    if !follows(*date, pts, end - start)? {
                        next = None;
                    }
                }
                let Some(next) = next else {
                    if repeat && pts == 0 {
                        // Only one image in this loop. Reuse its protected pixels.
                        while self.current() {
                            elapsed += end - start;
                            send(elapsed)?;
                        }
                        return Ok(());
                    }
                    if !repeat {
                        break;
                    }
                    // Keep the protected in-memory decoder alive. Creating
                    // another reader here can take longer than one frame.
                    decoder.rewind().map_err(text)?;
                    frame = decoder.decode().map_err(text)?.ok_or("missing loop")?;
                    if frame.0 != 0 {
                        return Err("missing loop start".into());
                    }
                    elapsed += end - start;
                    continue;
                };
                frame = next;
            }
            elapsed += end - start;
            if last {
                return tx.send(Ok(Delivery::End(elapsed))).map_err(text);
            }
        }
    }

    fn play(&self, rx: Receiver<Order>, start_rx: Receiver<i64>) -> Result<(), String> {
        let mut render = self.screen.render.lock().map_err(text)?;
        self.check()?;
        let _com = media::init_thread()?;
        let ((w, h), (width, height)) = with_session(self.window.label(), |s| {
            (s.project.film(), s.project.preview_size())
        })?;
        // Larger downscales can lose their display plane, and with it regular pacing.
        // Let Media Foundation shrink the already protected frames first.
        let (area_w, area_h) = (f64::from(self.rect[2]), f64::from(self.rect[3]));
        let scale = (area_w / f64::from(w)).min(area_h / f64::from(h));
        let (film_w, film_h) = (f64::from(w) * scale, f64::from(h) * scale);
        let width = width.min(2 * film_w.round() as u32);
        let height = height.min(2 * film_h.round() as u32);
        // The page widens a small film's area with black. Extend the buffer
        // alike, never past that same limit. Under one pixel is only rounding.
        let extend = |image: u32, film: f64, area: f64| {
            if area - film < 1. {
                return image;
            }
            let side = f64::from(image) * (area / film - 1.) / 2.;
            (image + 2 * side.round() as u32).min(2 * area as u32)
        };
        let canvas = (
            extend(width, film_w, area_w),
            extend(height, film_h, area_h),
        );
        let device = match render.take() {
            Some(device) => device,
            None => Device::new().map_err(text)?,
        };
        // Reuse only the device. A fresh chain can never reveal pixels
        // from the previous seek, even across a revision change.
        let result = self.render(&device, (width, height), canvas, rx, start_rx);
        *render = device.release_chain();
        result
    }

    fn render(
        &self,
        device: &Device,
        size: (u32, u32),
        canvas: (u32, u32),
        rx: Receiver<Order>,
        start_rx: Receiver<i64>,
    ) -> Result<(), String> {
        self.check()?;
        let surface =
            Surface::create(device, HWND(self.child as *mut _), size, canvas).map_err(text)?;
        let black = surface.black_target(device).map_err(text)?;
        // Cover both buffers and warm the chain up. Reveal only once this fresh
        // chain holds a black frame. No receipt is needed for that.
        let mut ready = false;
        let mut shown = counter()?;
        for i in 0..9 {
            if !self.slot(&surface, device, &mut ready, shown + STALL * self.hz)? {
                return Err("pictures stopped".into());
            }
            surface.clear_black(&black);
            surface.present().map_err(text)?;
            ready = false;
            shown = counter()?;
            if i == 0 {
                self.reveal()?;
            }
        }
        drop(black);
        std::thread::scope(|scope| {
            let (tx, pictures) = sync_channel(0);
            std::thread::Builder::new()
                .spawn_scoped(scope, move || {
                    if let Err(e) = self.decode(rx, size, &tx) {
                        let _ = tx.send(Err(e));
                    }
                })
                .map_err(text)?;
            if let Err(error) = self.display(pictures, start_rx, device, &surface) {
                // Stop audio before scope joins a potentially stalled decoder.
                self.fail(error);
            }
            Ok(())
        })
    }

    fn display(
        &self,
        pictures: Receiver<Result<Delivery, String>>,
        start: Receiver<i64>,
        device: &Device,
        surface: &Surface,
    ) -> Result<(), String> {
        // A trimmed MP4 can report the inverse of its last partial frame
        // (e.g. 1 ms). Keep the source rate used by the writer.
        let fps = self.screen.fps.load(Ordering::SeqCst);
        if fps == 0 {
            return Err("missing frame rate".into());
        }
        let mut origin = None;
        let mut pending = None;
        let mut ready = false;
        let stall = STALL * self.hz;
        let mut shown = counter()?;
        let deadline = |time: i64, ticks: i64| {
            time + (i128::from(ticks) * i128::from(self.hz) / i128::from(SECOND)) as i64
        };
        loop {
            let delivery = match pending.take() {
                Some(item) => item,
                None => {
                    let left = (shown + stall - counter()?).max(0);
                    pictures
                        .recv_timeout(Duration::from_secs_f64(left as f64 / self.hz as f64))
                        .map_err(|_| "missing picture")?
                }
            }?;
            self.check()?;
            let picture = match delivery {
                Delivery::End(ticks) => {
                    self.wait(deadline(origin.ok_or("missing clock")?, ticks))?;
                    self.events.send("ended".into()).map_err(text)?;
                    return Ok(());
                }
                Delivery::Image(image) => image,
            };
            let period = self.hz / i64::from(fps);
            let time = match origin {
                Some(time) => time,
                None => {
                    // Show the first picture while the audio queue primes. It
                    // remains the first timed picture at the shared origin.
                    if !self.slot(surface, device, &mut ready, shown + stall)? {
                        return Err("pictures stopped".into());
                    }
                    surface.upload(&picture.pixels).map_err(text)?;
                    self.check()?;
                    surface.present().map_err(text)?;
                    ready = false;
                    shown = counter()?;
                    if !self.running {
                        // Hold the authorized image until another seek or Stop.
                        while self.current()
                            && matches!(
                                start.recv_timeout(Duration::from_millis(100)),
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                            )
                        {
                            device.check().map_err(text)?;
                        }
                        return Ok(());
                    }
                    if !self.slot(surface, device, &mut ready, shown + stall)? {
                        return Err("pictures stopped".into());
                    }
                    self.events.send(format!("ready:{fps}")).map_err(text)?;
                    let time = start.recv_timeout(PREPARE).map_err(text)?;
                    let now = counter()?;
                    // The order itself can arrive late. The sound has started
                    // at this origin all the same, so join it.
                    if time.saturating_sub(now).saturating_abs() >= self.hz {
                        return Err("invalid start".into());
                    }
                    shown = time.max(now);
                    origin = Some(time);
                    time
                }
            };
            let due = deadline(time, picture.ticks);
            if self.slot(surface, device, &mut ready, due + period)? {
                surface.upload(&picture.pixels).map_err(text)?;
                drop(picture.pixels);
                // Once the GPU owns this copy, use the wait to accept one
                // picture. This also lets decoding cross full-frame cuts.
                while counter()? < due {
                    self.check()?;
                    if let Ok(item) = pictures.try_recv() {
                        pending = Some(item);
                        break;
                    }
                    std::thread::sleep(Duration::from_micros(300));
                }
                self.wait(due)?;
                self.check()?;
            }
            match pace(counter()?, due, period, shown + stall) {
                Pace::Show => {
                    surface.present().map_err(text)?;
                    ready = false;
                    shown = counter()?;
                }
                // An unused slot stays ours for the next picture.
                Pace::Skip => {}
                Pace::Stop => return Err("pictures stopped".into()),
            }
        }
    }

    /// Wait for DXGI to accept a frame, at most until `until`. False means too
    /// late. A slot already held is kept until something is presented.
    fn slot(
        &self,
        surface: &Surface,
        device: &Device,
        ready: &mut bool,
        until: i64,
    ) -> Result<bool, String> {
        loop {
            self.check()?;
            if counter()? > until {
                return Ok(false);
            }
            if *ready {
                return Ok(true);
            }
            *ready = surface.wait_ready(5).map_err(text)?;
            if !*ready {
                device.check().map_err(text)?;
            }
        }
    }

    fn wait(&self, due: i64) -> Result<(), String> {
        while counter()? < due {
            self.check()?;
            std::thread::sleep(Duration::from_micros(300));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_pictures_are_skipped_until_nothing_has_been_shown_for_too_long() {
        let (period, limit) = (100, 1000);
        assert_eq!(pace(400, 500, period, limit), Pace::Show);
        assert_eq!(pace(600, 500, period, limit), Pace::Show);
        assert_eq!(pace(601, 500, period, limit), Pace::Skip);
        assert_eq!(pace(1000, 500, period, limit), Pace::Skip);
        assert_eq!(pace(1001, 500, period, limit), Pace::Stop);
        // Back on the unmoved clock, or after a legitimately long gap.
        assert_eq!(pace(990, 1000, period, limit), Pace::Show);
        assert_eq!(pace(1500, 1500, period, limit), Pace::Show);
    }

    #[test]
    fn dates_rounded_onto_a_clip_edge_do_not_stop_playback() {
        assert_eq!(follows(0, 0, 2_000_000), Ok(true));
        assert_eq!(follows(333_333, 0, 2_000_000), Ok(true));
        assert_eq!(follows(2_000_000, 1_666_667, 2_000_000), Ok(false));
        assert!(follows(333_332, 333_333, 2_000_000).is_err());
    }
}
