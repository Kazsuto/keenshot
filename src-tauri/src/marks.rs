//! Clicks and keys drawn into a recording. While a recording runs, low-level hooks note each mouse button
//! pressed and, if the settings ask, each key typed in any application; every frame written then gets a
//! ring where a button went down and, at the bottom, a pill with the keys just pressed. Nothing is kept
//! anywhere else: what the hooks note lives in memory until the recording ends.

use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, GetTextExtentPoint32W, SelectObject,
    SetBkMode, SetTextColor, TextOutW, ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    HDC, HFONT, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WindowFromPoint, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_XBUTTONDOWN,
    WM_XBUTTONUP,
};

use crate::settings::{KeysPosition, Settings};

/// A held key that changes the others.
#[derive(Clone, Copy, PartialEq, PartialOrd, Eq, Ord, Debug)]
enum Modifier {
    Win,
    Ctrl,
    Alt,
    AltGr,
    Shift,
}

impl Modifier {
    fn id(self) -> &'static str {
        match self {
            Modifier::Win => "win",
            Modifier::Ctrl => "ctrl",
            Modifier::Alt => "alt",
            Modifier::AltGr => "altGr",
            Modifier::Shift => "shift",
        }
    }
}

/// The interface's texts, English then French: the names of the keys (`key.<id>`), and the feedback sent to an agent.
static TEXTS: LazyLock<[serde_json::Map<String, serde_json::Value>; 2]> = LazyLock::new(|| {
    let parse = |json: &str| serde_json::from_str(json).expect("the interface's texts are JSON");
    [
        parse(include_str!("../../src/i18n/en.json")),
        parse(include_str!("../../src/i18n/fr.json")),
    ]
});

/// A text of the interface by its key (`editor.notes`), in English or French.
pub fn interface(key: &str, french: bool) -> Option<String> {
    TEXTS[french as usize]
        .get(key)?
        .as_str()
        .map(str::to_string)
}

fn lookup(id: &str, french: bool) -> Option<String> {
    interface(&format!("key.{id}"), french)
}

/// A key's name in the app's language; its id if the text were missing, which a test rules out.
fn label(id: &str, french: bool) -> String {
    lookup(id, french).unwrap_or_else(|| id.to_string())
}

/// The keys shown under a name, by their id in the interface's texts.
const NAMED: [(VIRTUAL_KEY, &str); 12] = [
    (VK_RETURN, "enter"),
    (VK_ESCAPE, "escape"),
    (VK_TAB, "tab"),
    (VK_BACK, "backspace"),
    (VK_DELETE, "delete"),
    (VK_INSERT, "insert"),
    (VK_HOME, "home"),
    (VK_END, "end"),
    (VK_PRIOR, "pageUp"),
    (VK_NEXT, "pageDown"),
    (VK_SNAPSHOT, "printScreen"),
    (VK_APPS, "menu"),
];

/// How long typed keys stay, then how long they take to fade.
const KEYS_HOLD: Duration = Duration::from_millis(1500);
const KEYS_FADE: Duration = Duration::from_millis(300);
/// Typed characters longer than this start a new run.
const RUN: usize = 24;

/// What the pill shows: the keys pressed last, and when. Held modifiers keep it in sight.
#[derive(Default)]
struct Keys {
    held: Vec<Modifier>,
    shown: Vec<String>,
    at: Option<Instant>,
    /// `shown` is a run of typed characters, which the next ones extend.
    typing: bool,
    /// Every key shows, not only the combinations.
    all: bool,
    /// The names are in French.
    french: bool,
}

impl Keys {
    /// Ctrl, Alt or Win is held: the next key makes a combination.
    fn combining(&self) -> bool {
        self.held
            .iter()
            .any(|held| matches!(held, Modifier::Win | Modifier::Ctrl | Modifier::Alt))
    }

    fn show(&mut self, key: Option<String>, now: Instant) {
        self.shown = self
            .held
            .iter()
            .map(|held| label(held.id(), self.french))
            .chain(key)
            .collect();
        (self.at, self.typing) = (Some(now), false);
    }

