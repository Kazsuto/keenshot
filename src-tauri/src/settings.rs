//! The user's settings: read at launch from `settings.json` in KeenShot's configuration folder,
//! written again at each change. A setting missing from the file takes its factory value.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::capture::Method;
use crate::output::Format;
use crate::shortcuts::{self, Action, Binding};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// The captures folder; `None` is `Pictures\KeenShot`. Changed only through `pick_folder`.
    pub folder: Option<PathBuf>,
    /// File name template: text and `{token}`s, listed in `output::name` and offered by `Preferences.tsx`.
    pub template: String,
    /// The next value of `{counter}`.
    pub counter: u64,
    pub format: Format,
    /// 1 to 100, for JPEG, WebP and AVIF.
    pub quality: u8,
    /// Bring a capture from a screen at 150 % or 200 % back to 100 %.
    pub downscale: bool,
    pub border: bool,
    /// What follows an image capture.
    pub after: After,
    /// Area selection: a crosshair never, always, or while Alt is held, with a loupe if `loupe`.
    pub crosshair: Crosshair,
    pub loupe: bool,
    /// The screen stands still while the area is traced, so an open menu or a hover state can be captured.
    pub freeze: bool,
    /// The pointer shows in full-screen and timer captures.
    pub cursor: bool,
    /// Seconds the timer counts down, 1 to 99.
    pub timer: u8,
    /// A window capture sits on the wallpaper, `window_margin` notches of 16 px from its edges (1 to 7),
    /// or on transparency.
    pub window_wallpaper: bool,
    pub window_margin: u8,
    pub window_shadow: bool,
    /// The desktop icons hide while a capture is taken.
    pub hide_icons: bool,
    pub method: Method,
    /// The preset (its id in the UI's store) that dresses every capture; Shift held leaves a capture plain.
    pub style_preset: Option<String>,
    /// With that preset, each capture gets the next background instead of the preset's own.
    pub style_shuffle: bool,
    /// Days the history keeps a copy of each capture, 0 (off) to 30.
    pub history_days: u16,
    pub language: Language,
    pub theme: Theme,
    /// A solid fill instead of the glass, which is easier to read.
    pub solid: bool,
    /// What a left click on the tray icon does.
    pub tray_click: TrayClick,
    /// The tray icon shows; without it, KeenShot answers its shortcuts only, and a second launch opens the preferences.
    pub tray_icon: bool,
    /// The first-launch steps were gone through.
    pub onboarded: bool,
    /// The global shortcut of each action. Changed only through `shortcut_set`, which checks for conflicts.
    pub shortcuts: BTreeMap<Action, Binding>,
    pub thumb_corner: Corner,
    /// 1 (smallest) to 5, 3 being the factory size.
    pub thumb_size: u8,
    /// A thumbnail left alone closes itself after `thumb_delay` seconds.
    pub thumb_auto_close: bool,
    pub thumb_delay: u8,
    /// A thumbnail dropped into another application closes; Ctrl held at the drop keeps it.
    pub thumb_drop_close: bool,
    /// The all-in-one bar opens on the area it had last time on that screen.
    pub bar_remember: bool,
    /// How a pin looks: rounded corners, a hairline border.
    pub pin_round: bool,
    pub pin_border: bool,
    /// An editor goes down to the taskbar once its image is copied.
    pub editor_hide_after_copy: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Fr,
    En,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum TrayClick {
    Editor,
    #[default]
    Area,
    Menu,
    Nothing,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Crosshair {
    #[default]
    Off,
    Always,
    Alt,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(default)]
pub struct After {
    pub thumbnail: bool,
    pub copy: bool,
    pub save: bool,
}

pub const TEMPLATE: &str = "KeenShot {year}-{month}-{day} {hour}.{minute}.{second}";

impl Default for Settings {
    fn default() -> Self {
        Settings {
            folder: None,
            template: TEMPLATE.into(),
            counter: 1,
            format: Format::Png,
            quality: 85,
            downscale: false,
            border: false,
            after: After::default(),
            crosshair: Crosshair::Off,
            loupe: true,
            freeze: false,
            cursor: true,
            timer: 5,
            window_wallpaper: true,
            window_margin: 3,
            window_shadow: true,
            hide_icons: true,
            method: Method::Auto,
            style_preset: None,
            style_shuffle: false,
            history_days: 7,
            language: Language::System,
            theme: Theme::System,
            solid: false,
            tray_click: TrayClick::Area,
            tray_icon: true,
            onboarded: false,
            shortcuts: shortcuts::defaults(),
            thumb_corner: Corner::BottomRight,
            thumb_size: 3,
            thumb_auto_close: true,
            thumb_delay: 5,
            thumb_drop_close: true,
            bar_remember: true,
            pin_round: true,
            pin_border: false,
            editor_hide_after_copy: false,
        }
    }
}

impl Default for After {
    fn default() -> Self {
        After { thumbnail: true, copy: true, save: true }
    }
}

pub struct Store(Mutex<Settings>);

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_config_dir().map_err(|error| error.to_string())?.join("settings.json"))
}

