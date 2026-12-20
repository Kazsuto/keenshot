//! The capture modes: area (once traced), full screen, previous area, window, timer; and the desktop
//! icons, hidden for a capture or on demand. Each one ends in `deliver`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use image::RgbaImage;
use serde::Deserialize;
use tauri::{AppHandle, Emitter, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};

use crate::capture::{self, Notice, Rect, Target, WHOLE};
use crate::settings::{self, Settings};
use crate::style::Dress;
use crate::{shell, surfaces, thumbs};

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Fullscreen,
    Previous,
    Window,
    Timer,
    /// Shows or hides the desktop icons.
    Icons,
}

/// What a capture does once taken: what the settings want, or one action a link asked for (or Ctrl, a copy).
#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Then {
    Settings,
    Copy,
    Save,
    Annotate,
    Pin,
    /// The text read in the shot, copied; no thumbnail, file or history entry.
    Text,
    /// Handed to the agent waiting for an interactive capture (`agent.rs`); never asked by a page or a link.
    #[serde(skip_deserializing)]
    Agent,
}

/// What the next capture of a selection or of the window picker does, set when one opens.
static THEN: Mutex<Then> = Mutex::new(Then::Settings);

/// The selection or window picker about to open delivers its capture as `then` says. An agent's pending capture keeps
/// its way through the bar's Text switch and the window grid the bar opens.
pub fn expect(then: Then) {
    // Read before taking `THEN`: `agent::abandoned` takes its own lock, then `THEN`.
    let waiting = crate::agent::waiting();
    let mut expected = THEN.lock().unwrap();
    if *expected != Then::Agent || !waiting {
        *expected = then;
    }
}

/// What the capture of the selection or window picker does; Ctrl held at the capture only copies it, unless an agent
/// waits for it: its image never goes to the clipboard.
pub fn then(copy_only: bool) -> Then {
    let expected = std::mem::replace(&mut *THEN.lock().unwrap(), Then::Settings);
    if copy_only && expected != Then::Agent {
        Then::Copy
    } else {
        expected
    }
}

/// True while the next capture of the selection or window picker goes to an agent.
pub fn for_agent() -> bool {
    *THEN.lock().unwrap() == Then::Agent
}

/// The next capture no longer goes to an agent: it gave up on it.
pub fn forget_agent() {
    let mut expected = THEN.lock().unwrap();
    if *expected == Then::Agent {
        *expected = Then::Settings;
    }
}

/// The monitor, rectangle and scale of the last area captured.
static LAST: Mutex<Option<(isize, Rect, f64)>> = Mutex::new(None);
/// The countdown running, 0 when none.
static COUNTDOWN: AtomicU64 = AtomicU64::new(0);
static COUNTDOWNS: AtomicU64 = AtomicU64::new(0);
/// True while KeenShot hides the desktop icons for a capture.
static ICONS_HIDDEN: Mutex<bool> = Mutex::new(false);

/// Runs a mode off the thread of a shortcut handler, which must not block and must not create windows.
/// `plain`: Shift was held, the capture leaves without the preset of every capture. `then` is what the previous area
/// or the window picked does, what the settings want for the other modes.
pub fn spawn(app: &AppHandle, mode: Mode, plain: bool, then: Then) {
    let app = app.clone();
    thread::spawn(move || {
        if let Err(error) = run(&app, mode, plain, then) {
            eprintln!("{mode:?}: {error}");
        }
    });
}

fn run(app: &AppHandle, mode: Mode, plain: bool, then: Then) -> Result<(), String> {
    crate::commands::trace(format_args!("mode {mode:?} plain={plain}"));
    match mode {
        Mode::Fullscreen => fullscreen(app, plain),
        Mode::Previous => previous(app, plain, then),
        Mode::Window => surfaces::open_windows(app, then).map_err(crate::text),
        Mode::Timer => timer(app, plain),
        Mode::Icons => {
            shell::show_icons(!shell::icons_shown());
            Ok(())
        }
    }
}

