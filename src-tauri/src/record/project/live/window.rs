//! One window to film. Every question goes to Windows, never to the thread that owns the window.
use crate::capture;
use crate::record::{Grab, Grabbing, Latest};
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetWindowThreadProcessId, IsIconic, IsWindowVisible, WindowFromPoint, GA_ROOT,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Seen {
    Shown,
    /// Minimised, hidden, or on another virtual desktop: Windows gives no picture of it.
    Hidden,
    /// Final: a later window with the same handle is another window.
    Closed,
}

#[derive(Clone, Debug)]
pub struct Target {
    window: isize,
    /// The thread and the process that made the window.
    owner: (u32, u32),
    closed: bool,
}

impl Target {
    /// A window of another application that a click can aim at, on screen now.
    pub fn open(window: isize) -> Result<Self, String> {
        if !crate::pick::filmable(window) {
            return Err("this window cannot be recorded".into());
        }
        Self::of(window)
    }

    fn of(window: isize) -> Result<Self, String> {
        let mut target = Target {
            window,
            owner: owner(window),
            closed: false,
        };
        match target.seen() {
            Seen::Shown => Ok(target),
            _ => Err("this window is not on screen".into()),
        }
    }

    pub fn seen(&mut self) -> Seen {
        self.closed |= self.owner.0 == 0 || owner(self.window) != self.owner;
        if self.closed {
            return Seen::Closed;
        }
        let window = HWND(self.window as *mut c_void);
        let mut cloaked = 0u32;
        // SAFETY: a stale handle only makes these calls fail; `cloaked` is the 4 bytes this attribute writes.
        let shown = unsafe {
            let _ = DwmGetWindowAttribute(
                window,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut c_void,
                4,
            );
            IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() && cloaked == 0
        };
        if shown {
            Seen::Shown
        } else {
            Seen::Hidden
        }
    }

    /// The visible frame, which is also the picture Windows gives of the window.
    pub fn size(&self) -> Option<(u32, u32)> {
        let frame = capture::frame_bounds(HWND(self.window as *mut c_void))?;
        Some((
            u32::try_from(frame.right - frame.left).ok()?,
            u32::try_from(frame.bottom - frame.top).ok()?,
        ))
    }

    /// Its corner on the screens.
    pub fn corner(&self) -> Option<(i32, i32)> {
        let frame = capture::frame_bounds(HWND(self.window as *mut c_void))?;
        Some((frame.left, frame.top))
    }

    /// Where a point of the screen falls in the window, wherever it is now. `None` on any other window,
    /// one laid over it or its own separate menus included.
    pub fn local(&self, point: POINT) -> Option<(u32, u32)> {
        // SAFETY: `point` is passed by value, and both calls accept any window.
        let under = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
        if under.0 as isize != self.window || owner(self.window) != self.owner {
            return None;
        }
        let frame = capture::frame_bounds(under)?;
        ((frame.left..frame.right).contains(&point.x)
            && (frame.top..frame.bottom).contains(&point.y))
        .then(|| ((point.x - frame.left) as u32, (point.y - frame.top) as u32))
    }
}

/// Where the points of the filmed area are counted from. The screen of the start matters to a fixed area only:
/// an isolated window goes on without it.
pub fn origin(monitor: isize, isolated: bool) -> Result<(i32, i32), String> {
    if isolated {
        return Ok((0, 0));
    }
    let screen = capture::monitor_rect(monitor)?;
    Ok((screen.left, screen.top))
}

/// The pictures of a window, in a film whose size never changes.
pub struct Film {
    target: Target,
    size: (u32, u32),
    cursor: bool,
    interval: Option<Duration>,
    grab: (Grabbing, Latest),
    /// The size of the window `grab` was opened for.
    grabbed: Option<(u32, u32)>,
    /// A new size, and since when.
    changed: Option<((u32, u32), Instant)>,
    /// Opened for the new size, until its first picture.
    next: Option<(Grabbing, Latest)>,
}

impl Film {
    pub fn open(
        target: &Target,
        size: (u32, u32),
        cursor: bool,
        interval: Option<Duration>,
    ) -> Result<Self, String> {
        let grabbed = target.size();
        Ok(Film {
            grab: Grab::window(target.window, size, cursor, interval)?,
            target: target.clone(),
            size,
            cursor,
            interval,
            grabbed,
            changed: None,
            next: None,
        })
    }

