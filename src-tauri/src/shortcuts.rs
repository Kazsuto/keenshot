//! Global shortcuts: one per action, set in the preferences, active in every application. Each has a
//! switch that gives its keys back to the other applications without forgetting them.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Mutex;
use std::thread;

use serde::{Deserialize, Deserializer, Serialize};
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
    CloseAll,
    PinsHide,
}

/// Every action, in the order of the preferences, with the keys it comes with: two modifiers at most.
/// Ctrl+Alt takes letters only: Windows reads Ctrl+Alt as AltGr, which types `#`, `@` or `{` on a digit of
/// many layouts, and the letters here type nothing with AltGr on the common ones (not E: `€`).
const DEFAULTS: [(Action, &str); 20] = [
    (Action::Bar, "Ctrl+Shift+Digit5"),
    (Action::History, "Ctrl+Alt+KeyH"),
    (Action::Reopen, "Ctrl+Shift+Digit6"),
    (Action::Icons, "Ctrl+Alt+KeyD"),
    (Action::Area, "Ctrl+Shift+Digit1"),
    (Action::AreaEditor, "Ctrl+Shift+Digit2"),
    (Action::AreaText, "Ctrl+Alt+KeyT"),
    (Action::AreaCopy, ""),
    (Action::AreaSave, ""),
    (Action::AreaPin, ""),
    (Action::Previous, ""),
    (Action::Fullscreen, "Ctrl+Shift+Digit3"),
    (Action::Window, "Ctrl+Shift+Digit4"),
    (Action::Timer, ""),
    (Action::Scrolling, ""),
    (Action::RecordScreen, "Ctrl+Alt+KeyF"),
    (Action::RecordArea, "Ctrl+Alt+KeyR"),
    (Action::RecordPause, "Ctrl+Alt+KeyP"),
    (Action::CloseAll, "Ctrl+Shift+Digit0"),
    (Action::PinsHide, "Ctrl+Shift+Digit7"),
];

fn all() -> impl Iterator<Item = Action> {
    DEFAULTS.into_iter().map(|(action, _)| action)
}

/// The keys of a shortcut, written as the plugin reads them (`Ctrl+Shift+Digit1`, `PrintScreen`), empty
/// when it has none; `on` false gives them back to the other applications.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Binding {
    pub keys: String,
    pub on: bool,
}

impl Default for Binding {
    fn default() -> Self {
        Binding {
            keys: String::new(),
            on: true,
        }
    }
}

/// The keys each action comes with.
pub fn defaults() -> BTreeMap<Action, Binding> {
    DEFAULTS
        .into_iter()
        .map(|(action, keys)| {
            (
                action,
                Binding {
                    keys: keys.into(),
                    on: true,
                },
            )
        })
        .collect()
}

/// The shortcuts of a settings file, without those of actions KeenShot no longer has (hiding the thumbnails,
/// saving them all): one of them must not make the whole file unreadable.
pub fn known<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<Action, Binding>, D::Error> {
    let all = BTreeMap::<String, Binding>::deserialize(deserializer)?;
    Ok(all
        .into_iter()
        .filter_map(|(action, binding)| {
            Some((serde_json::from_value(action.into()).ok()?, binding))
        })
        .collect())
}

/// The keys version 0.1 came with, on three modifiers, that its successor's defaults replace.
const RETIRED: [(Action, &str); 7] = [
    (Action::Icons, "Ctrl+Alt+Shift+KeyD"),
    (Action::Previous, "Ctrl+Alt+Shift+Digit1"),
    (Action::Timer, "Ctrl+Alt+Shift+Digit3"),
    (Action::Scrolling, "Ctrl+Alt+Shift+Digit4"),
    (Action::RecordScreen, "Ctrl+Alt+Shift+KeyS"),
    (Action::RecordArea, "Ctrl+Alt+Shift+KeyR"),
    (Action::RecordPause, "Ctrl+Alt+Shift+KeyP"),
];