    /// A modifier goes down or up.
    fn modifier(&mut self, modifier: Modifier, down: bool, now: Instant) {
        match down {
            true if !self.held.contains(&modifier) => {
                self.held.push(modifier);
                self.held.sort();
                // Shift and AltGr in the middle of typed text make its next character, not a key of their own.
                let typing =
                    self.typing && self.at.is_some_and(|at| now.duration_since(at) < KEYS_HOLD);
                let writes = matches!(modifier, Modifier::Shift | Modifier::AltGr) && typing;
                if (self.all && !writes) || self.combining() {
                    self.show(None, now);
                }
            }
            true => {}
            false => {
                self.held.retain(|held| *held != modifier);
                // The fade starts from the release.
                if self.at.is_some() && !self.typing {
                    self.at = Some(now);
                }
            }
        }
    }

    /// Another key goes down: `text` is its name, `typed` when it writes a character.
    fn key(&mut self, text: String, typed: bool, now: Instant) {
        if self.combining() || (self.all && !typed) {
            return self.show(Some(text), now);
        }
        if !self.all {
            return;
        }
        let recent = self.at.is_some_and(|at| now.duration_since(at) < KEYS_HOLD);
        match self.shown.last_mut() {
            Some(run) if self.typing && recent && run.chars().count() < RUN => run.push_str(&text),
            _ => self.shown = vec![text],
        }
        (self.at, self.typing) = (Some(now), true);
    }

    /// Nothing shows until the next key; held modifiers stay held.
    fn forget(&mut self) {
        (self.shown, self.at, self.typing) = (Vec::new(), None, false);
    }

    /// 1 while in sight, down to 0 as it fades.
    fn opacity(&self, now: Instant) -> f64 {
        let Some(at) = self.at else { return 0.0 };
        if !self.typing && !self.held.is_empty() {
            return 1.0;
        }
        let gone = now.saturating_duration_since(at).saturating_sub(KEYS_HOLD);
        1.0 - (gone.as_secs_f64() / KEYS_FADE.as_secs_f64()).min(1.0)
    }
}

struct Click {
    at: Instant,
    up: Option<Instant>,
    /// Physical pixels of the virtual screen.
    x: i32,
    y: i32,
}

/// What the hooks note. `None` while no recording listens.
struct Input {
    clicks: Vec<Click>,
    keys: Keys,
    /// The left Ctrl that Windows sends before AltGr on the layouts that have it.
    fake_ctrl: bool,
}

static INPUT: Mutex<Option<Input>> = Mutex::new(None);

/// What the hooks note, even after a panic poisoned the lock: a panic in a hook would abort the app.
fn input() -> MutexGuard<'static, Option<Input>> {
    INPUT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The scan code of the left Ctrl that comes with AltGr.
const ALTGR_CTRL: u32 = 0x21D;

/// The window under a point belongs to KeenShot (the control bar): its clicks stay out of the video.
fn ours(point: POINT) -> bool {
    let mut process = 0;
    // SAFETY: `process` is a writable u32; WindowFromPoint takes a POINT by value.
    unsafe { GetWindowThreadProcessId(WindowFromPoint(point), Some(&mut process)) };
    // SAFETY: no argument.
    process == unsafe { GetCurrentProcessId() }
}

unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for `code >= 0`, `lparam` points to the MSLLHOOKSTRUCT Windows passes for this call.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let now = Instant::now();
        let message = wparam.0 as u32;
        if let Some(input) = input().as_mut() {
            match message {
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
                    if !ours(info.pt) =>
                {
                    input
                        .clicks
                        .retain(|click| now.duration_since(click.at) < Duration::from_secs(30));
                    input.clicks.push(Click {
                        at: now,
                        up: None,
                        x: info.pt.x,
                        y: info.pt.y,
                    });
                }
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => {
                    if let Some(click) = input
                        .clicks
                        .iter_mut()
                        .rev()
                        .find(|click| click.up.is_none())
                    {
                        click.up = Some(now);
                    }
                }
                _ => {}
            }
        }
    }
    // SAFETY: passes this hook's own arguments on, as Windows expects.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for `code >= 0`, `lparam` points to the KBDLLHOOKSTRUCT Windows passes for this call.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if let Some(input) = input().as_mut() {
            note_key(input, info.vkCode, info.scanCode, down, Instant::now());
        }
    }
    // SAFETY: passes this hook's own arguments on, as Windows expects.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn note_key(input: &mut Input, vk: u32, scan: u32, down: bool, now: Instant) {
    let key = VIRTUAL_KEY(vk as u16);
    let modifier = match key {
        VK_LCONTROL if scan == ALTGR_CTRL => {
            input.fake_ctrl = down;
            return;
        }
        VK_LCONTROL | VK_RCONTROL => Modifier::Ctrl,
        VK_RMENU if input.fake_ctrl || input.keys.held.contains(&Modifier::AltGr) => {
            Modifier::AltGr
        }
        VK_LMENU | VK_RMENU => Modifier::Alt,
        VK_LSHIFT | VK_RSHIFT => Modifier::Shift,
        VK_LWIN | VK_RWIN => Modifier::Win,
        _ => {
            if down {
                if let Some((text, typed)) = name(key, scan, &input.keys) {
                    input.keys.key(text, typed, now);
                }
            }
            return;
        }
    };
    input.keys.modifier(modifier, down, now);
}