/// The route of the tray menu, which shows the icons entry by what it will do and the timer's duration.
pub fn tray_route(app: &AppHandle) -> String {
    let update = crate::updates::available()
        .map(|update| format!("&update={}", update.version))
        .unwrap_or_default();
    format!(
        "menu&icons={}&timer={}&recording={}{update}",
        shell::icons_shown() as u8,
        settings::get(app).timer,
        crate::record::busy() as u8
    )
}

/// Hides the desktop icons for a capture when the settings ask for it. `settle` waits for the desktop
/// to repaint, for a shot taken at once.
pub fn hide_icons(settings: &Settings, settle: bool) {
    if settings.hide_icons && update_icons(true, false) && settle {
        thread::sleep(Duration::from_millis(150));
    }
}

/// A selection can end while the preference is being written. Recheck it under
/// the same lock as restoration so a late reply cannot leave the desktop hidden.
pub fn selection_icons(hide: bool) {
    update_icons(hide, true);
}

/// Shows the desktop icons again if a capture hid them.
pub fn restore_icons() {
    update_icons(false, false);
}

fn update_icons(hide: bool, selecting: bool) -> bool {
    let mut owned = ICONS_HIDDEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if selecting && !surfaces::selecting() {
        return false;
    }
    #[cfg(not(test))]
    let (shown, show) = (shell::icons_shown, shell::show_icons);
    #[cfg(test)]
    let (shown, show) = {
        static VISIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
        (
            || VISIBLE.load(Ordering::SeqCst),
            |value| {
                eprintln!("fixture icons visible {value}");
                VISIBLE.store(value, Ordering::SeqCst)
            },
        )
    };
    if icon_change(&mut owned, hide, shown) {
        show(!hide);
        return true;
    }
    false
}

fn icon_change(owned: &mut bool, hide: bool, shown: impl FnOnce() -> bool) -> bool {
    if hide == *owned {
        return false;
    }
    let change = hide == shown();
    *owned = change && hide;
    change
}

/// A shot leaves here: debug copy, message about a black shot, then dressed as `how` says and what the
/// settings want after a capture, or what `then` asks: only copied or saved, opened in the editor, pinned, its text
/// copied. `plain`: Shift was held.
pub fn deliver(
    app: &AppHandle,
    image: RgbaImage,
    scale: f64,
    then: Then,
    notice: Option<Notice>,
    how: Dress,
    plain: bool,
) {
    crate::commands::trace(format_args!(
        "deliver {}x{} {notice:?} {then:?} {how:?}",
        image.width(),
        image.height()
    ));
    // Debug builds only: KEENSHOT_DEV_SAVE=<folder> also writes the shot there, to look at it.
    if cfg!(debug_assertions) {
        if let Some(folder) = std::env::var_os("KEENSHOT_DEV_SAVE") {
            if let Err(error) = image.save(std::path::Path::new(&folder).join("capture.png")) {
                eprintln!("dev save: {error}");
            }
        }
    }
    tell(app, notice);
    let opened = match then {
        Then::Agent => {
            crate::agent::delivered(image, notice);
            Ok(())
        }
        Then::Annotate => crate::editor::open_capture(app, image, scale, how == Dress::Plain),
        Then::Pin => {
            let image = crate::output::finish(image, scale, &settings::get(app));
            crate::pins::open(
                app,
                crate::editor::Image::Raw(std::sync::Arc::new(image)),
                surfaces::source(),
            )
        }
        Then::Text => {
            copy_text(app, &image, plain);
            Ok(())
        }
        _ => {
            thumbs::push(app, image, scale, then, how);
            Ok(())
        }
    };
    if let Err(error) = opened {
        eprintln!("deliver {then:?}: {error}");
    }
}

