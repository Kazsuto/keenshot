//! Screen and window capture. Two methods: the fast one, Windows Graphics Capture, and the
//! compatible one, a plain GDI copy, slower and blind to some content but working where the
//! fast one fails. KeenShot's own surfaces are excluded from both, except the windows a KeenShot
//! screen shot lets in while it is taken (`surfaces::with_surfaces_shown`).

use std::ffi::c_void;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, DIB_RGB_COLORS, HDC,
    HMONITOR, MONITORINFO, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DrawIconEx, GetCursorInfo, GetIconInfo, GetWindowRect, CURSORINFO, CURSOR_SHOWING, DI_NORMAL,
    ICONINFO,
};
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

type Error = Box<dyn std::error::Error + Send + Sync>;
/// Left, top, right, bottom in physical pixels from the top left corner of a monitor, clamped to it.
pub type Rect = (u32, u32, u32, u32);
/// The whole monitor.
pub const WHOLE: Rect = (0, 0, u32::MAX, u32::MAX);
type Job = (Rect, mpsc::Sender<Result<RgbaImage, String>>);

/// What to capture: a rectangle of a monitor (`HMONITOR`), or a window (`HWND`) even when covered.
#[derive(Clone, Copy)]
pub enum Target {
    Monitor(isize, Rect),
    Window(isize),
}

/// How to capture, from the preferences.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// The fast method, and the compatible one when its shot comes out black or fails.
    #[default]
    Auto,
    Fast,
    Compatible,
}

/// Something the user must hear about a shot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notice {
    /// The fast method gave a black image or failed; the compatible one took the shot.
    Retried,
    /// The shot is black whatever the method: Windows blacks out content protected against capture.
    Black,
}

/// Takes the first frame of a capture session, crops it, and stops the session.
struct FirstFrame(Option<Job>);

impl GraphicsCaptureApiHandler for FirstFrame {
    type Flags = Job;
    type Error = Error;

    fn new(context: Context<Job>) -> Result<Self, Error> {
        Ok(Self(Some(context.flags)))
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        control: InternalCaptureControl,
    ) -> Result<(), Error> {
        let Some(((left, top, right, bottom), reply)) = self.0.take() else {
            return Ok(());
        };
        let (right, bottom) = (right.min(frame.width()), bottom.min(frame.height()));
        let shot = frame
            .buffer_crop(left, top, right, bottom)
            .map_err(crate::text)
            .and_then(|buffer| {
                let mut scratch = Vec::new();
                let rgba = buffer.as_nopadding_buffer(&mut scratch).to_vec();
                RgbaImage::from_raw(buffer.width(), buffer.height(), rgba)
                    .ok_or("the frame is truncated".to_string())
            });
        let _ = reply.send(shot);
        control.stop();
        Ok(())
    }
}

/// Captures `target` with `method`, the pointer drawn in when `cursor` (monitors only).
pub fn shot(
    target: Target,
    cursor: bool,
    method: Method,
) -> Result<(RgbaImage, Option<Notice>), String> {
    shot_kept(target, cursor, method, WHOLE)
}

/// As `shot`, told black on `kept` alone, the rectangle of the shot that will be kept: a protected window under an
/// area of a whole screen is noticed.
pub fn shot_kept(
    target: Target,
    cursor: bool,
    method: Method,
    kept: Rect,
) -> Result<(RgbaImage, Option<Notice>), String> {
    let black = |image: &RgbaImage| black_in(image, kept);
    let image = match method {
        Method::Fast => fast(target, cursor)?,
        Method::Compatible => compatible(target, cursor)?,
        Method::Auto => match fast(target, cursor) {
            Ok(image) if !black(&image) => return Ok((image, None)),
            first => {
                if let Err(error) = &first {
                    eprintln!("fast capture: {error}");
                }
                let image = compatible(target, cursor)?;
                let notice = if black(&image) {
                    Notice::Black
                } else {
                    Notice::Retried
                };
                return Ok((image, Some(notice)));
            }
        },
    };
    let notice = black(&image).then_some(Notice::Black);
    Ok((image, notice))
}

/// Pixels left out at each side when telling a black shot: the shot of a protected window keeps the
/// frame DWM draws around it, and its rounded corners, which reach about 5 pixels in at 200 %.
const EDGE: u32 = 8;

/// `black` on the rectangle `(left, top, right, bottom)` of `image`.
fn black_in(image: &RgbaImage, (left, top, right, bottom): Rect) -> bool {
    if (left, top, right, bottom) == WHOLE {
        return black(image);
    }
    let (width, height) = (
        right.min(image.width()).saturating_sub(left),
        bottom.min(image.height()).saturating_sub(top),
    );
    black(&image::imageops::crop_imm(image, left, top, width, height).to_image())
}

