//! Scrolling capture: an area of a screen, captured again and again while its content scrolls under it, by
//! hand or by KeenShot's own wheel, its frames sewn into one image. Each frame is matched against the last one
//! row by row: the rows that stayed put (a fixed header or footer) are left out, the shift of the others tells
//! how far the content moved, and the rows that came in are added. A sideways scroll is the same, the frames
//! turned a quarter. The frames come from Windows Graphics Capture without the pointer, and KeenShot's own
//! surfaces (the dimmed screens, the preview, the control bar) are left out of them.

use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use image::{imageops, GenericImageView, ImageBuffer, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL, MOUSEINPUT,
};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::capture::Rect;
use crate::modes::{self, Then};
use crate::record::{first_frame, take_new, Grab};
use crate::style::Dress;
use crate::{settings, surfaces};

/// Past this length, in pixels along the scroll, the image is long: WebP cannot hold it and many applications
/// shrink it. The capture says so.
const LONG: usize = 16_000;
/// The image stops growing here, and says so: about 250 MB for a 1920-pixel-wide area.
const LIMIT: usize = 32_000;
/// Rows that must match, at least, for a shift to be believed.
const MATCHED: usize = 8;
/// The automatic scroll: one notch of the wheel this often, and it ends the capture once that many notches
/// in a row moved nothing.
const NOTCH_EVERY: Duration = Duration::from_millis(200);
const STILL_NOTCHES: u32 = 8;
/// The width of the preview's box, in logical pixels; its height is the area's.
const PREVIEW_WIDTH: f64 = 180.0;
/// How often the loop looks for orders and the latest frame; the screen sends no frame faster.
const TICK: Duration = Duration::from_millis(30);

/// What the control bar, the shortcuts and Enter or Escape ask of the capture.
#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    Done,
    Cancel,
    /// Starts or stops the automatic scroll down.
    Auto,
    /// Starts or stops the automatic scroll to the right.
    AutoSideways,
}

/// What the control bar and the preview show.
#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub running: bool,
    /// The image so far, in pixels.
    pub width: u32,
    pub height: u32,
    /// The automatic scroll runs: down, or `sideways`.
    pub auto: bool,
    pub sideways: bool,
    /// Longer than `LONG`; `full`: `LIMIT` reached, nothing more is added.
    pub long: bool,
    pub full: bool,
    /// Bumped each time the preview changes: the overlay asks for it then, not at every new row.
    pub previewed: u32,
}

/// A capture to start: a rectangle of a monitor (`HMONITOR`), in physical pixels of that monitor.
#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub monitor: isize,
    pub rect: Rect,
    pub scale: f64,
    pub then: Then,
    /// The automatic scroll starts at once.
    pub auto: bool,
}

