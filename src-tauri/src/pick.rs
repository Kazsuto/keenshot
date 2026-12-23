//! The window picker: a grid of every open window, covered ones included; a click captures one.

use std::ffi::c_void;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetWindowLongW, GetWindowRect, IsIconic, GWL_EXSTYLE, WS_EX_TRANSPARENT,
};
use windows_capture::window::Window;

use crate::capture::{self, Target};
use crate::style::Dress;
use crate::{modes, output, settings, shell, surfaces};

/// Largest size of a picker thumbnail, twice what its box shows, for dense screens.
const THUMB: (u32, u32) = (340, 220);

#[derive(Serialize)]
pub struct Listed {
    /// The window's `HWND`.
    pub(crate) id: isize,
    pub(crate) title: String,
}

/// The windows a user can pick, front to back: visible, titled, not minimized, on this virtual desktop,
/// not KeenShot's own and not the desktop.
// ponytail: minimized windows are left out, Windows gives no picture of them.
pub fn list() -> Vec<Listed> {
    candidates(None)
}

fn candidates(id: Option<isize>) -> Vec<Listed> {
    let own = std::process::id();
    let windows = match id {
        None => Window::enumerate().unwrap_or_default(),
        Some(id) => {
            // Match the visibility and style checks performed by Window::enumerate.
            let window = Window::from_raw_hwnd(id as *mut c_void);
            if !window.is_valid() {
                return Vec::new();
            }
            vec![window]
        }
    };
    windows
        .into_iter()
        .filter_map(|window| {
            let hwnd = HWND(window.as_raw_hwnd());
            let title = window
                .title()
                .ok()
                .filter(|title| !title.trim().is_empty())?;
            let mut cloaked = 0u32;
            let mut class = [0u16; 64];
            // SAFETY: `cloaked` is a u32, the 4 bytes DWMWA_CLOAKED writes; `class` is a buffer whose length the slice gives, and `length` is clamped to what was written. A stale handle only makes the calls fail.
            let skip = unsafe {
                let _ = DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED,
                    &mut cloaked as *mut u32 as *mut c_void,
                    4,
                );
                let length = GetClassNameW(hwnd, &mut class).max(0) as usize;
                IsIconic(hwnd).as_bool()
                    || cloaked != 0
                    || String::from_utf16_lossy(&class[..length]) == "Progman"
            };
            (!skip && window.process_id().ok()? != own).then_some(Listed {
                id: hwnd.0 as isize,
                title,
            })
        })
        .collect()
}

/// Whether `id` is still a window a click can aim at.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn filmable(id: isize) -> bool {
    !candidates(Some(id)).is_empty() && !clicks_through(id)
}

/// An overlay of another application, which lets clicks through.
fn clicks_through(id: isize) -> bool {
    // SAFETY: reads a style of a window handle; a stale handle returns 0.
    let style = unsafe { GetWindowLongW(HWND(id as *mut c_void), GWL_EXSTYLE) };
    style & WS_EX_TRANSPARENT.0 as i32 != 0
}

/// A window a click can aim at: its handle, then the left, top, width and height of its visible frame.
pub type Aim = (isize, i32, i32, i32, i32);

/// Each window a click can aim at, front to back: its handle and its visible frame, in physical pixels from the
/// top left corner of `screen` (virtual-screen coordinates), cut to it; windows off that screen, and the overlays
/// of other applications that let clicks through, are left out.
pub fn rects(screen: RECT) -> Vec<Aim> {
    list()
        .into_iter()
        .filter(|listed| !clicks_through(listed.id))
        .filter_map(|listed| {
            let frame = capture::frame_bounds(HWND(listed.id as *mut c_void))?;
            let (left, top) = (frame.left.max(screen.left), frame.top.max(screen.top));
            let (right, bottom) = (
                frame.right.min(screen.right),
                frame.bottom.min(screen.bottom),
            );
            (right > left && bottom > top).then(|| {
                (
                    listed.id,
                    left - screen.left,
                    top - screen.top,
                    right - left,
                    bottom - top,
                )
            })
        })
        .collect()
}

/// The same action runs immediately for a thumbnail or at the end of a countdown for a capture.
fn window_action<T, R>(
    id: isize,
    windows: impl FnOnce(&T, Option<isize>) -> Vec<Listed>,
    shoot: impl FnOnce(&T, isize) -> Result<R, String>,
) -> impl FnOnce(&T) -> Result<R, String> {
    move |app| {
        let window = crate::agent::find_window_in(windows(app, Some(id)), Some(id), None)
            .map_err(|(_, message)| message)?;
        shoot(app, window.id)
    }
}

/// PNG of a window, shrunk for the grid.
pub fn thumbnail(app: &AppHandle, id: isize) -> Result<Vec<u8>, String> {
    let shot = window_action(
        id,
        |_, id| candidates(id),
        |app, id| capture::shot(Target::Window(id), false, settings::get(app).method),
    );
    let (image, _) = shot(app)?;
    output::encode(
        &crate::thumbs::fitted(&image, (THUMB.0 as f64, THUMB.1 as f64)),
        output::Format::Png,
        100,
    )
}