/// True when no visible pixel has any color, a border of `EDGE` pixels aside on a shot large enough.
pub fn black(image: &RgbaImage) -> bool {
    let (width, height) = image.dimensions();
    let edge = if width > 2 * EDGE && height > 2 * EDGE {
        EDGE
    } else {
        0
    };
    let inside = |x: u32, y: u32| x >= edge && y >= edge && x < width - edge && y < height - edge;
    image
        .enumerate_pixels()
        .all(|(x, y, pixel)| !inside(x, y) || pixel[3] == 0 || pixel[0] | pixel[1] | pixel[2] == 0)
}

fn fast(target: Target, cursor: bool) -> Result<RgbaImage, String> {
    let cursor = if cursor {
        CursorCaptureSettings::WithCursor
    } else {
        CursorCaptureSettings::WithoutCursor
    };
    match target {
        Target::Monitor(monitor, rect) => graphics_capture(
            Monitor::from_raw_hmonitor(monitor as *mut c_void),
            cursor,
            rect,
        ),
        Target::Window(window) => {
            graphics_capture(Window::from_raw_hwnd(window as *mut c_void), cursor, WHOLE)
        }
    }
}

// ponytail: opens a capture session per shot, about 200 ms. Keep one session open per monitor if that delay shows.
fn graphics_capture<T>(
    item: T,
    cursor: CursorCaptureSettings,
    rect: Rect,
) -> Result<RgbaImage, String>
where
    T: TryInto<GraphicsCaptureItemType> + Send + 'static,
{
    let (reply, shot) = mpsc::channel();
    let settings = Settings::new(
        item,
        cursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Rgba8,
        (rect, reply),
    );
    // `start` blocks until the session stops: run it aside and wait for the frame only.
    thread::spawn(move || {
        if let Err(error) = FirstFrame::start(settings) {
            eprintln!("capture session: {error}");
        }
    });
    shot.recv_timeout(Duration::from_secs(3))
        .map_err(|_| "the screen capture did not answer".to_string())?
}

/// The rectangle of a monitor in virtual-screen coordinates.
pub fn monitor_rect(monitor: isize) -> Result<RECT, String> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a writable MONITORINFO with `cbSize` set; a stale monitor handle only makes the call fail.
    unsafe { GetMonitorInfoW(HMONITOR(monitor as *mut c_void), &mut info) }
        .ok()
        .map_err(|_| "this screen is gone".to_string())?;
    Ok(info.rcMonitor)
}

fn compatible(target: Target, cursor: bool) -> Result<RgbaImage, String> {
    match target {
        Target::Monitor(monitor, (left, top, right, bottom)) => {
            let screen = monitor_rect(monitor)?;
            let (width, height) = (
                (screen.right - screen.left) as u32,
                (screen.bottom - screen.top) as u32,
            );
            let (x, y) = (
                screen.left + left.min(width) as i32,
                screen.top + top.min(height) as i32,
            );
            let (w, h) = (
                right.min(width).saturating_sub(left) as i32,
                bottom.min(height).saturating_sub(top) as i32,
            );
            // SAFETY: `memory` is the live DC that `gdi` lends; the screen DC is released once, after the copy, and `w` by `h` fits the bitmap `gdi` made.
            gdi(w, h, |memory| unsafe {
                let desktop = GetDC(None);
                let copied = BitBlt(
                    memory,
                    0,
                    0,
                    w,
                    h,
                    Some(desktop),
                    x,
                    y,
                    SRCCOPY | CAPTUREBLT,
                )
                .is_ok();
                ReleaseDC(None, desktop);
                if copied && cursor {
                    draw_cursor(memory, x, y);
                }
                copied
            })
        }
        Target::Window(window) => {
            // DWM gives the frame in physical pixels; a thread that is not DPI aware would get the window's
            // rectangle and picture scaled down, and the two would not line up.
            let previous =
                // SAFETY: only changes this thread's DPI awareness; the previous context is restored right after.
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            let shot = print_window(HWND(window as *mut c_void));
            // SAFETY: `previous` is the context returned just above.
            unsafe { SetThreadDpiAwarenessContext(previous) };
            shot
        }
    }
}

fn print_window(hwnd: HWND) -> Result<RgbaImage, String> {
    let mut outer = RECT::default();
    // SAFETY: `outer` is a writable RECT; an invalid window handle only makes the call fail.
    unsafe { GetWindowRect(hwnd, &mut outer) }.map_err(crate::text)?;
    let frame = frame_bounds(hwnd).unwrap_or_default();
    let (w, h) = (outer.right - outer.left, outer.bottom - outer.top);
    // PW_RENDERFULLCONTENT: what the window shows, even when it draws with the GPU.
    // SAFETY: `memory` is the live DC that `gdi` lends, holding a bitmap the size of the window rectangle.
    let full = gdi(w, h, |memory| unsafe {
        PrintWindow(hwnd, memory, PRINT_WINDOW_FLAGS(2)).as_bool()
    })?;
    let (x, y, fw, fh) = frame_crop(outer, frame, full.width(), full.height());
    Ok(image::imageops::crop_imm(&full, x, y, fw, fh).to_image())
}

