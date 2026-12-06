//! Global shortcuts: one per action, set in the preferences, active in every application. Each has a
//! switch that gives its keys back to the other applications without forgetting them.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Mutex;
use std::thread;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use crate::modes::{self, Mode, Then};
use crate::surfaces::{self, Start};
use crate::{pins, record, settings, shell, thumbs};

/// Everything a global shortcut can start, in the order of the preferences.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Bar,
    History,
    Reopen,
    Icons,
    Area,
    AreaEditor,
    AreaText,
    AreaCopy,
    AreaSave,
    AreaPin,
    Previous,
    Fullscreen,
    Window,
    Timer,
    Scrolling,
    RecordScreen,
    RecordArea,
    RecordPause,
    ThumbsHide,
    SaveAll,
    CloseAll,
    PinsHide,
}

/// Every action, in the order of the preferences, with the keys it comes with. Ctrl+Alt+Shift keeps clear
/// of the shortcuts of other applications.
const DEFAULTS: [(Action, &str); 22] = [
    (Action::Bar, "Ctrl+Shift+Digit5"),
    (Action::History, ""),
    (Action::Reopen, "Ctrl+Shift+Digit6"),
    (Action::Icons, "Ctrl+Alt+Shift+KeyD"),
    (Action::Area, "Ctrl+Shift+Digit1"),
    (Action::AreaEditor, "Ctrl+Shift+Digit2"),
    (Action::AreaText, "Ctrl+Alt+Shift+KeyT"),
    (Action::AreaCopy, ""),
    (Action::AreaSave, ""),
    (Action::AreaPin, ""),
    (Action::Previous, "Ctrl+Alt+Shift+Digit1"),
    (Action::Fullscreen, "Ctrl+Shift+Digit3"),
    (Action::Window, "Ctrl+Shift+Digit4"),
    (Action::Timer, "Ctrl+Alt+Shift+Digit3"),
    (Action::Scrolling, "Ctrl+Alt+Shift+Digit4"),
    (Action::RecordScreen, "Ctrl+Alt+Shift+KeyS"),
    (Action::RecordArea, "Ctrl+Alt+Shift+KeyR"),
    (Action::RecordPause, "Ctrl+Alt+Shift+KeyP"),
    (Action::ThumbsHide, "Ctrl+Shift+Digit8"),
    (Action::SaveAll, "Ctrl+Shift+Digit9"),
    (Action::CloseAll, "Ctrl+Shift+Digit0"),
    (Action::PinsHide, "Ctrl+Shift+Digit7"),
];

fn all() -> impl Iterator<Item = Action> {
    DEFAULTS.into_iter().map(|(action, _)| action)
}

/// The keys of a shortcut, written as the plugin reads them (`Ctrl+Shift+Digit1`, `PrintScreen`), empty
/// when it has none; `on` false gives them back to the other applications.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Binding {
    pub keys: String,
    pub on: bool,
}

impl Default for Binding {
    fn default() -> Self {
        Binding { keys: String::new(), on: true }
    }
}

/// The keys each action comes with.
pub fn defaults() -> BTreeMap<Action, Binding> {
    DEFAULTS.into_iter().map(|(action, keys)| (action, Binding { keys: keys.into(), on: true })).collect()
}

/// The shortcuts KeenShot holds now.
static HELD: Mutex<Vec<Shortcut>> = Mutex::new(Vec::new());
/// Actions whose keys Windows or another application holds.
static REFUSED: Mutex<Vec<Action>> = Mutex::new(Vec::new());

/// Keys a global shortcut may take. Without Ctrl, Alt or Windows, only keys that type nothing: a letter
/// alone would be taken from every application. Escape, Enter, Tab, Space, Backspace and Delete always need one.
pub fn check(keys: &str) -> Result<Shortcut, String> {
    let shortcut = Shortcut::from_str(keys).map_err(crate::text)?;
    let held = Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER;
    let alone = matches!(
        shortcut.key,
        Code::PrintScreen | Code::Pause | Code::ScrollLock | Code::Insert
            | Code::F1 | Code::F2 | Code::F3 | Code::F4 | Code::F5 | Code::F6 | Code::F7 | Code::F8
            | Code::F9 | Code::F10 | Code::F11 | Code::F12 | Code::F13 | Code::F14 | Code::F15 | Code::F16
            | Code::F17 | Code::F18 | Code::F19 | Code::F20 | Code::F21 | Code::F22 | Code::F23 | Code::F24
    );
    let modifier_only = matches!(
        shortcut.key,
        Code::ShiftLeft | Code::ShiftRight | Code::ControlLeft | Code::ControlRight | Code::AltLeft | Code::AltRight
            | Code::MetaLeft | Code::MetaRight
    );
    if modifier_only || !(alone || shortcut.mods.intersects(held)) {
        return Err("needs Ctrl, Alt or Windows".into());
    }
    Ok(shortcut)
}

/// Gives back every shortcut, then takes those that are on. Run at launch and after each change.
pub fn apply(app: &AppHandle) {
    // One lock for the whole exchange: two runs at once would each take keys the other just took.
    let mut held = HELD.lock().unwrap();
    for shortcut in held.drain(..) {
        let _ = app.global_shortcut().unregister(shortcut);
    }
    let settings = settings::get(app);
    let mut refused = REFUSED.lock().unwrap();
    refused.clear();
    for action in all() {
        let binding = settings.binding(action);
        if !binding.on || binding.keys.is_empty() {
            continue;
        }
        let taken = check(&binding.keys).and_then(|shortcut| {
            app.global_shortcut()
                .on_shortcut(shortcut, move |app, _, event| {
                    if event.state() == ShortcutState::Pressed {
                        run(app, action);
                    }
                })
                .map(|()| shortcut)
                .map_err(crate::text)
        });
        match taken {
            Ok(shortcut) => held.push(shortcut),
            // A shortcut another application holds must not stop KeenShot: the preferences say it.
            Err(error) => {
                eprintln!("shortcut {action:?} {}: {error}", binding.keys);
                refused.push(action);
            }
        }
    }
}