/// Modifier keys held at the click on a window, read by the UI from the click itself.
#[derive(Deserialize, Clone, Copy, Default)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Captures a window as the settings frame it. Held at the click: Shift puts it on transparency,
/// Alt leaves its shadow out, Ctrl only copies it.
pub fn capture(id: isize, held: Held) -> impl FnOnce(&AppHandle) -> Result<(), String> {
    window_action(
        id,
        |app, id| {
            surfaces::close(app, "windows");
            candidates(id)
        },
        move |app, id| shoot(app, id, held),
    )
}

fn shoot(app: &AppHandle, id: isize, held: Held) -> Result<(), String> {
    let settings = settings::get(app);
    surfaces::set_source(shell::window_source(id));
    let (image, notice) = capture::shot(Target::Window(id), false, settings.method)?;
    let mut rect = RECT::default();
    // SAFETY: `rect` is a writable RECT; a stale handle only makes the call fail.
    let _ = unsafe { GetWindowRect(HWND(id as *mut c_void), &mut rect) };
    let (x, y) = (
        ((rect.left + rect.right) / 2) as f64,
        ((rect.top + rect.bottom) / 2) as f64,
    );
    let scale = app
        .monitor_from_point(x, y)
        .ok()
        .flatten()
        .map_or(1.0, |monitor| monitor.scale_factor());
    // Dressed by the preset of every capture, the window comes alone: the preset gives it its background
    // and its shadow. Shift leaves the preset out, as it leaves the wallpaper out.
    let how = Dress::of(&settings, held.shift, true);
    let transparent = !settings.window_wallpaper || held.shift || how == Dress::Window;
    let shadow = settings.window_shadow && !held.alt && how != Dress::Window;
    // An agent gets the window's own pixels, undressed.
    let then = modes::then(held.ctrl);
    let image = match then {
        modes::Then::Agent => image,
        _ => output::frame_window(image, scale, &settings, transparent, shadow),
    };
    modes::deliver(app, image, scale, then, notice, how, held.shift);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_capture_rejects_a_window_that_disappears_before_the_trigger() {
        let windows = |visible: &bool, requested| {
            assert_eq!(requested, Some(7));
            if *visible {
                vec![Listed {
                    id: 7,
                    title: "Test".into(),
                }]
            } else {
                vec![]
            }
        };
        let mut visible = true;
        let shot = |_: &bool, id| Ok(id);
        let pending = window_action(7, windows, |_, _| -> Result<(), String> {
            panic!("a closed window must never reach capture")
        });
        assert_eq!(window_action(7, windows, shot)(&visible).unwrap(), 7);
        visible = false;
        assert!(pending(&visible).is_err());
    }

    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SetWindowPos, GWL_STYLE, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        WS_DISABLED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
    };

    /// On a window of its own, so that no window of another application can make it fail.
    #[test]
    fn a_window_is_captured_by_both_methods() {
        // GitHub's machines have no desktop Windows lets the fast method capture a window of: this runs on a PC
        // only (`pnpm check`).
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            return;
        }
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                // SAFETY: this test owns the window and stays on its creating thread.
                unsafe { DestroyWindow(self.0) }.unwrap();
            }
        }
        let (_, screen) = capture::tests::test_monitor();
        // The monitor fixture is topmost over the left side of the display.
        // Paint in the free strip before waiting synchronously for the first frame.
        let (x, y) = (screen.right - 360, screen.top + 40);
        assert!(x >= screen.left && y + 200 <= screen.bottom);
        // SAFETY: a built-in window class and static null-terminated names; the guard owns the window.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("KeenShot test window"),
                WS_OVERLAPPEDWINDOW | WS_DISABLED,
                x,
                y,
                320,
                200,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let _guard = TestWindow(window);
        let mut rect = RECT::default();
        // SAFETY: the guard keeps the window live and rect is writable.
        unsafe {
            GetWindowRect(window, &mut rect).unwrap();
            assert_eq!((rect.left, rect.top), (x, y));
            assert!(rect.right <= screen.right && rect.bottom <= screen.bottom);
            assert_eq!(capture::tests::test_monitor().1, screen);
            assert_ne!(
                GetWindowLongW(window, GWL_STYLE) as u32 & WS_DISABLED.0,
                0,
                "the capture target must reject activation before it is shown"
            );
            SetWindowPos(
                window,
                None,
                x,
                y,
                320,
                200,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .unwrap();
            assert!(windows::Win32::Graphics::Gdi::UpdateWindow(window).as_bool());
            windows::Win32::Graphics::Dwm::DwmFlush().unwrap();
            GetWindowRect(window, &mut rect).unwrap();
            assert_eq!(
                (rect.left, rect.top, rect.right, rect.bottom),
                (x, y, x + 320, y + 200)
            );
        }
        assert!(
            list().iter().all(|listed| listed.id != window.0 as isize),
            "KeenShot's own windows are left out"
        );
        for method in [capture::Method::Fast, capture::Method::Compatible] {
            let start = std::time::Instant::now();
            let shot = capture::shot(Target::Window(window.0 as isize), false, method);
            println!(
                "{method:?} {:?} {:.0} ms",
                shot.as_ref()
                    .map(|(image, notice)| (image.dimensions(), *notice)),
                start.elapsed().as_secs_f64() * 1000.0
            );
            let (image, _) = shot.unwrap();
            assert!(image.width() > 0 && image.height() > 0);
        }
    }
}