struct Live {
    orders: mpsc::Sender<Order>,
    state: State,
    /// The image so far, fit to the preview's box, as width and height (little-endian `u32`) then RGBA.
    preview: Vec<u8>,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

/// True from the start of a scrolling capture until its image leaves.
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

pub fn preview() -> Vec<u8> {
    LIVE.lock()
        .unwrap()
        .as_ref()
        .map(|live| live.preview.clone())
        .unwrap_or_default()
}

pub fn act(order: Order) {
    crate::commands::trace(format_args!("scroll {order:?}"));
    if let Some(live) = LIVE.lock().unwrap().as_ref() {
        let _ = live.orders.send(order);
    }
}

/// The shortcut: ends the capture in progress, or opens the selection of the area to scroll.
pub fn toggle(app: &AppHandle) {
    if busy() {
        return act(Order::Done);
    }
    if let Err(error) =
        surfaces::toggle_overlays(app, surfaces::Start::Scroll, crate::modes::Then::Settings)
    {
        eprintln!("scrolling capture: {error}");
    }
}

/// Starts the capture of `request`: the screens dim around the area and let the wheel through to it, the
/// control bar opens, and the frames are sewn on a thread of its own until Done or Cancel.
pub fn start(app: &AppHandle, request: Request, overlay: Option<String>) -> Result<(), String> {
    let (orders, inbox) = mpsc::channel();
    {
        let mut live = LIVE.lock().unwrap();
        // A countdown holds Escape, as this capture does: whichever ended first would take it from the other.
        if live.is_some() || crate::record::busy() || modes::counting() {
            return Err("a capture is in progress".into());
        }
        *live = Some(Live {
            orders: orders.clone(),
            state: State {
                running: true,
                ..Default::default()
            },
            preview: Vec::new(),
        });
    }
    crate::commands::trace(format_args!("scroll start {request:?}"));
    surfaces::start_scrolling(app, request.monitor, request.rect, overlay);
    // Enter starts or stops the automatic scroll, Escape cancels, while the capture runs.
    for (keys, order) in [("Enter", Order::Auto), ("Escape", Order::Cancel)] {
        let orders = orders.clone();
        let taken = app.global_shortcut().on_shortcut(keys, move |_, _, event| {
            if event.state() == ShortcutState::Pressed {
                let _ = orders.send(order);
            }
        });
        if let Err(error) = taken {
            eprintln!("scrolling {keys}: {error}");
        }
    }
    if request.auto {
        let _ = orders.send(Order::Auto);
    }
    let app = app.clone();
    thread::spawn(move || {
        // A panic still releases Enter and Escape, which stay taken system-wide otherwise.
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&app, &request, &inbox)))
                .unwrap_or_else(|_| Err("the capture thread panicked".into()));
        for keys in ["Enter", "Escape"] {
            let _ = app.global_shortcut().unregister(keys);
        }
        *LIVE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        LIVE.clear_poison();
        let _ = app.emit("scroll:state", State::default());
        surfaces::end_scrolling(&app);
        match result {
            Ok(Some(image)) => {
                let how = Dress::of(&settings::get(&app), false, false);
                modes::deliver(&app, image, request.scale, request.then, None, how, false);
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("scrolling capture: {error}");
                surfaces::toast(&app, "scrollFailed");
            }
        }
    });
    Ok(())
}

fn set_state(app: &AppHandle, state: State, preview: Option<Vec<u8>>) {
    if let Some(live) = LIVE.lock().unwrap().as_mut() {
        live.state = state.clone();
        if let Some(preview) = preview {
            live.preview = preview;
        }
    }
    let _ = app.emit("scroll:state", state);
}