/// The visible frame of a window, without the invisible resize borders around it, in physical pixels.
pub(crate) fn frame_bounds(hwnd: HWND) -> Option<RECT> {
    let mut frame = RECT::default();
    let size = size_of::<RECT>() as u32;
    // SAFETY: `frame` is a RECT and `size` its exact size, as DWMWA_EXTENDED_FRAME_BOUNDS expects.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut frame as *mut RECT as *mut c_void,
            size,
        )
    }
    .ok()?;
    Some(frame)
}

/// BGRA pixels, as Windows gives them, made opaque RGBA.
pub(crate) fn opaque_rgba(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
}

/// Where `frame` lies in a `width` by `height` picture of the window rectangle `outer`, cut to the picture:
/// `x`, `y`, width, height. The whole picture when the frame misses it, or when DWM gave none.
fn frame_crop(outer: RECT, frame: RECT, width: u32, height: u32) -> (u32, u32, u32, u32) {
    let (left, top) = (
        (frame.left - outer.left).max(0),
        (frame.top - outer.top).max(0),
    );
    let (right, bottom) = (
        (frame.right - outer.left).min(width as i32),
        (frame.bottom - outer.top).min(height as i32),
    );
    if right <= left || bottom <= top {
        return (0, 0, width, height);
    }
    (
        left as u32,
        top as u32,
        (right - left) as u32,
        (bottom - top) as u32,
    )
}

/// Draws the pointer onto `memory`, a copy of the screen whose top left corner is at `x`, `y`.
/// # Safety
/// `memory` is a valid device context with a bitmap selected.
unsafe fn draw_cursor(memory: HDC, x: i32, y: i32) {
    // SAFETY: `memory` is valid (caller); `info` and `icon` are writable structs with `cbSize` set where
    // needed; the two bitmaps `GetIconInfo` creates are deleted once here.
    unsafe {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut info).is_err() || info.flags != CURSOR_SHOWING {
            return;
        }
        let mut icon = ICONINFO::default();
        if GetIconInfo(info.hCursor.into(), &mut icon).is_err() {
            return;
        }
        let POINT { x: px, y: py } = info.ptScreenPos;
        let (left, top) = (px - icon.xHotspot as i32 - x, py - icon.yHotspot as i32 - y);
        let _ = DrawIconEx(
            memory,
            left,
            top,
            info.hCursor.into(),
            0,
            0,
            0,
            None,
            DI_NORMAL,
        );
        let _ = DeleteObject(icon.hbmMask.into());
        if !icon.hbmColor.is_invalid() {
            let _ = DeleteObject(icon.hbmColor.into());
        }
    }
}