/// Whether another application held the keys of an action at the last `apply`.
pub fn refused_any() -> bool {
    !REFUSED.lock().unwrap().is_empty()
}

/// Gives every shortcut back, while the preferences listen for new keys.
pub fn suspend(app: &AppHandle) {
    for shortcut in HELD.lock().unwrap().drain(..) {
        let _ = app.global_shortcut().unregister(shortcut);
    }
}

/// Sets the keys and the switch of `action`. Keys another action has are refused with that action's name.
pub fn set(app: &AppHandle, action: Action, binding: Binding) -> Result<(), String> {
    if !binding.keys.is_empty() {
        let id = check(&binding.keys)?.id();
        let current = settings::get(app);
        let other = all().filter(|other| *other != action).find(|other| {
            let keys = current.binding(*other).keys;
            !keys.is_empty() && Shortcut::from_str(&keys).is_ok_and(|shortcut| shortcut.id() == id)
        });
        if let Some(other) = other {
            return Err(format!("conflict:{}", serde_json::to_value(other).unwrap_or_default().as_str().unwrap_or("")));
        }
    }
    settings::update(app, |settings| {
        settings.shortcuts.insert(action, binding);
    })?;
    apply(app);
    Ok(())
}

/// What the preferences and the tray menu show: each action's keys and switch, and whether they were refused.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    action: Action,
    keys: String,
    on: bool,
    refused: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    rows: Vec<Row>,
    /// Windows opens its own capture tool on Print Screen.
    print_screen_reserved: bool,
}

pub fn view(app: &AppHandle) -> View {
    let settings = settings::get(app);
    let refused = REFUSED.lock().unwrap().clone();
    let rows = all()
        .map(|action| {
            let binding = settings.binding(action);
            Row { action, refused: refused.contains(&action), keys: binding.keys, on: binding.on }
        })
        .collect();
    View { rows, print_screen_reserved: shell::print_screen_reserved() }
}

/// Starts `action` off the shortcut handler's thread, which must not create windows, except a selection:
/// it only shows the overlays, on this thread so that two quick presses cannot cross. With "freeze the
/// screen" this blocks the event loop for up to about 400 ms, while the overlays are about to cover
/// every screen anyway.
fn run(app: &AppHandle, action: Action) {
    let mode = |mode| modes::spawn(app, mode, false, Then::Settings);
    let stack = |action| thumbs::spawn(app, action, None);
    let selection = |start, then| {
        if let Err(error) = surfaces::toggle_overlays(app, start, then) {
            eprintln!("selection shortcut: {error}");
        }
    };
    match action {
        Action::Bar => selection(Start::Bar, Then::Settings),
        Action::Area => selection(Start::Area, Then::Settings),
        Action::AreaEditor => selection(Start::Editor, Then::Settings),
        Action::AreaText => selection(Start::Area, Then::Text),
        Action::AreaCopy => selection(Start::Area, Then::Copy),
        Action::AreaSave => selection(Start::Area, Then::Save),
        Action::AreaPin => selection(Start::Area, Then::Pin),
        Action::History => {
            let app = app.clone();
            thread::spawn(move || {
                if let Err(error) = surfaces::open_history(&app) {
                    eprintln!("history: {error}");
                }
            });
        }
        Action::Reopen => stack(thumbs::Action::Reopen),
        Action::ThumbsHide => stack(thumbs::Action::Hide),
        Action::SaveAll => stack(thumbs::Action::SaveAll),
        Action::CloseAll => stack(thumbs::Action::CloseAll),
        Action::Icons => mode(Mode::Icons),
        Action::Previous => mode(Mode::Previous),
        Action::Fullscreen => mode(Mode::Fullscreen),
        Action::Window => mode(Mode::Window),
        Action::Timer => mode(Mode::Timer),
        Action::Scrolling => crate::scroll::toggle(app),
        Action::RecordScreen => {
            let app = app.clone();
            thread::spawn(move || record::toggle_screen(&app));
        }
        Action::RecordArea => record::toggle_area(app),
        Action::RecordPause => record::act(app, record::Action::Pause),
        Action::PinsHide => pins::toggle_hidden(app),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_type_need_a_modifier() {
        assert!(check("PrintScreen").is_ok(), "Print Screen alone");
        assert!(check("F9").is_ok());
        assert!(check("Ctrl+Shift+Digit1").is_ok());
        assert!(check("Alt+KeyA").is_ok());
        assert!(check("KeyA").is_err(), "a letter alone");
        assert!(check("Shift+KeyA").is_err(), "Shift still types");
        assert!(check("Space").is_err());
        assert!(check("Escape").is_err());
        assert!(check("Ctrl+ShiftLeft").is_err(), "a modifier is no key");
        assert!(check("Ctrl+Nonsense").is_err());
    }

    #[test]
    fn every_action_has_a_default_and_no_two_share_keys() {
        let defaults = defaults();
        assert_eq!(defaults.len(), DEFAULTS.len());
        let ids: Vec<u32> = defaults.values().filter(|b| !b.keys.is_empty()).map(|b| check(&b.keys).unwrap().id()).collect();
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ids.len());
    }
}