/// Sews frames until Done (the image) or Cancel (nothing).
fn run(
    app: &AppHandle,
    request: &Request,
    orders: &mpsc::Receiver<Order>,
) -> Result<Option<RgbaImage>, String> {
    let (left, top, right, bottom) = request.rect;
    let (width, height) = ((right - left) as usize, (bottom - top) as usize);
    let (grabbing, latest) = Grab::open(request.monitor, request.rect, false, Some(TICK))?;
    let screen = crate::capture::monitor_rect(request.monitor)?;
    let area = (
        screen.left + left as i32,
        screen.top + top as i32,
        screen.left + right as i32,
        screen.top + bottom as i32,
    );
    let preview_box = ((PREVIEW_WIDTH * request.scale) as u32, height as u32);

    let Some(first) = first_frame(&latest) else {
        drop(grabbing);
        return Err("the screen capture did not answer".into());
    };
    let mut seen = first.0;
    // Down and sideways until the content moves one way; then only that one.
    let mut down = Some(Stitch::new(&first.1, width));
    let mut sideways = Some(Stitch::new(
        turned(&first.1, width, height).as_raw(),
        height,
    ));
    let mut state = State {
        running: true,
        width: width as u32,
        height: height as u32,
        ..Default::default()
    };
    set_state(
        app,
        state.clone(),
        Some(preview_of(down.as_ref().unwrap(), false, preview_box)),
    );

    let (mut auto, mut notched, mut still) = (None::<bool>, Instant::now(), 0u32);
    let mut shown = Instant::now();
    let (mut frames, mut busy_for) = (0u32, Duration::ZERO);
    let outcome = loop {
        match orders.recv_timeout(TICK) {
            Ok(Order::Done) => break true,
            Ok(Order::Cancel) => break false,
            Ok(order) => {
                let wanted = order == Order::AutoSideways;
                auto = if auto == Some(wanted) {
                    None
                } else {
                    Some(wanted)
                };
                still = 0;
                state.auto = auto.is_some();
                set_state(app, state.clone(), None);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break false,
        }
        let mut grew = false;
        if let Some((count, frame)) = take_new(&latest, seen) {
            seen = count;
            let started = Instant::now();
            let moved_down = down.as_mut().is_some_and(|stitch| stitch.feed(&frame));
            let moved_sideways = !moved_down
                && sideways
                    .as_mut()
                    .is_some_and(|stitch| stitch.feed(turned(&frame, width, height).as_raw()));
            if moved_down && sideways.is_some() {
                sideways = None;
            } else if moved_sideways && down.is_some() {
                down = None;
                state.sideways = true;
            }
            if moved_down || moved_sideways {
                still = 0;
                grew = true;
            }
            frames += 1;
            busy_for += started.elapsed();
        }
        let stitch = down
            .as_ref()
            .or(sideways.as_ref())
            .expect("one way is always kept");
        let (length, across) = (stitch.rows(), stitch.width);
        let (width, height) = if state.sideways {
            (length, across)
        } else {
            (across, length)
        };
        (state.width, state.height, state.long, state.full) =
            (width as u32, height as u32, length > LONG, stitch.full);
        if grew && shown.elapsed() >= Duration::from_millis(250) {
            shown = Instant::now();
            state.previewed += 1;
            set_state(
                app,
                state.clone(),
                Some(preview_of(stitch, state.sideways, preview_box)),
            );
        } else if grew {
            set_state(app, state.clone(), None);
        }
        // The automatic scroll: one notch at a time, only while the pointer is over the area; it ends the
        // capture when the content stops moving or the image is full.
        if let Some(sideways) = auto {
            if stitch.full || still >= STILL_NOTCHES {
                break true;
            }
            if notched.elapsed() >= NOTCH_EVERY && pointer_in(area) {
                notched = Instant::now();
                still += 1;
                wheel(sideways);
            }
        }
    };
    drop(grabbing);
    crate::commands::trace(format_args!(
        "scroll end {}x{} after {frames} frames of {seen} grabbed, {:.0} ms each",
        state.width,
        state.height,
        busy_for.as_secs_f64() * 1000.0 / frames.max(1) as f64
    ));
    if !outcome {
        return Ok(None);
    }
    let sideways_kept = state.sideways;
    let stitch = down.or(sideways).expect("one way is always kept");
    let image = stitch.image();
    Ok(Some(if sideways_kept {
        imageops::rotate270(&image)
    } else {
        image
    }))
}

/// A frame of BGRA rows turned a quarter clockwise: its columns, left first, become rows, top first.
fn turned(frame: &[u8], width: usize, height: usize) -> RgbaImage {
    let view = ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(width as u32, height as u32, frame)
        .expect("a whole frame");
    imageops::rotate90(&view)
}

/// The image so far fit to `bounds` (physical pixels), never enlarged, as width and height then RGBA.
fn preview_of(stitch: &Stitch, sideways: bool, bounds: (u32, u32)) -> Vec<u8> {
    let rows = stitch.body.len() / (stitch.width * 4);
    let (width, height) = if sideways {
        (rows as f64, stitch.width as f64)
    } else {
        (stitch.width as f64, rows as f64)
    };
    let fit = (bounds.0 as f64 / width)
        .min(bounds.1 as f64 / height)
        .min(1.0);
    let (w, h) = (
        ((width * fit) as u32).max(1),
        ((height * fit) as u32).max(1),
    );
    // About eight stitched rows for each row of the preview are enough (fewer let lines of text show as
    // stripes), so the preview costs the same however long the capture grows: one row in `step` is read, as
    // the start of a row `step` times wider.
    let along = if sideways { w } else { h } as usize;
    let step = (rows / (8 * along)).max(1);
    let taken = rows / step;
    let wide = ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(
        (stitch.width * step) as u32,
        taken as u32,
        &stitch.body[..stitch.width * 4 * step * taken],
    )
    .expect("whole rows");
    let view = wide.view(0, 0, stitch.width as u32, taken as u32);
    let mut small = match sideways {
        true => imageops::rotate270(&imageops::thumbnail(&*view, h, w)),
        false => imageops::thumbnail(&*view, w, h),
    };
    // The frames are BGRA.
    small
        .pixels_mut()
        .for_each(|Rgba([b, _, r, a])| (*b, *r, *a) = (*r, *b, 255));
    crate::style::raw(&small)
}

/// True when the pointer is over the area (left, top, right, bottom in desktop pixels).
fn pointer_in((left, top, right, bottom): (i32, i32, i32, i32)) -> bool {
    let mut point = POINT::default();
    // SAFETY: `point` is a writable POINT.
    unsafe { GetCursorPos(&mut point) }.is_ok()
        && point.x >= left
        && point.x < right
        && point.y >= top
        && point.y < bottom
}

/// One notch of the wheel where the pointer is: down, or to the right when `sideways`.
fn wheel(sideways: bool) {
    let (delta, flags) = if sideways {
        (120i32, MOUSEEVENTF_HWHEEL)
    } else {
        (-120i32, MOUSEEVENTF_WHEEL)
    };
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                mouseData: delta as u32,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    // SAFETY: one INPUT, and its exact size, as SendInput expects.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

/// A row of a frame: its hash, and whether it is all one color, which tells nothing about a shift.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Line {
    hash: u64,
    plain: bool,
}

/// The rows of a frame `width` pixels across, seen only between columns `from` and `to`.
fn lines(frame: &[u8], width: usize, (from, to): (usize, usize)) -> Vec<Line> {
    frame
        .chunks_exact(width * 4)
        .map(|row| {
            let pixels = &row.as_chunks::<4>().0[from..to];
            let hash = pixels.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, pixel| {
                (hash ^ u32::from_le_bytes(*pixel) as u64)
                    .wrapping_mul(0x0100_0000_01b3)
                    .rotate_left(23)
            });
            let plain = pixels.iter().all(|pixel| *pixel == pixels[0]);
            Line { hash, plain }
        })
        .collect()
}