/// Copies the text of an image, a QR code's first, and says how it went, offering to open the one web address it
/// holds. `invert` (Shift held) flips the setting that keeps line breaks.
pub fn copy_text(app: &AppHandle, image: &RgbaImage, invert: bool) {
    let settings = settings::get(app);
    let read = match crate::ocr::qr(image) {
        Some(code) => Ok(code.lines().map(String::from).collect()),
        None => crate::ocr::lines(image, settings.text_language.as_deref()),
    };
    let lines: Vec<String> = match read {
        Err(error) if error == crate::ocr::NO_LANGUAGE => {
            return surfaces::toast(app, "noOcrLanguage")
        }
        Err(error) => {
            eprintln!("read text: {error}");
            return surfaces::toast(app, "noText");
        }
        Ok(lines) if lines.is_empty() => return surfaces::toast(app, "noText"),
        Ok(lines) => lines,
    };
    let text = lines.join(if settings.text_lines != invert {
        "\n"
    } else {
        " "
    });
    if let Err(error) = shell::copy_text(&text) {
        return eprintln!("copy text: {error}");
    }
    match crate::ocr::link(&text) {
        Some(link) => surfaces::toast_link(app, link),
        None => surfaces::toast_lines(app, lines.len()),
    }
}

/// Says that a shot came out black.
fn tell(app: &AppHandle, notice: Option<Notice>) {
    match notice {
        Some(Notice::Retried) => surfaces::toast(app, "retried"),
        Some(Notice::Black) => surfaces::toast(app, "black"),
        None => {}
    }
}

/// Counts `seconds` down, then runs `capture`, on a thread of its own; nothing but the desktop icons coming
/// back when the countdown is cancelled. The selection is over already.
pub fn delayed(
    app: &AppHandle,
    seconds: u8,
    capture: impl FnOnce(&AppHandle) -> Result<(), String> + Send + 'static,
) {
    let app = app.clone();
    thread::spawn(move || {
        crate::commands::trace(format_args!("delay {seconds} s"));
        let result = match count_down(&app, seconds) {
            true => capture(&app),
            false => {
                restore_icons();
                crate::agent::abandoned(bridge::Code::Cancelled, "the countdown was cancelled");
                Ok(())
            }
        };
        if let Err(error) = result {
            eprintln!("delayed capture: {error}");
            crate::agent::abandoned(bridge::Code::Failed, &error);
        }
    });
}

/// The selection ends, then the screen of `overlay` (`rect` of it, or `WHOLE`) is shot as it is after `seconds`
/// of countdown: a delay is there to show what changed meanwhile, even with the screen frozen.
fn after(
    app: &AppHandle,
    overlay: &WebviewWindow,
    seconds: u8,
    rect: Rect,
    cursor: bool,
    plain: bool,
    then: Then,
) -> Result<(), String> {
    let target = (
        surfaces::monitor_of(overlay)?,
        overlay.scale_factor().map_err(crate::text)?,
    );
    surfaces::end_selection(app).map_err(crate::text)?;
    delayed(app, seconds, move |app| {
        shoot(app, target, rect, cursor, plain, then)
    });
    Ok(())
}

/// Captures the area traced on `overlay`, in physical pixels of its screen. `copy_only` (Ctrl held at
/// the release) only copies the shot; `plain` (Shift held) leaves it without the preset of every capture.
/// With the screen frozen, the shot is cut from what the overlay showed, unless `delay` seconds come first.
pub fn area(
    app: &AppHandle,
    overlay: &WebviewWindow,
    rect: Rect,
    copy_only: bool,
    plain: bool,
    delay: u8,
) -> Result<(), String> {
    let then = then(copy_only);
    if delay > 0 {
        return after(app, overlay, delay, rect, false, plain, then);
    }
    let (x, y, width, height) = (rect.0, rect.1, rect.2 - rect.0, rect.3 - rect.1);
    let frozen = surfaces::take_frozen(overlay.label());
    // The overlays are excluded from captures: no need to wait for them to hide.
    surfaces::end_selection(app).map_err(crate::text)?;
    let monitor = surfaces::monitor_of(overlay)?;
    let scale = overlay.scale_factor().map_err(crate::text)?;
    let start = std::time::Instant::now();
    let shot = match frozen {
        Some((image, notice)) => {
            let (w, h) = (
                width.min(image.width().saturating_sub(x)),
                height.min(image.height().saturating_sub(y)),
            );
            Ok((
                image::imageops::crop_imm(&*image, x, y, w, h).to_image(),
                notice,
            ))
        }
        None => surfaces::with_surfaces_shown(app, &[monitor], || {
            capture::shot(
                Target::Monitor(monitor, rect),
                false,
                settings::get(app).method,
            )
        }),
    };
    restore_icons();
    // An editor that asked for this capture shows again, even without it.
    let (image, notice) = shot.inspect_err(|_| crate::editor::selection_over(app))?;
    crate::commands::trace(format_args!(
        "selection_capture {} {}x{} {:.1} ms",
        overlay.label(),
        image.width(),
        image.height(),
        start.elapsed().as_secs_f64() * 1000.0
    ));
    // The previous area stays the user's own.
    if then != Then::Agent {
        *LAST.lock().unwrap() = Some((monitor, rect, scale));
    }
    if surfaces::to_editor() {
        tell(app, notice);
        if let Some(label) = crate::editor::take_target() {
            return crate::editor::add_capture(app, &label, image, scale);
        }
        return crate::editor::open_capture(app, image, scale, plain);
    }
    let how = Dress::of(&settings::get(app), plain, false);
    deliver(app, image, scale, then, notice, how, plain);
    Ok(())
}