    /// Where the pictures land now. Call it at each tick: the library drops the picture that comes with a new
    /// size, and a still window gives no other. The capture is opened again once the size has settled, even back
    /// where it was: the picture of the return was dropped too.
    // ponytail: a size held for less than one tick goes unseen; a WinEvent hook if that ever happens.
    pub fn latest(&mut self) -> &Latest {
        let size = self.target.size();
        let known = self.changed.map_or(self.grabbed, |(to, _)| Some(to));
        match (size, self.changed) {
            (Some(size), _) if Some(size) != known => self.changed = Some((size, Instant::now())),
            (_, Some((to, since))) if since.elapsed() >= Duration::from_millis(100) => {
                self.changed = None;
                self.grabbed = Some(to);
                match Grab::window(self.target.window, self.size, self.cursor, self.interval) {
                    Ok(grab) => self.next = Some(grab),
                    Err(error) => {
                        // Without a date, the take stops and says so rather than keep an old picture.
                        eprintln!("window resized: {error}");
                        self.grab.1 = Latest::default();
                    }
                }
            }
            _ => {}
        }
        if self
            .next
            .as_ref()
            .is_some_and(|(_, latest)| latest.lock().unwrap().0 > 0)
        {
            self.grab = self.next.take().expect("checked above");
        }
        &self.grab.1
    }
}