/// The name a key shows under, and whether it types a character.
fn name(key: VIRTUAL_KEY, scan: u32, keys: &Keys) -> Option<(String, bool)> {
    let named = |text: &str| Some((text.to_string(), false));
    if let Some((_, id)) = NAMED.iter().find(|(named, _)| *named == key) {
        return Some((label(id, keys.french), false));
    }
    match key {
        VK_LEFT => named("←"),
        VK_UP => named("↑"),
        VK_RIGHT => named("→"),
        VK_DOWN => named("↓"),
        VK_SPACE if keys.combining() || !keys.typing => Some((label("space", keys.french), false)),
        VK_SPACE => Some((" ".into(), true)),
        _ if (VK_F1.0..=VK_F24.0).contains(&key.0) => {
            Some((format!("F{}", key.0 - VK_F1.0 + 1), false))
        }
        // In a combination, the key as printed on it: Ctrl + 1 and Ctrl + A, whatever the layout types.
        _ if keys.combining() && matches!(key.0, 0x30..=0x39 | 0x41..=0x5A) => {
            Some(((key.0 as u8 as char).to_string(), false))
        }
        _ => typed(key, scan, keys).map(|text| match keys.combining() {
            true => (text.to_uppercase(), false),
            false => (text, true),
        }),
    }
}

/// The character a key types in the window in front, with Shift, AltGr and Caps Lock as they are.
fn typed(key: VIRTUAL_KEY, scan: u32, keys: &Keys) -> Option<String> {
    let mut state = [0u8; 256];
    if keys.held.contains(&Modifier::Shift) {
        state[VK_SHIFT.0 as usize] = 0x80;
    }
    if keys.held.contains(&Modifier::AltGr) {
        state[VK_CONTROL.0 as usize] = 0x80;
        state[VK_MENU.0 as usize] = 0x80;
    }
    // SAFETY: reads a key state, no pointer.
    state[VK_CAPITAL.0 as usize] = unsafe { GetKeyState(VK_CAPITAL.0 as i32) } as u8 & 1;
    let mut buffer = [0u16; 8];
    let layout =
        // SAFETY: handles passed by value; a null foreground window gives thread 0, which means the current layout.
        unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)) };
    // Flag 4: the keyboard state is left alone, so a dead key still works in the application.
    // SAFETY: `state` is the 256-byte key state and `buffer` a buffer whose length the slice gives; `length` is at most that length.
    let length = unsafe { ToUnicodeEx(key.0 as u32, scan, &state, &mut buffer, 4, Some(layout)) };
    let length = match length {
        0 => return None,
        ..0 => 1, // a dead key: its accent
        _ => length as usize,
    };
    let text: String = String::from_utf16_lossy(&buffer[..length])
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    (!text.is_empty()).then_some(text)
}

/// The hooks' thread; dropping it removes them.
pub(crate) struct Listener {
    thread: u32,
    handle: Option<JoinHandle<()>>,
}