/// The columns, first and past the last, where two frames differ: the ones outside stayed put (the edge of a
/// window, a gutter), and would spoil every row matched under a shift. `None` when the frames are the same.
fn changed_columns(last: &[u8], new: &[u8], width: usize) -> Option<(usize, usize)> {
    let mut band: Option<(usize, usize)> = None;
    for (before, after) in last
        .chunks_exact(width * 4)
        .zip(new.chunks_exact(width * 4))
    {
        let (before, after) = (before.as_chunks::<4>().0, after.as_chunks::<4>().0);
        let Some(first) = before.iter().zip(after).position(|(a, b)| a != b) else {
            continue;
        };
        let end = width
            - before
                .iter()
                .zip(after)
                .rev()
                .position(|(a, b)| a != b)
                .unwrap_or(0);
        band = Some(band.map_or((first, end), |(from, to)| (from.min(first), to.max(end))));
    }
    band
}

/// The shift (rows) that best carries `last` onto `new` between rows `top` and `bottom`: row `i` of `new` shows
/// what row `i + shift` of `last` showed. `None` when no shift matches well enough.
fn best_shift(last: &[Line], new: &[Line], top: usize, bottom: usize) -> Option<i64> {
    let span = (bottom - top) as i64;
    let mut best: Option<(usize, i64)> = None;
    for shift in -(span - 1)..span {
        let from = (top as i64).max(top as i64 - shift) as usize;
        let to = (bottom as i64).min(bottom as i64 - shift) as usize;
        let (mut good, mut bad) = (0usize, 0usize);
        for (index, line) in new.iter().enumerate().take(to).skip(from) {
            let before = last[(index as i64 + shift) as usize];
            match (*line == before, line.plain && before.plain) {
                (true, true) => {}
                (true, false) => good += 1,
                (false, _) => bad += 1,
            }
        }
        let better =
            best.is_none_or(|(most, at)| good > most || (good == most && shift.abs() < at.abs()));
        if good >= MATCHED && bad * 10 <= good && better {
            best = Some((good, shift));
        }
    }
    best.map(|(_, shift)| shift)
}