/// Moves the shortcuts still on the keys of version 0.1 to today's defaults, keeping their switch. Keys the
/// user gave another action stay with it: that shortcut keeps its old keys rather than sharing them.
pub fn upgrade(shortcuts: &mut BTreeMap<Action, Binding>) {
    let defaults = defaults();
    for (action, old) in RETIRED {
        let new = &defaults[&action].keys;
        let taken = !new.is_empty()
            && shortcuts
                .iter()
                .any(|(other, binding)| *other != action && binding.keys == *new);
        if let Some(binding) = shortcuts
            .get_mut(&action)
            .filter(|binding| binding.keys == old && !taken)
        {
            binding.keys = new.clone();
        }
    }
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
        Code::PrintScreen
            | Code::Pause
            | Code::ScrollLock
            | Code::Insert
            | Code::F1
            | Code::F2
            | Code::F3
            | Code::F4
            | Code::F5
            | Code::F6
            | Code::F7
            | Code::F8
            | Code::F9
            | Code::F10
            | Code::F11
            | Code::F12
            | Code::F13
            | Code::F14
            | Code::F15
            | Code::F16
            | Code::F17
            | Code::F18
            | Code::F19
            | Code::F20
            | Code::F21
            | Code::F22
            | Code::F23
            | Code::F24
    );
    let modifier_only = matches!(
        shortcut.key,
        Code::ShiftLeft
            | Code::ShiftRight
            | Code::ControlLeft
            | Code::ControlRight
            | Code::AltLeft
            | Code::AltRight
            | Code::MetaLeft
            | Code::MetaRight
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
            return Err(format!(
                "conflict:{}",
                serde_json::to_value(other)
                    .unwrap_or_default()
                    .as_str()
                    .unwrap_or("")
            ));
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
            Row {
                action,
                refused: refused.contains(&action),
                keys: binding.keys,
                on: binding.on,
            }
        })
        .collect();
    View {
        rows,
        print_screen_reserved: shell::print_screen_reserved(),
    }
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
    fn old_defaults_move_unless_their_new_keys_are_taken() {
        let mut shortcuts = defaults();
        for (action, old) in RETIRED {
            shortcuts.insert(
                action,
                Binding {
                    keys: old.into(),
                    on: false,
                },
            );
        }
        shortcuts.insert(
            Action::Window,
            Binding {
                keys: "Ctrl+Alt+KeyR".into(),
                on: true,
            },
        );
        shortcuts.insert(
            Action::Area,
            Binding {
                keys: "Ctrl+Alt+Digit1".into(),
                on: true,
            },
        );
        upgrade(&mut shortcuts);
        assert_eq!(
            shortcuts[&Action::Icons],
            Binding {
                keys: "Ctrl+Alt+KeyD".into(),
                on: false
            },
            "the switch stays"
        );
        assert_eq!(shortcuts[&Action::Timer].keys, "", "no default now");
        assert_eq!(
            shortcuts[&Action::RecordArea].keys,
            "Ctrl+Alt+Shift+KeyR",
            "Window took its new keys"
        );
        assert_eq!(
            shortcuts[&Action::Area].keys,
            "Ctrl+Alt+Digit1",
            "the user's own keys stay"
        );
    }

    #[test]
    fn retired_actions_are_dropped_from_the_file() {
        #[derive(Deserialize)]
        struct File {
            #[serde(deserialize_with = "known")]
            shortcuts: BTreeMap<Action, Binding>,
        }
        let text = r#"{"shortcuts":{"bar":{"keys":"Ctrl+Shift+Digit5","on":true},"thumbsHide":{"keys":"Ctrl+Shift+Digit8","on":true}}}"#;
        let file: File = serde_json::from_str(text).unwrap();
        assert_eq!(file.shortcuts.len(), 1);
        assert_eq!(file.shortcuts[&Action::Bar].keys, "Ctrl+Shift+Digit5");
    }

    #[test]
    fn defaults_are_valid_distinct_and_off_the_keys_of_version_0_1() {
        let defaults = defaults();
        assert_eq!(defaults.len(), DEFAULTS.len(), "no action listed twice");
        assert!(
            defaults
                .values()
                .all(|binding| !binding.keys.contains("Alt+Shift")),
            "Ctrl+Alt+Shift is retired"
        );
        let ids: Vec<u32> = defaults
            .values()
            .filter(|b| !b.keys.is_empty())
            .map(|b| check(&b.keys).unwrap().id())
            .collect();
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ids.len());
    }
}