impl Listener {
    pub(crate) fn start(
        keys: bool,
        mouse_hook: windows::Win32::UI::WindowsAndMessaging::HOOKPROC,
    ) -> Result<Listener, String> {
        let (sender, receiver) = std::sync::mpsc::channel();
        // SAFETY: the hooks are set and removed on this thread, which pumps the messages they need; `mouse` and `keyboard` match HOOKPROC.
        let handle = thread::spawn(move || unsafe {
            let mouse = SetWindowsHookExW(WH_MOUSE_LL, mouse_hook, None, 0);
            let keyboard = keys.then(|| SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), None, 0));
            let started = match (&mouse, &keyboard) {
                (Err(error), _) | (_, Some(Err(error))) => Err(error.to_string()),
                _ => Ok(GetCurrentThreadId()),
            };
            let failed = started.is_err();
            let _ = sender.send(started);
            if !failed {
                // Low-level hooks are called through this thread's messages.
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {}
            }
            for hook in [mouse.ok(), keyboard.and_then(Result::ok)]
                .into_iter()
                .flatten()
            {
                let _ = UnhookWindowsHookEx(hook);
            }
        });
        let thread = receiver.recv().map_err(crate::text)??;
        Ok(Listener {
            thread,
            handle: Some(handle),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: posts to the hooks' thread id; a thread already gone only makes the call fail.
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        *input() = None;
    }
}

/// How the marks look, in physical pixels of the recorded screen.
struct Look {
    click_color: [f64; 3],
    /// Diameter of a ring at rest; its stroke.
    diameter: f64,
    stroke: f64,
    fill: bool,
    animate: bool,
    /// The pill's scale (1 at the medium size on a screen at 100 %), place and colors.
    keys_scale: f64,
    keys_position: KeysPosition,
    keys_light: bool,
}

/// A picture with its coverage, not premultiplied: the keys' pill.
struct Sprite {
    width: usize,
    height: usize,
    /// BGR then alpha, 0 to 1.
    pixels: Vec<[f64; 4]>,
}

/// The marks of one recording: the hooks run from `start` until this is dropped.
pub struct Marks {
    _listener: Listener,
    look: Look,
    clicks: bool,
    keys: bool,
    /// The recorded area's top left corner, in physical pixels of the virtual screen.
    origin: (i32, i32),
    pill: Option<(Vec<String>, Sprite)>,
}