/// Rows sewn into one image, BGRA, `width` pixels across.
struct Stitch {
    width: usize,
    /// The rows so far, and the rows that stayed at the bottom of the area (a fixed footer), set at the first move.
    body: Vec<u8>,
    footer: Vec<u8>,
    /// The last frame matched.
    last: Vec<u8>,
    /// Where row 0 of that frame lies in the content, and where the body ends, in rows from the first frame's top.
    offset: i64,
    end: i64,
    moved: bool,
    full: bool,
}

impl Stitch {
    fn new(frame: &[u8], width: usize) -> Stitch {
        let end = (frame.len() / (width * 4)) as i64;
        Stitch {
            width,
            body: frame.to_vec(),
            footer: Vec::new(),
            last: frame.to_vec(),
            offset: 0,
            end,
            moved: false,
            full: false,
        }
    }

    fn rows(&self) -> usize {
        (self.body.len() + self.footer.len()) / (self.width * 4)
    }

    /// Takes a frame; true when its content moved, the rows that came in added.
    fn feed(&mut self, frame: &[u8]) -> bool {
        let Some(band) = changed_columns(&self.last, frame, self.width) else {
            return false;
        };
        let (last, new) = (
            lines(&self.last, self.width, band),
            lines(frame, self.width, band),
        );
        let count = new.len();
        let top = (0..count)
            .take_while(|&index| new[index] == last[index])
            .count();
        let bottom = count
            - (0..count)
                .rev()
                .take_while(|&index| new[index] == last[index])
                .count();
        let shift = best_shift(&last, &new, top, bottom);
        self.last = frame.to_vec();
        // Not moved, or not recognized: the content changed in place (a window that lost the focus repaints
        // itself), or jumped further than the area. The next frames are matched against this one; before the
        // first move, it also becomes the start of the image.
        // ponytail: a jump further than the area leaves a gap; tell the user if that shows in practice.
        let Some(shift) = shift.filter(|shift| *shift != 0) else {
            if !self.moved {
                self.body = frame.to_vec();
            }
            return false;
        };
        let row = self.width * 4;
        if !self.moved {
            self.moved = true;
            self.footer = self.body.split_off(bottom * row);
            self.end = bottom as i64;
        }
        self.offset += shift;
        // The rows of this frame past the end of the body, the fixed rows left out.
        let from = (self.end - self.offset).max(top as i64);
        if from < bottom as i64 && !self.full {
            let room = LIMIT.saturating_sub(self.rows());
            let to = (bottom as i64).min(from + room as i64);
            self.full = to < bottom as i64;
            self.body
                .extend_from_slice(&frame[from as usize * row..to as usize * row]);
            self.end = self.offset + to;
        }
        true
    }