/// Captures the whole screen of `overlay`, clicked in the bar's Screen mode: what it showed when the screen is
/// frozen, else the screen now, with the pointer if the settings want it. `copy_only`, `plain` and `delay` as for `area`.
pub fn screen(
    app: &AppHandle,
    overlay: &WebviewWindow,
    copy_only: bool,
    plain: bool,
    delay: u8,
) -> Result<(), String> {
    if delay > 0 {
        return after(
            app,
            overlay,
            delay,
            WHOLE,
            settings::get(app).cursor,
            plain,
            then(copy_only),
        );
    }
    let frozen = surfaces::take_frozen(overlay.label());
    surfaces::end_selection(app).map_err(crate::text)?;
    let monitor = surfaces::monitor_of(overlay)?;
    let scale = overlay.scale_factor().map_err(crate::text)?;
    let settings = settings::get(app);
    let shot = match frozen {
        Some((image, notice)) => Ok((Arc::unwrap_or_clone(image), notice)),
        None => surfaces::with_surfaces_shown(app, &[monitor], || {
            capture::shot(
                Target::Monitor(monitor, WHOLE),
                settings.cursor,
                settings.method,
            )
        }),
    };
    restore_icons();
    let (image, notice) = shot?;
    crate::commands::trace(format_args!(
        "screen_capture {} {}x{}",
        overlay.label(),
        image.width(),
        image.height()
    ));
    deliver(
        app,
        image,
        scale,
        then(copy_only),
        notice,
        Dress::of(&settings, plain, false),
        plain,
    );
    Ok(())
}

/// The screen under the pointer: its monitor (`HMONITOR`) and its scale.
pub(crate) fn screen_under_pointer(app: &AppHandle) -> Result<(isize, f64), String> {
    let cursor = app.cursor_position().map_err(crate::text)?;
    let point = POINT {
        x: cursor.x as i32,
        y: cursor.y as i32,
    };
    // SAFETY: takes a POINT by value and returns a handle, never null with MONITOR_DEFAULTTONEAREST.
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) }.0 as isize;
    let scale = app
        .monitor_from_point(cursor.x, cursor.y)
        .ok()
        .flatten()
        .map_or(1.0, |monitor| monitor.scale_factor());
    Ok((monitor, scale))
}

/// Captures `rect` (physical pixels, `WHOLE` for all of it) of a screen without a selection, with the
/// pointer if `cursor`, and delivers it as `then` says. A part of the screen becomes the previous area.
pub fn shoot(
    app: &AppHandle,
    (monitor, scale): (isize, f64),
    rect: Rect,
    cursor: bool,
    plain: bool,
    then: Then,
) -> Result<(), String> {
    // An open selection owns the screens: this shot would name its source and bring the icons it hid back.
    // ponytail: a countdown ending over a selection started meanwhile loses its shot; queue it if that matters.
    if surfaces::selecting() {
        return Err("a selection is open".into());
    }
    let settings = settings::get(app);
    surfaces::set_source(shell::foreground());
    hide_icons(&settings, true);
    let shot = surfaces::with_surfaces_shown(app, &[monitor], || {
        capture::shot(Target::Monitor(monitor, rect), cursor, settings.method)
    });
    restore_icons();
    let (image, notice) = shot?;
    if rect != WHOLE && then != Then::Agent {
        *LAST.lock().unwrap() = Some((monitor, rect, scale));
    }
    deliver(
        app,
        image,
        scale,
        then,
        notice,
        Dress::of(&settings, plain, false),
        plain,
    );
    Ok(())
}