fn hex(color: &str) -> [f64; 3] {
    let channel = |at: usize| {
        color
            .get(at..at + 2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .unwrap_or(255) as f64
    };
    [channel(5), channel(3), channel(1)] // BGR
}

impl Marks {
    /// Starts noting clicks and keys for a recording whose area begins at `origin`, on a screen at `scale`.
    /// `None` when the settings show neither.
    pub fn start(settings: &Settings, origin: (i32, i32), scale: f64) -> Option<Marks> {
        if !settings.rec_clicks && !settings.rec_keys {
            return None;
        }
        // The names are read here rather than in the keyboard hook, which Windows gives little time.
        LazyLock::force(&TEXTS);
        *input() = Some(Input {
            clicks: Vec::new(),
            keys: Keys {
                all: settings.keys_all,
                french: settings.french(),
                ..Default::default()
            },
            fake_ctrl: false,
        });
        let listener = match Listener::start(settings.rec_keys, Some(mouse)) {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("marks: {error}");
                *input() = None;
                return None;
            }
        };
        // 20 to 60 px across at 100 %, 40 at the medium size: two pointer heights.
        let diameter = (20.0 + 0.4 * settings.click_size as f64) * scale;
        let look = Look {
            click_color: hex(&settings.click_color),
            diameter,
            stroke: (diameter / 11.0).max(2.0),
            fill: settings.click_fill,
            animate: settings.click_animate,
            keys_scale: (0.5 + settings.keys_size as f64 / 100.0) * scale,
            keys_position: settings.keys_position,
            keys_light: settings.keys_light,
        };
        Some(Marks {
            _listener: listener,
            look,
            clicks: settings.rec_clicks,
            keys: settings.rec_keys,
            origin,
            pill: None,
        })
    }

    /// Forgets the clicks and keys noted so far: what was typed during a pause stays out of the video.
    pub fn clear(&self) {
        if let Some(input) = input().as_mut() {
            input.clicks.clear();
            input.keys.forget();
        }
    }

    /// Copies `frame` (BGRA rows of `width` by `height`) into `out` with the marks of the moment drawn on it.
    /// False, and `out` untouched, when there is nothing to draw.
    pub fn draw(
        &mut self,
        frame: &[u8],
        out: &mut Vec<u8>,
        (width, height): (u32, u32),
        now: Instant,
    ) -> bool {
        let (rings, keys, opacity) = {
            let input = input();
            let Some(input) = input.as_ref() else {
                return false;
            };
            let rings: Vec<(f64, f64, f64, f64)> = match self.clicks {
                true => input
                    .clicks
                    .iter()
                    .filter_map(|click| self.ring(click, now))
                    .collect(),
                false => Vec::new(),
            };
            let opacity = if self.keys {
                input.keys.opacity(now)
            } else {
                0.0
            };
            (
                rings,
                (opacity > 0.0).then(|| input.keys.shown.clone()),
                opacity,
            )
        };
        if rings.is_empty() && keys.is_none() {
            return false;
        }
        out.clear();
        out.extend_from_slice(frame);
        let (width, height) = (width as usize, height as usize);
        for (x, y, radius, alpha) in rings {
            paint_ring(&self.look, out, width, height, (x, y), radius, alpha);
        }
        if let Some(keys) = keys {
            if self.pill.as_ref().is_none_or(|(shown, _)| *shown != keys) {
                let sprite = pill(&keys, self.look.keys_scale, self.look.keys_light);
                self.pill = sprite.map(|sprite| (keys, sprite));
            }
            if let Some((_, sprite)) = &self.pill {
                let (x, y) = pill_at(
                    self.look.keys_position,
                    (width, height),
                    (sprite.width, sprite.height),
                    self.look.keys_scale,
                );
                stamp(out, width, height, sprite, x, y, opacity);
            }
        }
        true
    }

    /// Where a click's ring is now, in the area: centre, outer radius, opacity. `None` once it is gone.
    fn ring(&self, click: &Click, now: Instant) -> Option<(f64, f64, f64, f64)> {
        let age = now.checked_duration_since(click.at)?.as_secs_f64();
        let (x, y) = (
            (click.x - self.origin.0) as f64 + 0.5,
            (click.y - self.origin.1) as f64 + 0.5,
        );
        let rest = self.look.diameter / 2.0;
        match self.look.animate {
            // The style's ring: from half its size to 115 %, fading, in 70 % of 1.6 s.
            true => {
                let progress = age / 1.12;
                let eased = 1.0 - (1.0 - progress.min(1.0)).powi(3);
                (progress < 1.0).then_some((x, y, rest * (0.5 + 0.65 * eased), 1.0 - progress))
            }
            // Still: there while the button is held, and a moment after.
            false => {
                let until = click.up.map_or(now + Duration::from_secs(1), |up| {
                    up.max(click.at + Duration::from_millis(200)) + Duration::from_millis(200)
                });
                (now < until && age < 30.0).then_some((x, y, rest, 1.0))
            }
        }
    }
}

/// The top left corner of a pill of `size` in a frame of `width` by `height`: at the bottom, where the settings say.
fn pill_at(
    position: KeysPosition,
    (width, height): (usize, usize),
    size: (usize, usize),
    scale: f64,
) -> (i64, i64) {
    let margin = (32.0 * scale) as i64;
    let x = match position {
        KeysPosition::Center => (width as i64 - size.0 as i64) / 2,
        KeysPosition::Left => margin,
        KeysPosition::Right => width as i64 - size.0 as i64 - margin,
    };
    (x, height as i64 - size.1 as i64 - margin)
}

/// A click's ring around `(cx, cy)`, `radius` outside, with its hairline.
fn paint_ring(
    look: &Look,
    frame: &mut [u8],
    width: usize,
    height: usize,
    (cx, cy): (f64, f64),
    radius: f64,
    alpha: f64,
) {
    let edge = (look.stroke / 3.0).max(1.0);
    let inner = if look.fill {
        0.0
    } else {
        (radius - look.stroke).max(0.0)
    };
    let reach = radius + edge + 1.0;
    let rows = (cy - reach).max(0.0) as usize..((cy + reach).ceil().max(0.0) as usize).min(height);
    let columns =
        (cx - reach).max(0.0) as usize..((cx + reach).ceil().max(0.0) as usize).min(width);
    let band = |distance: f64, from: f64, to: f64| {
        let outer = (to - distance + 0.5).clamp(0.0, 1.0);
        match from {
            0.0 => outer,
            _ => outer * (distance - from + 0.5).clamp(0.0, 1.0),
        }
    };
    let body = if look.fill { 0.5 } else { 1.0 };
    for y in rows {
        for x in columns.clone() {
            let distance = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
            let pixel = &mut frame[(y * width + x) * 4..][..3];
            // A dark hairline around the ring keeps it in sight on any background.
            blend(
                pixel,
                [17.0, 13.0, 13.0],
                band(distance, radius, radius + edge) * 0.25 * alpha,
            );
            blend(
                pixel,
                look.click_color,
                band(distance, inner, radius) * body * alpha,
            );
        }
    }
}