/// An opaque image of `width` by `height` that `draw` paints into a memory device context.
pub(crate) fn gdi(
    width: i32,
    height: i32,
    draw: impl FnOnce(HDC) -> bool,
) -> Result<RgbaImage, String> {
    if width <= 0 || height <= 0 {
        return Err("nothing to capture".into());
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: 40,
            biWidth: width,
            biHeight: -height, // negative: rows run top-down
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the DC and the DIB section are created, selected and deleted here in pairs; `bits` points to `width` * `height` 32-bit pixels while the bitmap lives, and is read before `DeleteObject`.
    unsafe {
        let memory = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let result = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(crate::text)
            .and_then(|bitmap| {
                let previous = SelectObject(memory, bitmap.into());
                let drawn = draw(memory);
                // In usize: the product overflows i32 past about 23,170 pixels a side.
                let length = width as usize * height as usize * 4;
                let mut rgba = std::slice::from_raw_parts(bits as *const u8, length).to_vec();
                opaque_rgba(&mut rgba);
                SelectObject(memory, previous);
                let _ = DeleteObject(bitmap.into());
                match drawn {
                    true => RgbaImage::from_raw(width as u32, height as u32, rgba)
                        .ok_or("the copy is truncated".into()),
                    false => Err("the screen copy failed".into()),
                }
            });
        let _ = DeleteDC(memory);
        result
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    // An optional launcher pins desktop tests to a secondary monitor and a live, opaque fixture.
    // Never silently switch screens when that fixture disappears or the desktop changes.
    pub fn test_monitor() -> (isize, RECT) {
        let primary = Monitor::primary().unwrap().as_raw_hmonitor() as isize;
        let Some(value) = std::env::var_os("KEENSHOT_TEST_MONITOR") else {
            return (primary, monitor_rect(primary).unwrap());
        };
        let (monitor, bounds, fixture): (isize, [i32; 4], isize) =
            serde_json::from_str(value.to_str().unwrap()).expect("invalid KEENSHOT_TEST_MONITOR");
        assert_ne!(monitor, primary, "test monitor must be secondary");
        let screen = monitor_rect(monitor).unwrap();
        let RECT {
            left,
            top,
            right,
            bottom,
        } = screen;
        assert_eq!([left, top, right, bottom], bounds, "test monitor moved");
        let hwnd = HWND(fixture as *mut c_void);
        let mut area = RECT::default();
        // SAFETY: a stale window handle fails these queries; area is writable.
        unsafe {
            assert!(IsWindowVisible(hwnd).as_bool(), "test fixture is gone");
            GetWindowRect(hwnd, &mut area).unwrap();
        }
        assert_eq!((area.left, area.top), (left, top));
        assert!(area.right >= left + 1470 && area.right <= right);
        assert!(area.bottom >= (top + 1170).min(bottom) && area.bottom <= bottom);
        assert!(area.bottom >= top + 500);
        // A short display may leave rows below the backdrop outside the desktop, never on a neighbour.
        for other in Monitor::enumerate().unwrap() {
            let id = other.as_raw_hmonitor() as isize;
            if id != monitor {
                let r = monitor_rect(id).unwrap();
                assert!(
                    r.right <= left
                        || r.left >= left + 1470
                        || r.bottom <= top
                        || r.top >= top + 1170,
                    "backdrop would cross onto another monitor"
                );
            }
        }
        (monitor, screen)
    }

    #[test]
    fn a_shot_is_told_black_on_the_part_kept() {
        // A white screen with a protected window, black, from (100, 50) to (300, 150).
        let mut screen = RgbaImage::from_pixel(400, 200, image::Rgba([255, 255, 255, 255]));
        for (x, y, pixel) in screen.enumerate_pixels_mut() {
            if (100..300).contains(&x) && (50..150).contains(&y) {
                *pixel = image::Rgba([0, 0, 0, 255]);
            }
        }
        assert!(!black_in(&screen, WHOLE));
        assert!(black_in(&screen, (120, 60, 280, 140)));
        assert!(!black_in(&screen, (0, 0, 200, 100)));
    }

    #[test]
    fn both_methods_give_the_requested_area() {
        for method in [Method::Fast, Method::Compatible] {
            let (monitor, _) = test_monitor();
            let start = std::time::Instant::now();
            let (shot, notice) =
                shot(Target::Monitor(monitor, (100, 50, 700, 500)), false, method).unwrap();
            println!(
                "{method:?} 600x450: {:.1} ms",
                start.elapsed().as_secs_f64() * 1000.0
            );
            assert_eq!(shot.dimensions(), (600, 450));
            assert_eq!(notice, None, "the shot is all black");
        }
    }

    #[test]
    fn the_frame_crop_stays_inside_the_picture() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        // Invisible resize borders around the visible frame.
        assert_eq!(
            frame_crop(rect(10, 20, 130, 110), rect(17, 20, 123, 103), 120, 90),
            (7, 0, 106, 83)
        );
        // No frame from DWM.
        assert_eq!(
            frame_crop(rect(10, 20, 130, 110), RECT::default(), 120, 90),
            (0, 0, 120, 90)
        );
        // A frame in physical pixels against a rectangle and a picture scaled to 150 %, met on a window.
        assert_eq!(
            frame_crop(
                rect(609, -474, 834, 498),
                rect(913, -711, 1251, 747),
                225,
                972
            ),
            (0, 0, 225, 972)
        );
    }

    #[test]
    fn a_black_image_is_told_apart() {
        assert!(black(&RgbaImage::from_pixel(
            4,
            4,
            image::Rgba([0, 0, 0, 255])
        )));
        assert!(
            black(&RgbaImage::from_pixel(4, 4, image::Rgba([9, 9, 9, 0]))),
            "transparent counts as black"
        );
        let mut image = RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 0, 255]));
        image.put_pixel(3, 3, image::Rgba([1, 0, 0, 255]));
        assert!(!black(&image));
        // A protected window shot with the light frame DWM draws around it and a pixel of a rounded corner.
        let mut framed = RgbaImage::from_pixel(40, 30, image::Rgba([200, 200, 200, 255]));
        image::imageops::replace(
            &mut framed,
            &RgbaImage::from_pixel(38, 28, image::Rgba([0, 0, 0, 255])),
            1,
            1,
        );
        framed.put_pixel(4, 3, image::Rgba([47, 47, 47, 102]));
        assert!(
            black(&framed),
            "the frame of a protected window is left out"
        );
        framed.put_pixel(20, 15, image::Rgba([0, 0, 1, 255]));
        assert!(!black(&framed), "content inside the frame counts");
    }
}