fn owner(window: isize) -> (u32, u32) {
    let mut process = 0;
    // SAFETY: `process` is writable; a stale handle gives zeros.
    let thread =
        unsafe { GetWindowThreadProcessId(HWND(window as *mut c_void), Some(&mut process)) };
    (thread, process)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::Graphics::Gdi::{
        GetSysColor, RedrawWindow, COLOR_3DDKSHADOW, RDW_INVALIDATE, RDW_UPDATENOW,
    };
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_STYLE,
        HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWMINNOACTIVE,
        SW_SHOWNOACTIVATE, WINDOW_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
    };

    // Plain system rectangles that answer to the pointer: SS_NOTIFY with SS_WHITERECT or SS_BLACKRECT, which
    // is a gray that Windows chooses.
    const WHITE: u32 = 0x106;
    const DARK: u32 = 0x104;
    const FILM: (u32, u32) = (240, 160);

    struct Plain(HWND);
    impl Plain {
        fn new(colour: u32, at: (i32, i32), size: (u32, u32)) -> Self {
            // SAFETY: a built-in class and a static name; the guard destroys the window on this thread.
            let window = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!("KeenShot isolated test"),
                    WS_POPUP | WINDOW_STYLE(colour),
                    at.0,
                    at.1,
                    size.0 as i32,
                    size.1 as i32,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .unwrap();
            let plain = Plain(window);
            plain.place(at, size);
            plain
        }

        fn place(&self, (x, y): (i32, i32), (w, h): (u32, u32)) {
            // SAFETY: the guard keeps the window live on this thread.
            unsafe {
                SetWindowPos(
                    self.0,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    w as i32,
                    h as i32,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
                .unwrap();
                let _ = RedrawWindow(Some(self.0), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
            }
        }

        fn paint(&self, colour: u32) {
            let style = WS_POPUP | WS_VISIBLE | WINDOW_STYLE(colour);
            // SAFETY: the guard keeps the window live on this thread.
            unsafe { SetWindowLongPtrW(self.0, GWL_STYLE, style.0 as isize) };
        }

        fn show(&self, order: windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD) {
            // SAFETY: the guard keeps the window live on this thread.
            unsafe {
                let _ = ShowWindow(self.0, order);
            }
        }
    }
    impl Drop for Plain {
        fn drop(&mut self) {
            // SAFETY: this test owns the window and stays on its creating thread.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    /// Waits for a picture that is white on exactly the `lit` corner, and black everywhere else.
    fn film(shots: &mut Film, lit: (u32, u32)) {
        painted(shots, lit, 255);
    }

    fn painted(film: &mut Film, lit: (u32, u32), colour: u8) {
        let started = Instant::now();
        loop {
            let wrong = {
                let frame = film.latest().lock().unwrap();
                assert!(frame.0 == 0 || frame.1.len() == (FILM.0 * FILM.1 * 4) as usize);
                frame
                    .1
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                    .filter(|(at, pixel)| {
                        let (x, y) = (*at as u32 % FILM.0, *at as u32 / FILM.0);
                        let expected = if x < lit.0 && y < lit.1 { colour } else { 0 };
                        pixel[..3].iter().any(|value| *value != expected)
                    })
                    .count()
                    + usize::from(frame.0 == 0)
            };
            if wrong == 0 {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(4),
                "{wrong} wrong pixels, expected {colour} on {lit:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn an_isolated_window_is_filmed_alone_wherever_it_goes_and_stops_for_good_once_closed() {
        // GitHub's machines have no desktop to capture a window of: this runs on a PC only (`pnpm check`).
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            return;
        }
        // The app is DPI aware, a test thread is not: on a scaled screen Windows would give it other sizes.
        // SAFETY: only changes this test's own thread, which ends with it.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let (_, screen) = crate::capture::tests::test_monitor();
        let (x, y) = (screen.right - 360, screen.top + 300);
        let window = Plain::new(WHITE, (x, y), FILM);
        let id = window.0 .0 as isize;
        assert!(
            Target::open(id).is_err(),
            "KeenShot's own windows are refused"
        );
        let mut target = Target::of(id).unwrap();
        assert_eq!(target.size(), Some(FILM));
        assert_eq!(target.corner(), Some((x, y)));
        let mut shots = Film::open(&target, FILM, false, None).unwrap();
        film(&mut shots, FILM);

        // Covered by another window: neither its pixels nor the pointer over it count.
        let inside = |dx, dy| POINT {
            x: x + dx,
            y: y + dy,
        };
        assert_eq!(target.local(inside(10, 20)), Some((10, 20)));
        assert_eq!(target.local(inside(-1, 20)), None);
        let cover = Plain::new(DARK, (x, y), (100, 100));
        assert_eq!(target.local(inside(10, 20)), None);
        assert_eq!(target.local(inside(120, 20)), Some((120, 20)));
        window.place((x + 20, y + 30), FILM);
        cover.place((x + 20, y + 30), (100, 100));
        std::thread::sleep(Duration::from_millis(200));
        film(&mut shots, FILM);
        assert_eq!(target.local(inside(140, 50)), Some((120, 20)));
        drop(cover);

        // Smaller, then larger than the film, which keeps its size.
        window.place((x, y), (160, 100));
        film(&mut shots, (160, 100));
        window.place((x, y), (300, 200));
        film(&mut shots, FILM);
        assert_eq!(target.size(), Some((300, 200)));

        // Back to its first size before the capture was opened again, and painted anew in between: the old
        // picture never stays. Windows sometimes sends a second one that hides the loss, hence the rounds.
        window.place((x, y), FILM);
        film(&mut shots, FILM);
        // SAFETY: takes a constant and returns a number.
        let [dark, others @ ..] = unsafe { GetSysColor(COLOR_3DDKSHADOW) }.to_le_bytes();
        assert_eq!(others, [dark, dark, 0]);
        assert!(dark < 200);
        for round in 0..10 {
            std::thread::sleep(Duration::from_millis(150));
            window.place((x, y), (160, 100));
            for _ in 0..4 + round {
                shots.latest();
                std::thread::sleep(Duration::from_millis(5));
            }
            let (style, colour) = [(DARK, dark), (WHITE, 255)][round % 2];
            window.paint(style);
            window.place((x, y), FILM);
            painted(&mut shots, FILM, colour);
        }

        // Onto a screen at another scale: the window grows, the film keeps its size and the points follow.
        // The screen of the start can be gone, which only a fixed area needs.
        window.place((x, y), (FILM.0 * 3 / 2, FILM.1 * 3 / 2));
        film(&mut shots, FILM);
        assert_eq!(target.local(inside(300, 200)), Some((300, 200)));
        assert_eq!(origin(0, true), Ok((0, 0)));
        assert!(origin(0, false).is_err());

        for order in [SW_SHOWMINNOACTIVE, SW_HIDE] {
            window.show(order);
            assert_eq!(target.seen(), Seen::Hidden);
            window.show(SW_SHOWNOACTIVATE);
            assert_eq!(target.seen(), Seen::Shown);
        }
        drop(window);
        assert_eq!(target.seen(), Seen::Closed);
        let started = Instant::now();
        while shots.latest().lock().unwrap().2.is_some() {
            assert!(started.elapsed() < Duration::from_secs(4));
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(shots);
        assert_eq!(target.local(inside(10, 20)), None);
        assert!(Grab::window(id, FILM, false, None).is_err());

        // Another window under the same handle never takes its place.
        let other = Plain::new(WHITE, (x, y), FILM);
        target.window = other.0 .0 as isize;
        assert_eq!(target.seen(), Seen::Closed);
    }
}