pub(crate) fn blend(pixel: &mut [u8], color: [f64; 3], alpha: f64) {
    if alpha <= 0.0 {
        return;
    }
    for (channel, value) in pixel.iter_mut().zip(color) {
        *channel = (*channel as f64 + (value - *channel as f64) * alpha).round() as u8;
    }
}

/// Lays `sprite` on the frame at `x`, `y`, clipped to it.
fn stamp(
    frame: &mut [u8],
    width: usize,
    height: usize,
    sprite: &Sprite,
    x: i64,
    y: i64,
    opacity: f64,
) {
    for row in 0..sprite.height {
        let fy = y + row as i64;
        if fy < 0 || fy >= height as i64 {
            continue;
        }
        for column in 0..sprite.width {
            let fx = x + column as i64;
            if fx < 0 || fx >= width as i64 {
                continue;
            }
            let [b, g, r, a] = sprite.pixels[row * sprite.width + column];
            blend(
                &mut frame[(fy as usize * width + fx as usize) * 4..][..3],
                [b, g, r],
                a * opacity,
            );
        }
    }
}

/// Lays `color` with `alpha` over a sprite's pixel.
fn over(pixel: &mut [f64; 4], color: [f64; 3], alpha: f64) {
    let below = pixel[3] * (1.0 - alpha);
    let total = alpha + below;
    if total <= 0.0 {
        return;
    }
    for channel in 0..3 {
        pixel[channel] = (color[channel] * alpha + pixel[channel] * below) / total;
    }
    pixel[3] = total;
}

/// How much of a pixel a rounded rectangle covers.
fn rounded(x: f64, y: f64, (left, top, width, height): (f64, f64, f64, f64), radius: f64) -> f64 {
    let (half_w, half_h) = (width / 2.0, height / 2.0);
    let qx = (x - left - half_w).abs() - (half_w - radius);
    let qy = (y - top - half_h).abs() - (half_h - radius);
    let distance =
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
    (0.5 - distance).clamp(0.0, 1.0)
}

/// The style's keys: a dark (or light) pill holding one cap per key, 40 px high at scale 1.
fn pill(keys: &[String], scale: f64, light: bool) -> Option<Sprite> {
    if keys.is_empty() {
        return None;
    }
    let px = |value: f64| (value * scale).round();
    let (pad, gap, cap_h, cap_min, cap_pad) = (px(8.0), px(6.0), px(40.0), px(40.0), px(10.0));
    let texts: Vec<Vec<u16>> = keys
        .iter()
        .map(|key| key.encode_utf16().collect())
        .collect();
    let font = Font::new(px(15.0) as i32);
    let sizes: Vec<SIZE> = texts.iter().map(|text| font.measure(text)).collect();
    let caps: Vec<f64> = sizes
        .iter()
        .map(|size| (size.cx as f64 + 2.0 * cap_pad).max(cap_min))
        .collect();
    let width = (2.0 * pad + caps.iter().sum::<f64>() + gap * (caps.len() - 1) as f64) as usize;
    let height = (2.0 * pad + cap_h) as usize;
    let (back, cap, ink): ([f64; 4], [f64; 4], [f64; 3]) = match light {
        // BGR and alpha; no blur behind, so a little denser than the style's glass.
        false => (
            [17.0, 13.0, 13.0, 0.72],
            [255.0, 255.0, 255.0, 0.16],
            [255.0, 255.0, 255.0],
        ),
        true => (
            [255.0, 255.0, 255.0, 0.85],
            [17.0, 13.0, 13.0, 0.08],
            [24.0, 22.0, 22.0],
        ),
    };
    let mut pixels = vec![[0.0; 4]; width * height];
    let outer = (0.0, 0.0, width as f64, height as f64);
    let mut left = pad;
    let boxes: Vec<(f64, f64, f64, f64)> = caps
        .iter()
        .map(|cap_w| {
            let shape = (left, pad, *cap_w, cap_h);
            left += cap_w + gap;
            shape
        })
        .collect();
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
            let pixel = &mut pixels[y * width + x];
            over(
                pixel,
                [back[0], back[1], back[2]],
                back[3] * rounded(fx, fy, outer, px(16.0)),
            );
            for shape in &boxes {
                over(
                    pixel,
                    [cap[0], cap[1], cap[2]],
                    cap[3] * rounded(fx, fy, *shape, px(10.0)),
                );
            }
        }
    }
    for ((text, size), (left, top, cap_w, cap_h)) in texts.iter().zip(&sizes).zip(&boxes) {
        let mask = font.render(text, *size)?;
        let (x0, y0) = (
            (left + (cap_w - size.cx as f64) / 2.0) as usize,
            (top + (cap_h - size.cy as f64) / 2.0) as usize,
        );
        for (index, coverage) in mask.iter().enumerate() {
            let (x, y) = (x0 + index % size.cx as usize, y0 + index / size.cx as usize);
            if x < width && y < height {
                over(&mut pixels[y * width + x], ink, *coverage);
            }
        }
    }
    Some(Sprite {
        width,
        height,
        pixels,
    })
}