/// Captures the whole screen under the pointer, with the pointer if the settings want it.
fn fullscreen(app: &AppHandle, plain: bool) -> Result<(), String> {
    shoot(
        app,
        screen_under_pointer(app)?,
        WHOLE,
        settings::get(app).cursor,
        plain,
        Then::Settings,
    )
}

/// Captures the last area again, without a selection; says so when there is none yet.
// ponytail: kept in memory only; write it to the settings if it should outlive a restart.
pub fn previous(app: &AppHandle, plain: bool, then: Then) -> Result<(), String> {
    let Some((monitor, rect, scale)) = *LAST.lock().unwrap() else {
        surfaces::toast(app, "noPrevious");
        return Ok(());
    };
    shoot(app, (monitor, scale), rect, false, plain, then)
}

/// Counts down the seconds of the settings on screen, then captures the screen under the pointer.
/// Escape, a click on the countdown or the timer again cancels it.
fn timer(app: &AppHandle, plain: bool) -> Result<(), String> {
    if cancel_timer(app) {
        return Ok(());
    }
    if surfaces::selecting() {
        return Err("a selection is open".into());
    }
    match count_down(app, settings::get(app).timer) {
        true => fullscreen(app, plain),
        false => Ok(()),
    }
}

/// Counts `seconds` down on screen, the timer's way; false when Escape, a click on the countdown or
/// `cancel_timer` stopped it, or when it could not start. Blocks until then.
pub fn count_down(app: &AppHandle, seconds: u8) -> bool {
    let id = COUNTDOWNS.fetch_add(1, Ordering::SeqCst) + 1;
    // One countdown at a time, and none during a scrolling capture: each holds Escape, and whichever ended
    // first would take it from the other; a second countdown would also cancel the first.
    if crate::scroll::busy()
        || COUNTDOWN
            .compare_exchange(0, id, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
    {
        eprintln!("countdown: another countdown or a scrolling capture is in progress");
        return false;
    }
    if let Err(error) = surfaces::open_countdown(app, seconds) {
        eprintln!("countdown: {error}");
    }
    let escape = app
        .global_shortcut()
        .on_shortcut("Escape", |app, _, event| {
            if event.state() == ShortcutState::Pressed {
                let app = app.clone();
                thread::spawn(move || cancel_timer(&app));
            }
        });
    if let Err(error) = escape {
        eprintln!("timer escape: {error}");
    }
    for left in (1..=seconds).rev() {
        let _ = app.emit("countdown:tick", left);
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(50));
            if COUNTDOWN.load(Ordering::SeqCst) != id {
                return false;
            }
        }
    }
    if COUNTDOWN
        .compare_exchange(id, 0, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return false;
    }
    end_countdown(app);
    true
}

/// True while a countdown runs, the timer's or a recording's.
pub fn counting() -> bool {
    COUNTDOWN.load(Ordering::SeqCst) != 0
}

/// Stops the countdown running, if any; true when there was one.
pub fn cancel_timer(app: &AppHandle) -> bool {
    let running = COUNTDOWN.swap(0, Ordering::SeqCst) != 0;
    if running {
        end_countdown(app);
    }
    running
}

fn end_countdown(app: &AppHandle) {
    let _ = app.global_shortcut().unregister("Escape");
    surfaces::close(app, "countdown");
}

#[cfg(test)]
mod tests {
    use super::icon_change;

    #[test]
    fn only_restore_icons_hidden_by_this_capture() {
        let mut owned = false;
        assert!(!icon_change(&mut owned, true, || false));
        assert!(!icon_change(&mut owned, false, || false));
        assert!(icon_change(&mut owned, true, || true));
        assert!(icon_change(&mut owned, false, || false));
        assert!(icon_change(&mut owned, true, || true));
        assert!(!icon_change(&mut owned, false, || true));
        assert!(!owned);
    }
}