/// The settings saved last time. A file KeenShot cannot read is kept aside as `settings.json.bad`
/// instead of being overwritten by the next change.
pub fn load(app: &AppHandle) -> Store {
    let settings = file(app).ok().and_then(|path| {
        let text = fs::read_to_string(&path).ok()?;
        serde_json::from_str(&text)
            .inspect_err(|error| {
                eprintln!("settings: {error}");
                let _ = fs::rename(&path, path.with_extension("json.bad"));
            })
            .ok()
    });
    Store(Mutex::new(settings.unwrap_or_default()))
}

pub fn get(app: &AppHandle) -> Settings {
    app.state::<Store>().0.lock().unwrap().clone()
}

impl Settings {
    /// The shortcut of `action`; one the file does not name keeps its factory keys.
    pub fn binding(&self, action: Action) -> Binding {
        self.shortcuts.get(&action).cloned().unwrap_or_else(|| shortcuts::defaults().remove(&action).unwrap_or_default())
    }
}

/// Changes the settings, keeps them within bounds and writes them. Returns what is now in force.
pub fn update(app: &AppHandle, change: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
    let store = app.state::<Store>();
    let mut settings = store.0.lock().unwrap();
    change(&mut settings);
    settings.quality = settings.quality.clamp(1, 100);
    settings.timer = settings.timer.clamp(1, 99);
    settings.window_margin = settings.window_margin.clamp(1, 7);
    settings.history_days = settings.history_days.min(30);
    settings.thumb_size = settings.thumb_size.clamp(1, 5);
    settings.thumb_delay = settings.thumb_delay.clamp(1, 60);
    if settings.template.trim().is_empty() {
        settings.template = TEMPLATE.into();
    }
    let path = file(app)?;
    fs::create_dir_all(path.parent().ok_or("no folder")?).map_err(|error| error.to_string())?;
    let part = path.with_extension("part");
    fs::write(&part, serde_json::to_vec_pretty(&*settings).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    fs::rename(part, path).map_err(|error| error.to_string())?;
    // Every page follows at once: language, theme, sizes.
    let _ = app.emit("settings:changed", &*settings);
    Ok(settings.clone())
}

/// Where captures are saved.
pub fn folder(app: &AppHandle, settings: &Settings) -> Result<PathBuf, String> {
    match &settings.folder {
        Some(folder) => Ok(folder.clone()),
        None => Ok(app.path().picture_dir().map_err(|error| error.to_string())?.join("KeenShot")),
    }
}

/// Fails unless KeenShot can create a file in `folder`, which it creates if needed.
pub fn usable(folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let probe = folder.join(format!(".keenshot-{}", std::process::id()));
    fs::File::create_new(&probe).map_err(|error| error.to_string())?;
    fs::remove_file(probe).map_err(|error| error.to_string())
}