    /// The image: the body, then the footer, as RGBA.
    fn image(mut self) -> RgbaImage {
        self.body.append(&mut self.footer);
        crate::capture::opaque_rgba(&mut self.body);
        let rows = self.body.len() / (self.width * 4);
        RgbaImage::from_raw(self.width as u32, rows as u32, self.body).expect("whole rows")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of `rows` rows, 6 pixels wide, each row its own; a few rows of plain white in the middle.
    fn page(rows: usize) -> Vec<[u8; 24]> {
        (0..rows)
            .map(|row| {
                let mut line = [255u8; 24];
                if !(100..106).contains(&row) {
                    for (index, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        *pixel = [
                            (row % 251) as u8,
                            (row / 251) as u8,
                            (index * 40 + row % 7) as u8,
                            255,
                        ];
                    }
                }
                line
            })
            .collect()
    }

    /// What the area shows when the page is scrolled by `offset`: a fixed header, 42 rows of the page, a fixed footer.
    fn frame(page: &[[u8; 24]], offset: usize) -> Vec<u8> {
        let header = (0..10).map(|row| [row as u8 + 1; 24]);
        let footer = (0..8).map(|row| [200 - row as u8; 24]);
        header
            .chain(page[offset..offset + 42].iter().copied())
            .chain(footer)
            .flatten()
            .collect()
    }

    #[test]
    fn frames_of_a_page_scrolled_by_hand_sew_into_the_whole_page_once() {
        let page = page(300);
        let mut stitch = Stitch::new(&frame(&page, 0), 6);
        // Small and large steps, a pause, a step back up, then the bottom of the page.
        for offset in [15, 30, 30, 20, 45, 70, 90, 110, 140, 170, 200, 230, 258] {
            stitch.feed(&frame(&page, offset));
        }
        let expected: Vec<u8> = frame(&page, 0)[..10 * 24]
            .iter()
            .copied()
            .chain(page.iter().flatten().copied())
            .chain(frame(&page, 0)[52 * 24..].iter().copied())
            .collect();
        assert_eq!(stitch.rows(), 10 + 300 + 8);
        assert!(
            stitch.body.iter().chain(&stitch.footer).eq(expected.iter()),
            "every row once, in order"
        );
        assert!(
            !stitch.feed(&frame(&page, 258)),
            "the same frame again moves nothing"
        );
    }

    #[test]
    fn a_strip_that_stays_put_beside_the_content_does_not_hide_its_moves() {
        let page = page(300);
        // A column of its own on the left of each row, the same in every frame, like the edge of a window.
        let strip = |frame: Vec<u8>| -> Vec<u8> {
            frame
                .as_chunks::<24>()
                .0
                .iter()
                .enumerate()
                .flat_map(|(row, line)| {
                    [row as u8 * 3, 7, 9, 255]
                        .into_iter()
                        .chain(line.iter().copied())
                })
                .collect()
        };
        let mut stitch = Stitch::new(&strip(frame(&page, 0)), 7);
        for offset in [15, 30, 60, 90, 120, 150, 180, 210, 240, 258] {
            assert!(
                stitch.feed(&strip(frame(&page, offset))),
                "moved to {offset}"
            );
        }
        assert_eq!(stitch.rows(), 10 + 300 + 8);
    }

    #[test]
    fn the_image_stops_growing_at_the_limit() {
        let page = page(LIMIT + 100);
        let mut stitch = Stitch::new(&frame(&page, 0), 6);
        for offset in (30..page.len() - 42).step_by(30) {
            stitch.feed(&frame(&page, offset));
        }
        assert!(stitch.full, "the limit is said");
        assert_eq!(stitch.rows(), LIMIT);
    }

    #[test]
    fn a_frame_repainted_before_the_first_move_starts_the_image() {
        let page = page(300);
        let mut stitch = Stitch::new(&frame(&page, 0), 6);
        let grey: Vec<u8> = frame(&page, 0).iter().map(|byte| byte / 2).collect();
        assert!(!stitch.feed(&grey), "repainted, not moved");
        assert_eq!(stitch.body, grey);
        let scrolled: Vec<u8> = frame(&page, 20).iter().map(|byte| byte / 2).collect();
        assert!(
            stitch.feed(&scrolled),
            "the move is matched against the repainted frame"
        );
        assert_eq!(stitch.rows(), 10 + 62 + 8);
    }
}
