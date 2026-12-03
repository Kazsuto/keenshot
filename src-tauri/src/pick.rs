//! The window picker: a grid of every open window, covered ones included; a click captures one.

use std::ffi::c_void;

use image::{imageops, ImageFormat};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowLongW, GetWindowRect, IsIconic, GWL_EXSTYLE, WS_EX_TRANSPARENT};
use windows_capture::window::Window;

use crate::capture::{self, Target};
use crate::style::Dress;
use crate::{modes, output, settings, shell, surfaces};

/// Largest size of a picker thumbnail, twice what its box shows, for dense screens.
const THUMB: (u32, u32) = (340, 220);

#[derive(Serialize)]
pub struct Listed {
    /// The window's `HWND`.
    id: isize,
    title: String,
}

/// The windows a user can pick, front to back: visible, titled, not minimized, on this virtual desktop,
/// not KeenShot's own and not the desktop.
// ponytail: minimized windows are left out, Windows gives no picture of them.
pub fn list() -> Vec<Listed> {
    let own = std::process::id();
    let windows = Window::enumerate().unwrap_or_default();
    windows
        .into_iter()
        .filter_map(|window| {
            let hwnd = HWND(window.as_raw_hwnd());
            let title = window.title().ok().filter(|title| !title.trim().is_empty())?;
            let mut cloaked = 0u32;
            let mut class = [0u16; 64];
            let skip = unsafe {
                let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
                let length = GetClassNameW(hwnd, &mut class).max(0) as usize;
                IsIconic(hwnd).as_bool() || cloaked != 0 || String::from_utf16_lossy(&class[..length]) == "Progman"
            };
            (!skip && window.process_id().ok()? != own).then_some(Listed { id: hwnd.0 as isize, title })
        })
        .collect()
}

/// The visible frame of each window a click can aim at, front to back, in physical pixels from the top left
/// corner of `screen` (virtual-screen coordinates), cut to it; windows off that screen, and the overlays
/// of other applications that let clicks through, are left out.
pub fn rects(screen: RECT) -> Vec<(i32, i32, i32, i32)> {
    list()
        .into_iter()
        .filter(|listed| unsafe { GetWindowLongW(HWND(listed.id as *mut c_void), GWL_EXSTYLE) } & WS_EX_TRANSPARENT.0 as i32 == 0)
        .filter_map(|listed| {
            let mut frame = RECT::default();
            unsafe {
                DwmGetWindowAttribute(
                    HWND(listed.id as *mut c_void),
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    &mut frame as *mut RECT as *mut c_void,
                    size_of::<RECT>() as u32,
                )
                .ok()?;
            }
            let (left, top) = (frame.left.max(screen.left), frame.top.max(screen.top));
            let (right, bottom) = (frame.right.min(screen.right), frame.bottom.min(screen.bottom));
            (right > left && bottom > top).then(|| (left - screen.left, top - screen.top, right - left, bottom - top))
        })
        .collect()
}

/// PNG of a window, shrunk for the grid.
pub fn thumbnail(app: &AppHandle, id: isize) -> Result<Vec<u8>, String> {
    let (image, _) = capture::shot(Target::Window(id), false, settings::get(app).method)?;
    let fit = (THUMB.0 as f64 / image.width() as f64).min(THUMB.1 as f64 / image.height() as f64).min(1.0);
    let side = |length: u32| ((length as f64 * fit).round() as u32).max(1);
    let small = imageops::thumbnail(&image, side(image.width()), side(image.height()));
    let mut bytes = Vec::new();
    small.write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png).map_err(|error| error.to_string())?;
    Ok(bytes)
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
pub fn capture(app: &AppHandle, id: isize, held: Held) -> Result<(), String> {
    surfaces::close(app, "windows");
    let settings = settings::get(app);
    surfaces::set_source(shell::window_source(id));
    let (image, notice) = capture::shot(Target::Window(id), false, settings.method)?;
    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(HWND(id as *mut c_void), &mut rect) };
    let (x, y) = (((rect.left + rect.right) / 2) as f64, ((rect.top + rect.bottom) / 2) as f64);
    let scale = app.monitor_from_point(x, y).ok().flatten().map_or(1.0, |monitor| monitor.scale_factor());
    // Dressed by the preset of every capture, the window comes alone: the preset gives it its background
    // and its shadow. Shift leaves the preset out, as it leaves the wallpaper out.
    let how = Dress::of(&settings, held.shift, true);
    let transparent = !settings.window_wallpaper || held.shift || how == Dress::Window;
    let shadow = settings.window_shadow && !held.alt && how != Dress::Window;
    let image = output::frame_window(image, scale, &settings, transparent, shadow);
    modes::deliver(app, image, scale, modes::then(held.ctrl), notice, how);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    /// On a window of its own, so that no window of another application can make it fail.
    #[test]
    fn a_window_is_captured_by_both_methods() {
        let window = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("KeenShot test window"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                40,
                40,
                320,
                200,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        assert!(list().iter().all(|listed| listed.id != window.0 as isize), "KeenShot's own windows are left out");
        for method in [capture::Method::Fast, capture::Method::Compatible] {
            let start = std::time::Instant::now();
            let shot = capture::shot(Target::Window(window.0 as isize), false, method);
            println!("{method:?} {:?} {:.0} ms", shot.as_ref().map(|(image, notice)| (image.dimensions(), *notice)), start.elapsed().as_secs_f64() * 1000.0);
            let (image, _) = shot.unwrap();
            assert!(image.width() > 0 && image.height() > 0);
        }
        unsafe { DestroyWindow(window) }.unwrap();
    }
}