/// The interface's font, through GDI, for the names on the keys.
struct Font {
    dc: HDC,
    font: HFONT,
}

impl Font {
    fn new(pixels: i32) -> Font {
        // SAFETY: the DC and the font are freed once, in `Drop`, in that order.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let font = CreateFontW(
                -pixels,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                w!("Segoe UI"),
            );
            SelectObject(dc, font.into());
            Font { dc, font }
        }
    }

    fn measure(&self, text: &[u16]) -> SIZE {
        let mut size = SIZE::default();
        // SAFETY: `self.dc` lives as long as `self`; `size` is a writable SIZE.
        let _ = unsafe { GetTextExtentPoint32W(self.dc, text, &mut size) };
        size
    }

    /// The text's coverage, 0 to 1, row by row over `size`.
    fn render(&self, text: &[u16], size: SIZE) -> Option<Vec<f64>> {
        let font = self.font;
        // SAFETY: `dc` is the live DC `gdi` lends; `font` lives as long as `self`, and `gdi` deletes its DC before it ends.
        let image = crate::capture::gdi(size.cx, size.cy, |dc| unsafe {
            SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0xFFFFFF));
            TextOutW(dc, 0, 0, text).as_bool()
        })
        .ok()?;
        Some(
            image
                .pixels()
                .map(|pixel| pixel.0[1] as f64 / 255.0)
                .collect(),
        )
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: `dc` and `font` were created in `new` and are freed only here.
        unsafe {
            // The DC first: an object still selected in a DC must not be deleted.
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.font.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_show_combinations_typed_runs_and_held_modifiers() {
        let now = Instant::now();
        let later = |ms: u64| now + Duration::from_millis(ms);
        // Combinations only: a plain letter shows nothing, Ctrl + Shift + S shows all three.
        let mut keys = Keys {
            french: true,
            ..Default::default()
        };
        keys.key("a".into(), true, now);
        assert_eq!(keys.opacity(now), 0.0);
        keys.modifier(Modifier::Shift, true, now);
        assert!(keys.shown.is_empty(), "Shift alone is no combination");
        keys.modifier(Modifier::Ctrl, true, now);
        keys.key("S".into(), false, now);
        assert_eq!(keys.shown, ["Ctrl", "Maj", "S"]);
        // Held, it stays; released, it fades after its time.
        assert_eq!(keys.opacity(later(5000)), 1.0);
        keys.modifier(Modifier::Ctrl, false, later(5000));
        keys.modifier(Modifier::Shift, false, later(5000));
        assert_eq!(keys.opacity(later(6000)), 1.0);
        assert_eq!(keys.opacity(later(7000)), 0.0);
        // Every key: typed characters make a run, a named key replaces it.
        let mut keys = Keys {
            all: true,
            ..Default::default()
        };
        for (index, letter) in ["h", "i", " ", "!"].into_iter().enumerate() {
            keys.key(letter.into(), true, later(index as u64 * 100));
        }
        assert_eq!(keys.shown, ["hi !"]);
        keys.modifier(Modifier::Shift, true, later(350));
        keys.key("A".into(), true, later(400));
        keys.modifier(Modifier::Shift, false, later(450));
        assert_eq!(
            keys.shown,
            ["hi !A"],
            "Shift while typing writes, it does not show"
        );
        keys.key("Enter".into(), false, later(500));
        assert_eq!(keys.shown, ["Enter"]);
        keys.key("x".into(), true, later(3000));
        assert_eq!(keys.shown, ["x"], "a run starts again after a pause");
        // Forgotten at a resume: what was typed while paused never shows, the next key starts afresh.
        keys.key("y".into(), true, later(3100));
        keys.forget();
        assert_eq!(keys.opacity(later(3100)), 0.0);
        keys.key("z".into(), true, later(3200));
        assert_eq!(keys.shown, ["z"]);
    }

    #[test]
    fn keys_are_named_in_english_when_the_app_is() {
        let now = Instant::now();
        let mut keys = Keys::default();
        keys.modifier(Modifier::Ctrl, true, now);
        keys.modifier(Modifier::Shift, true, now);
        keys.key("S".into(), false, now);
        assert_eq!(keys.shown, ["Ctrl", "Shift", "S"]);
        let named = |key, french| {
            name(
                key,
                0,
                &Keys {
                    french,
                    ..Default::default()
                },
            )
            .map(|(text, _)| text)
        };
        assert_eq!(named(VK_RETURN, false).as_deref(), Some("Enter"));
        assert_eq!(named(VK_ESCAPE, false).as_deref(), Some("Esc"));
        assert_eq!(named(VK_SNAPSHOT, false).as_deref(), Some("PrtSc"));
        assert_eq!(
            named(VK_RETURN, true).as_deref(),
            Some("Entrée"),
            "French when the app is"
        );
    }

    #[test]
    fn every_key_name_is_in_the_interface_texts_of_both_languages() {
        let modifiers = [
            Modifier::Win,
            Modifier::Ctrl,
            Modifier::Alt,
            Modifier::AltGr,
            Modifier::Shift,
        ]
        .map(Modifier::id);
        for id in NAMED
            .iter()
            .map(|(_, id)| *id)
            .chain(modifiers)
            .chain(["space"])
        {
            for french in [false, true] {
                assert!(
                    lookup(id, french).is_some_and(|text| !text.is_empty()),
                    "key.{id} in {}",
                    if french { "fr" } else { "en" }
                );
            }
        }
    }

    #[test]
    fn the_pill_sits_at_the_bottom_left_centre_or_right() {
        let at = |position| pill_at(position, (1000, 600), (200, 56), 1.0);
        assert_eq!(at(KeysPosition::Left), (32, 512));
        assert_eq!(at(KeysPosition::Center), (400, 512));
        assert_eq!(
            at(KeysPosition::Right),
            (768, 512),
            "32 px from the right and bottom edges"
        );
        assert_eq!(
            pill_at(KeysPosition::Right, (1000, 600), (200, 84), 1.5),
            (752, 468),
            "the margin grows with the scale"
        );
    }

    #[test]
    fn a_ring_and_a_pill_are_drawn_where_they_belong() {
        let look = Look {
            click_color: [0.0, 0.0, 255.0],
            diameter: 40.0,
            stroke: 4.0,
            fill: false,
            animate: false,
            keys_scale: 1.0,
            keys_position: KeysPosition::Center,
            keys_light: false,
        };
        let (width, height) = (100usize, 100usize);
        let mut frame = vec![255u8; width * height * 4];
        paint_ring(&look, &mut frame, width, height, (50.0, 50.0), 20.0, 1.0);
        let at = |x: usize, y: usize| &frame[(y * width + x) * 4..][..3];
        assert_eq!(at(50, 32), [0, 0, 255], "on the stroke: red");
        assert_eq!(at(50, 50), [255, 255, 255], "inside a contour: untouched");
        assert_eq!(at(5, 5), [255, 255, 255], "outside: untouched");

        let sprite = pill(&["Ctrl".into(), "S".into()], 1.0, false).unwrap();
        assert_eq!(sprite.height, 56);
        assert!(
            sprite.width >= 8 + 40 + 6 + 40 + 8,
            "two caps of at least 40 px"
        );
        let ink = sprite
            .pixels
            .iter()
            .filter(|pixel| pixel[0] > 200.0 && pixel[3] > 0.9)
            .count();
        assert!(ink > 20, "the names are written in white ({ink} pixels)");
    }
}
