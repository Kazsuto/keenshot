//! The user's settings: read at launch from `settings.json` in KeenShot's configuration folder,
//! written again at each change. A setting missing from the file takes its factory value.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::capture::Method;
use crate::output::Format;
use crate::sensitive::Kind;
use crate::shortcuts::{self, Action, Binding};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// The captures folder; `None` is `Pictures\KeenShot`. Changed only through `pick_folder`.
    pub folder: Option<PathBuf>,
    /// An unset studio destination asks at save time.
    pub project_folder: Option<PathBuf>,
    pub export_folder: Option<PathBuf>,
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
    /// The OCR language of text captures, a tag such as `fr-FR`; `None` reads in the languages of the user's profile.
    pub text_language: Option<String>,
    /// Text captures keep their line breaks; Shift held at the capture does the other.
    pub text_lines: bool,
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
    /// KeenShot starts at sign-in. Kept here as well as in Windows' `Run` value, which the installer of an update
    /// removes along with the previous version: each launch writes the value again, or asks for the Store package's
    /// startup task again. Changed only through `autostart_set`.
    pub autostart: bool,
    /// `keenshot://` links may start captures and open surfaces (`links.rs`).
    pub links: bool,
    /// AI agents and `keenshot-cli` may use KeenShot through its channel (`pipe.rs`); off, they are told how to turn
    /// it on.
    pub agents: bool,
    /// The longest side of a capture shown to an agent's model over MCP, 512 to 2 576 px; its file keeps every pixel.
    pub agent_image_max: u16,
    /// What an agent gets over MCP (images, files, text read) has the values of `redact_kinds` hidden; the agent cannot
    /// ask otherwise.
    pub redact_agents: bool,
    /// The kinds of sensitive value found, for the agents and for the editor's button.
    pub redact_kinds: Vec<Kind>,
    /// Once a day, ask keenshot.app (GitHub when it does not answer) whether a newer version is published, a check the
    /// site counts anonymously by version (`updates.rs`): KeenShot's only request.
    pub updates: bool,
    /// The global shortcut of each action. Changed only through `shortcut_set`, which checks for conflicts.
    #[serde(deserialize_with = "shortcuts::known")]
    pub shortcuts: BTreeMap<Action, Binding>,
    /// The shortcuts left the keys of version 0.1 (`shortcuts::upgrade`); a file without it predates that.
    #[serde(default)]
    pub shortcuts_upgraded: bool,
    /// The letter of each editor tool (`EDITOR_KEYS`), one per tool and each its own. Changed only through
    /// `editor_key_set`, which refuses a letter another tool has.
    pub editor_keys: BTreeMap<String, char>,
    pub thumb_corner: Corner,
    /// 1 (smallest) to 5, 3 being the factory size.
    pub thumb_size: u8,
    /// A thumbnail left alone closes itself after `thumb_delay` seconds.
    pub thumb_auto_close: bool,
    pub thumb_delay: u8,
    /// A thumbnail dropped into another application closes; Alt or Ctrl held at the drop keeps it.
    pub thumb_drop_close: bool,
    /// How a pin looks: rounded corners, a hairline border.
    pub pin_round: bool,
    pub pin_border: bool,
    /// An editor goes down to the taskbar once its image is copied.
    pub editor_hide_after_copy: bool,
    /// The last action that worked on a photo and on a video, offered first next time, and whether its window
    /// then closes. Written by `remember_image` and `remember_video` only. A video window whose user never chose
    /// keeps its own habit: the quick retouch closes, a project stays open.
    pub image_action: ImageAction,
    pub image_close: bool,
    pub video_action: VideoAction,
    pub video_close: Option<bool>,
    /// What follows a recording.
    pub after_recording: After,
    /// Manual projects only. Both choices keep the source in its private draft.
    pub edit_project: bool,
    /// The Demonstration profile of the video projects (`record::project`). Quick recordings and captures ignore it.
    pub demo: Demo,
    /// The control bar and the frame of the video projects, with or without that profile.
    pub project_look: ProjectLook,
    /// Recording: the control bar shows; a countdown of `rec_countdown_seconds` comes first; the rest of
    /// the screens dims, or only of the recorded one; the pointer shows.
    pub rec_bar: bool,
    pub rec_countdown: bool,
    pub rec_countdown_seconds: u8,
    pub rec_dim: bool,
    pub rec_dim_only: bool,
    pub rec_cursor: bool,
    /// The sound and format switches of the capture bar's Video mode, kept for the next recording and for the shortcuts.
    pub rec_mic: bool,
    pub rec_system: bool,
    pub rec_gif: bool,
    /// The microphone's id; `None` is the one Windows uses by default.
    pub rec_mic_device: Option<String>,
    /// Clicks show in the video as rings: color `#rrggbb`, size 0 to 100 (50 is medium), filled or an
    /// outline, growing and fading or still while the button is held.
    pub rec_clicks: bool,
    pub click_color: String,
    pub click_size: u8,
    pub click_fill: bool,
    pub click_animate: bool,
    /// The keys typed show at the bottom of the video, listened to in every application while recording:
    /// every key or the combinations only, where, how big (0 to 100), dark or light.
    pub rec_keys: bool,
    pub keys_all: bool,
    pub keys_position: KeysPosition,
    pub keys_size: u8,
    pub keys_light: bool,
    /// Video: frames per second (30 or 60), largest size, brought back to 100 % from a dense screen.
    pub video_fps: u8,
    pub video_max: VideoMax,
    pub video_downscale: bool,
    /// Sound: mono, and the microphone and the PC's sound on two tracks instead of mixed into one.
    pub audio_mono: bool,
    pub audio_separate: bool,
    /// GIF: frames per second, width in pixels (0 keeps the recorded one), lighter by leaving unchanged
    /// pixels transparent, care given to the colors (1 to 100); the recorded MP4 kept next to it.
    pub gif_fps: u8,
    pub gif_width: u16,
    pub gif_optimize: bool,
    pub gif_quality: u8,
    pub gif_keep_mp4: bool,
}

/// Where the keys typed show in a video, along its bottom edge.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum KeysPosition {
    #[default]
    Center,
    Left,
    Right,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImageAction {
    Copy,
    Save,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VideoAction {
    Mp4,
    Gif,
}

/// Largest size of a recorded video.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum VideoMax {
    #[default]
    Origin,
    P1080,
    P720,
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
    /// Reveal the saved file in Explorer only after a successful automatic save.
    pub reveal: bool,
    /// Recordings only: the retouch opens on it.
    pub retouch: bool,
    /// Images only: the editor opens on it, and it is pinned to the screen.
    pub editor: bool,
    pub pin: bool,
}

pub const TEMPLATE: &str = "KeenShot {year}-{month}-{day} {hour}.{minute}.{second}";

/// The editor's tools, as `Editor.tsx` names them, and their factory letters (`TOOLS` in `Editor.tsx` keeps the same, `editor/keys.test.mjs` checks it).
pub const EDITOR_KEYS: [(&str, char); 25] = [
    ("select", 'V'),
    ("rect", 'R'),
    ("rectf", 'F'),
    ("ell", 'O'),
    ("ellf", 'E'),
    ("line", 'L'),
    ("path", 'N'),
    ("arrow", 'A'),
    ("measure", 'W'),
    ("text", 'T'),
    ("bubble", 'U'),
    ("count", 'C'),
    ("emoji", 'J'),
    ("pencil", 'D'),
    ("hl", 'M'),
    ("textsel", 'Y'),
    ("eraser", 'G'),
    ("mask", 'P'),
    ("spot", 'H'),
    ("zoom", 'Z'),
    ("note", 'Q'),
    ("crop", 'K'),
    ("cut", 'X'),
    ("image", 'I'),
    ("background", 'B'),
];

/// Every tool on its factory letter.
pub fn editor_keys() -> BTreeMap<String, char> {
    EDITOR_KEYS
        .iter()
        .map(|&(tool, key)| (tool.to_string(), key))
        .collect()
}

/// `keys` as the editor reads them: every known tool once, on a letter of A to Z in capitals, no letter twice. A
/// lower-case letter is raised, an unknown tool dropped, a missing one takes its factory letter; anything else (not a
/// letter, a letter twice) gives back the factory letters, whole.
fn sound_keys(keys: &BTreeMap<String, char>) -> BTreeMap<String, char> {
    let kept: BTreeMap<String, char> = EDITOR_KEYS
        .iter()
        .map(|&(tool, key)| {
            let set = keys.get(tool).map_or(key, char::to_ascii_uppercase);
            (tool.to_string(), set)
        })
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    match kept
        .values()
        .all(|key| key.is_ascii_uppercase() && seen.insert(*key))
    {
        true => kept,
        false => editor_keys(),
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            folder: None,
            project_folder: None,
            export_folder: None,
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
            text_language: None,
            text_lines: true,
            style_preset: None,
            style_shuffle: false,
            history_days: 7,
            language: Language::System,
            theme: Theme::System,
            solid: false,
            tray_click: TrayClick::Area,
            tray_icon: true,
            onboarded: false,
            autostart: false,
            links: false,
            agents: false,
            agent_image_max: 1568,
            redact_agents: true,
            redact_kinds: Kind::ALL.to_vec(),
            updates: true,
            shortcuts: shortcuts::defaults(),
            shortcuts_upgraded: true,
            editor_keys: editor_keys(),
            thumb_corner: Corner::BottomRight,
            thumb_size: 3,
            thumb_auto_close: true,
            thumb_delay: 5,
            thumb_drop_close: true,
            pin_round: true,
            pin_border: false,
            editor_hide_after_copy: false,
            image_action: ImageAction::Copy,
            image_close: false,
            video_action: VideoAction::Mp4,
            video_close: None,
            after_recording: After {
                thumbnail: true,
                copy: false,
                save: true,
                ..After::NONE
            },
            edit_project: true,
            demo: Demo::default(),
            project_look: ProjectLook::default(),
            rec_bar: true,
            rec_countdown: false,
            rec_countdown_seconds: 3,
            rec_dim: true,
            rec_dim_only: false,
            rec_cursor: true,
            rec_mic: false,
            rec_system: false,
            rec_gif: false,
            rec_mic_device: None,
            rec_clicks: true,
            click_color: "#ffffff".into(),
            click_size: 50,
            click_fill: false,
            click_animate: true,
            rec_keys: false,
            keys_all: false,
            keys_position: KeysPosition::Center,
            keys_size: 50,
            keys_light: false,
            video_fps: 30,
            video_max: VideoMax::Origin,
            video_downscale: false,
            audio_mono: false,
            audio_separate: false,
            gif_fps: 15,
            gif_width: 800,
            gif_optimize: true,
            gif_quality: 80,
            gif_keep_mp4: false,
        }
    }
}

/// What a take of a video project prepares and shows around the film when the profile is `on`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Demo {
    pub on: bool,
    /// Of the countdown, 0 to 10; 0 for none.
    pub seconds: u8,
    /// The proportions given to the area (`16:9`), empty for free ones.
    pub ratio: String,
    /// The desktop icons are hidden during the take.
    pub hide_icons: bool,
    pub bar: BarLayout,
    /// KeenShot's own shortcuts shown on the bar.
    pub aids: bool,
    pub prompter: bool,
    /// Of its letters, in pixels.
    pub prompter_size: u8,
    /// Lines a minute.
    pub prompter_speed: u8,
    pub prompter_opacity: u8,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum BarLayout {
    #[default]
    Full,
    Compact,
    Vertical,
}

impl Default for Demo {
    fn default() -> Self {
        Demo {
            on: false,
            seconds: 3,
            ratio: String::new(),
            hide_icons: true,
            bar: BarLayout::Compact,
            aids: true,
            prompter: false,
            prompter_size: 28,
            prompter_speed: 20,
            prompter_opacity: 90,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectLook {
    pub bar_place: BarPlace,
    /// In percent. The stop button stays opaque.
    pub bar_opacity: u8,
    /// `#rrggbb`.
    pub frame_color: String,
    /// In pixels, outside the area.
    pub frame_width: u8,
    /// How dark the screen gets around the area, in percent.
    pub frame_dim: u8,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum BarPlace {
    /// Under the area, or where it fits.
    #[default]
    Area,
    Top,
    Bottom,
    Left,
    Right,
}

impl Default for ProjectLook {
    fn default() -> Self {
        ProjectLook {
            bar_place: BarPlace::Area,
            bar_opacity: 100,
            frame_color: "#ffffff".into(),
            frame_width: 1,
            frame_dim: 52,
        }
    }
}

impl After {
    /// Nothing at all, to start a literal from.
    pub const NONE: After = After {
        thumbnail: false,
        copy: false,
        save: false,
        reveal: false,
        retouch: false,
        editor: false,
        pin: false,
    };
}

impl Default for After {
    fn default() -> Self {
        After {
            thumbnail: true,
            copy: true,
            save: true,
            ..After::NONE
        }
    }
}

pub struct Store(Mutex<Settings>);

#[cfg(test)]
pub fn trial_store(settings: Settings) -> Store {
    Store(Mutex::new(settings))
}

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    #[cfg(test)]
    if let Some(root) = app.try_state::<PathBuf>() {
        return Ok(root.join("settings.json"));
    }
    Ok(crate::data_dir(app)?.join("settings.json"))
}

/// The settings of a file. A field that does not read (a value of another version, a number out of its range) takes
/// its factory value, not the whole file; the error says the file needs setting aside all the same.
fn parse(text: &str) -> (Settings, Option<serde_json::Error>) {
    // Notepad may start the file with a byte order mark.
    let text = text.trim_start_matches('\u{feff}');
    let error = match serde_json::from_str(text) {
        Ok(settings) => return (settings, None),
        Err(error) => error,
    };
    let mut kept = serde_json::to_value(Settings::default()).unwrap_or_default();
    if let (Ok(serde_json::Value::Object(file)), Some(fields)) =
        (serde_json::from_str(text), kept.as_object_mut())
    {
        for (key, value) in file {
            let before = fields.insert(key.clone(), value);
            if serde_json::from_value::<Settings>(serde_json::Value::Object(fields.clone()))
                .is_err()
            {
                match before {
                    Some(before) => fields.insert(key, before),
                    None => fields.remove(&key),
                };
            }
        }
    }
    (
        serde_json::from_value(kept).unwrap_or_default(),
        Some(error),
    )
}

/// The settings saved last time. A file KeenShot cannot read or understand is kept aside as
/// `settings.json.<seconds>.bad`, one per time, instead of being overwritten by the next change; what of it reads
/// is kept.
pub fn load(app: &AppHandle) -> Store {
    let settings = file(app).ok().and_then(|path| {
        // Whether the file is now aside: only then may what of it reads be written in its place.
        let aside = |error: &dyn std::fmt::Display| {
            eprintln!("settings: {error}");
            let seconds = std::time::UNIX_EPOCH
                .elapsed()
                .map_or(0, |time| time.as_secs());
            fs::rename(&path, path.with_extension(format!("json.{seconds}.bad"))).is_ok()
        };
        // ponytail: still locked after 2 s, it cannot be set aside either, and the next change writes over it.
        match crate::read_held(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => {
                aside(&error);
                None
            }
            Ok(text) => {
                let (settings, error) = parse(&text);
                Some((settings, error.is_some_and(|error| aside(&error))))
            }
        }
    });
    let (mut settings, salvaged) = settings.unwrap_or_default();
    // Once: a shortcut the user sets later on three modifiers stays there.
    if !settings.shortcuts_upgraded {
        shortcuts::upgrade(&mut settings.shortcuts);
        settings.shortcuts_upgraded = true;
    }
    // `USAGE.md` says where the file is, so a hand edit may leave the bounds.
    bound(&mut settings);
    // What of a file set aside reads is written in its place: otherwise the next launch finds no file at all.
    if salvaged {
        let written = file(app).and_then(|path| {
            crate::write_whole(
                &path,
                &serde_json::to_vec_pretty(&settings).map_err(crate::text)?,
            )
        });
        if let Err(error) = written {
            eprintln!("settings: {error}");
        }
    }
    Store(Mutex::new(settings))
}

pub fn get(app: &AppHandle) -> Settings {
    app.state::<Store>().0.lock().unwrap().clone()
}

impl Settings {
    /// The shortcut of `action`; one the file does not name keeps its factory keys.
    pub fn binding(&self, action: Action) -> Binding {
        self.shortcuts
            .get(&action)
            .cloned()
            .unwrap_or_else(|| shortcuts::defaults().remove(&action).unwrap_or_default())
    }

    /// Puts editor tool `tool` on `key`, a letter of A to Z in either case. Fails with `conflict:<tool>` when another
    /// tool has that letter, and on a tool or a key the editor does not know.
    pub fn set_editor_key(&mut self, tool: &str, key: &str) -> Result<(), String> {
        if !EDITOR_KEYS.iter().any(|&(known, _)| known == tool) {
            return Err(format!("unknown tool {tool}"));
        }
        let mut chars = key.chars();
        let key = match (chars.next(), chars.next()) {
            (Some(key), None) if key.is_ascii_alphabetic() => key.to_ascii_uppercase(),
            _ => return Err(format!("not a letter: {key}")),
        };
        if let Some((other, _)) = self
            .editor_keys
            .iter()
            .find(|(other, held)| **held == key && other.as_str() != tool)
        {
            return Err(format!("conflict:{other}"));
        }
        self.editor_keys.insert(tool.to_string(), key);
        Ok(())
    }

    /// Whether the interface speaks French: the setting, or Windows' language.
    pub fn french(&self) -> bool {
        match self.language {
            Language::Fr => true,
            Language::En => false,
            Language::System => {
                // SAFETY: no argument, no pointer: reads the user's UI language.
                (unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3FF)
                    == 0x0C
            }
        }
    }
}

fn update_or_report(app: &AppHandle, change: impl FnOnce(&mut Settings)) {
    // The image or the video is already out: a full disk only loses the habit.
    if let Err(error) = update(app, change) {
        eprintln!("remember the last action: {error}");
    }
}

pub fn remember_image(app: &AppHandle, action: ImageAction, close: bool) {
    let now = get(app);
    if (now.image_action, now.image_close) != (action, close) {
        update_or_report(app, |settings| {
            (settings.image_action, settings.image_close) = (action, close)
        });
    }
}

/// `close` is `None` while the user left the window's own habit alone.
pub fn remember_video(app: &AppHandle, gif: bool, close: Option<bool>) {
    let now = get(app);
    let action = if gif {
        VideoAction::Gif
    } else {
        VideoAction::Mp4
    };
    let close = close.or(now.video_close);
    if (now.video_action, now.video_close) != (action, close) {
        update_or_report(app, |settings| {
            (settings.video_action, settings.video_close) = (action, close)
        });
    }
}

/// Changes the settings, keeps them within bounds and writes them. Returns what is now in force; a change that could
/// not be written is not in force, but for agents turned off: they are off until KeenShot quits all the same, and the
/// error still comes back.
pub fn update(app: &AppHandle, change: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
    let store = app.state::<Store>();
    let mut settings = store.0.lock().unwrap();
    let mut next = settings.clone();
    change(&mut next);
    bound(&mut next);
    let revoked = settings.agents && !next.agents;
    let written = file(app).and_then(|file| {
        crate::write_whole(
            &file,
            &serde_json::to_vec_pretty(&next).map_err(crate::text)?,
        )
    });
    if let Err(error) = written {
        if !revoked {
            return Err(error);
        }
        next = Settings {
            agents: false,
            ..settings.clone()
        };
        *settings = next;
        let _ = app.emit("settings:changed", &*settings);
        drop(settings);
        crate::agent::revoke(app);
        return Err(error);
    }
    *settings = next;
    // Every page follows at once: language, theme, sizes.
    let _ = app.emit("settings:changed", &*settings);
    let now = settings.clone();
    // Released first: what the agents had under way reads the settings as it ends.
    drop(settings);
    if revoked {
        crate::agent::revoke(app);
    }
    Ok(now)
}

fn sound_color(color: &mut String) {
    let sound = color
        .strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
    if !sound {
        *color = "#ffffff".into();
    }
}

/// Brings every setting back within its bounds, so no reader has to check them again.
fn bound(settings: &mut Settings) {
    settings.after.reveal &= settings.after.save;
    settings.after_recording.reveal &= settings.after_recording.save;
    settings.quality = settings.quality.clamp(1, 100);
    settings.timer = settings.timer.clamp(1, 99);
    settings.window_margin = settings.window_margin.clamp(1, 7);
    settings.history_days = settings.history_days.min(30);
    settings.agent_image_max = settings.agent_image_max.clamp(512, 2576);
    settings.thumb_size = settings.thumb_size.clamp(1, 5);
    settings.thumb_delay = settings.thumb_delay.clamp(1, 60);
    settings.rec_countdown_seconds = settings.rec_countdown_seconds.clamp(1, 10);
    if settings.video_fps != 60 {
        settings.video_fps = 30;
    }
    settings.gif_fps = settings.gif_fps.clamp(5, 30);
    settings.gif_quality = settings.gif_quality.clamp(1, 100);
    settings.editor_keys = sound_keys(&settings.editor_keys);
    settings.click_size = settings.click_size.min(100);
    settings.keys_size = settings.keys_size.min(100);
    sound_color(&mut settings.click_color);
    let (demo, look) = (&mut settings.demo, &mut settings.project_look);
    demo.seconds = demo.seconds.min(10);
    demo.prompter_size = demo.prompter_size.clamp(16, 72);
    demo.prompter_speed = demo.prompter_speed.clamp(5, 120);
    demo.prompter_opacity = demo.prompter_opacity.clamp(60, 100);
    // The page looks it up in its list: another text is no proportion.
    if demo.ratio.len() > 8 {
        demo.ratio.clear();
    }
    look.bar_opacity = look.bar_opacity.clamp(40, 100);
    look.frame_width = look.frame_width.clamp(1, 12);
    look.frame_dim = look.frame_dim.min(80);
    sound_color(&mut look.frame_color);
    if settings.template.trim().is_empty() {
        settings.template = TEMPLATE.into();
    }
}

/// The same private and temporary roots apply to all destinations.
pub fn roots(app: &AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let data = crate::data_dir(app)?;
    #[cfg(test)]
    if let Some(root) = app.try_state::<PathBuf>() {
        return Ok((data, root.join("cache")));
    }
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    fs::create_dir_all(&data).map_err(crate::text)?;
    Ok((data, std::env::temp_dir()))
}

pub fn captures(app: &AppHandle) -> Result<(PathBuf, bool), String> {
    match get(app).folder {
        Some(folder) => Ok((folder, false)),
        None => Ok((
            app.path()
                .picture_dir()
                .map_err(crate::text)?
                .join("KeenShot"),
            true,
        )),
    }
}

pub fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    let (path, default) = captures(app)?;
    let (data, temp) = roots(app)?;
    check_folder(&path, &data, &temp, default)?;
    Ok(path)
}

// Only the factory Pictures subfolder may be created automatically.
// Never recreate a user's vanished destination or silently switch folders.
pub fn check_folder(
    path: &Path,
    data: &Path,
    temp: &Path,
    default: bool,
) -> Result<Option<fs::File>, String> {
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    {
        let storage = crate::video_project::storage::Storage { data, temp };
        if default {
            let _guard = storage.output_folder(path.parent().ok_or("missing pictures")?)?;
            match fs::create_dir(path) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(crate::text(e)),
                _ => (),
            }
        }
        storage.output_folder(path).map(Some)
    }
    #[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
    {
        destination(path, data, temp)?;
        if default {
            fs::create_dir_all(path).map_err(crate::text)?;
        } else if !path.is_dir() {
            return Err("missing destination".into());
        }
        Ok(None)
    }
}

/// Resolve junctions and case aliases even when the last directories do not exist yet.
pub fn destination(path: &Path, data: &Path, temp: &Path) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{
        GetFileAttributesW, FILE_ATTRIBUTE_REPARSE_POINT, INVALID_FILE_ATTRIBUTES,
    };

    fn resolved(path: &Path) -> Result<PathBuf, String> {
        let absolute = std::path::absolute(path).map_err(crate::text)?;
        for parent in absolute.ancestors() {
            match fs::canonicalize(parent) {
                Ok(mut real) => {
                    if parent != absolute {
                        real.push(absolute.strip_prefix(parent).map_err(crate::text)?);
                    }
                    return Ok(PathBuf::from(real.to_string_lossy().to_lowercase()));
                }
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(crate::text(error)),
            }
        }
        Err("cannot resolve folder".into())
    }

    let path = resolved(path)?;
    let roaming = data.parent().ok_or("no data parent")?;
    // Resolve each parent once. Recheck every leaf on each request so a newly
    // created junction can never inherit a previous destination's permission.
    for (parent, names) in [
        (roaming, &["app.keenshot", "app.keenshot.dev"][..]),
        (temp, &["KeenShot", "app.keenshot", "app.keenshot.dev"][..]),
    ] {
        let real = resolved(parent)?;
        for name in names {
            let root = parent.join(name);
            let root_name = HSTRING::from(root.as_path());
            // SAFETY: the UTF-16 path is terminated and lives through the call.
            let attributes = unsafe { GetFileAttributesW(&root_name) };
            let redirected = if attributes == INVALID_FILE_ATTRIBUTES {
                let error = std::io::Error::last_os_error();
                if error.kind() != ErrorKind::NotFound {
                    return Err(crate::text(error));
                }
                false
            } else {
                attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            };
            if path.starts_with(real.join(name.to_ascii_lowercase()))
                || (redirected && path.starts_with(resolved(&root)?))
            {
                return Err("reserved KeenShot folder".into());
            }
        }
    }
    Ok(())
}

/// Probe with a real write, even on a volume where an empty file still fits.
pub fn probe(folder: &Path) -> Result<(), String> {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
    let probe = folder.join(format!(
        ".keenshot-{:?}",
        windows::core::GUID::new().map_err(crate::text)?
    ));
    let mut file = fs::File::options()
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(probe)
        .map_err(crate::text)?;
    file.write_all(&[0])
        .and_then(|_| file.sync_all())
        .map_err(crate::text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revealing_is_opt_in_per_medium_and_requires_saving() {
        let (mut settings, error) =
            super::parse(r#"{"after":{"save":true},"afterRecording":{"save":false}}"#);
        assert!(error.is_none());
        assert!(settings.edit_project);
        assert!(!settings.after.reveal && !settings.after_recording.reveal);
        settings.after.reveal = true;
        settings.after_recording.reveal = true;
        super::bound(&mut settings);
        assert!(settings.after.reveal && !settings.after_recording.reveal);
        let (again, error) = parse(&serde_json::to_string(&settings).unwrap());
        assert!(error.is_none());
        assert!(again.after.reveal && !again.after_recording.reveal);
    }

    #[test]
    fn files_configured_saves_cannot_target_managed_folders() {
        let root = std::env::temp_dir().join(format!("dest-{}", std::process::id()));
        let data = root.join("app.keenshot");
        let temp = root.join("tmp");
        fs::create_dir_all(data.join("history")).unwrap();
        let pictures = root.join("pictures/KeenShot");
        destination(&pictures, &data, &temp).unwrap();
        destination(&root.join("app.keenshot-copy"), &data, &temp).unwrap();
        for path in [
            data.join("HISTORY"),
            data.join("history/../agent"),
            data.join("feedback/1"),
            data.join("history-projects"),
            root.join("app.keenshot.dev/recording"),
            temp.join("KeenShot"),
            temp.join("app.keenshot.dev/session-1"),
        ] {
            assert!(
                destination(&path, &data, &temp).is_err(),
                "accepted {path:?}"
            );
        }
        // Repeat after the reserved directories appear on disk.
        for path in [
            &pictures,
            &root.join("app.keenshot.dev"),
            &temp.join("KeenShot"),
            &temp.join("app.keenshot"),
            &temp.join("app.keenshot.dev"),
        ] {
            fs::create_dir_all(path).unwrap();
        }
        destination(&pictures, &data, &temp).unwrap();
        assert!(destination(&temp.join("KeenShot"), &data, &temp).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_old_file_without_editor_keys_has_the_factory_letters() {
        let (mut settings, error) = parse("{\"timer\": 3}");
        assert!(error.is_none());
        bound(&mut settings);
        assert_eq!(settings.editor_keys, editor_keys());
        assert_eq!(settings.editor_keys["measure"], 'W');
        assert_eq!(settings.editor_keys["textsel"], 'Y');
    }

    #[test]
    fn editor_keys_from_a_file_are_made_sound() {
        let mut keys = editor_keys();
        keys.insert("select".into(), 's');
        keys.insert("ghost".into(), 'Q');
        keys.remove("crop");
        assert_eq!(sound_keys(&keys)["select"], 'S');
        assert!(!sound_keys(&keys).contains_key("ghost"));
        assert_eq!(sound_keys(&keys)["crop"], 'K');
        // A letter twice, or not a letter, gives every tool its factory letter back.
        keys.insert("rect".into(), 'S');
        assert_eq!(sound_keys(&keys), editor_keys());
        let mut digit = editor_keys();
        digit.insert("rect".into(), '1');
        assert_eq!(sound_keys(&digit), editor_keys());
    }

    #[test]
    fn a_letter_another_tool_has_is_refused_with_its_name() {
        let mut settings = Settings::default();
        assert_eq!(
            settings.set_editor_key("select", "r"),
            Err("conflict:rect".into())
        );
        assert_eq!(settings.editor_keys["select"], 'V');
        assert_eq!(settings.set_editor_key("select", "s"), Ok(()));
        assert_eq!(settings.editor_keys["select"], 'S');
        // Its own letter again, and the one it left, are free.
        assert_eq!(settings.set_editor_key("select", "S"), Ok(()));
        assert_eq!(settings.set_editor_key("rect", "v"), Ok(()));
        for (tool, key) in [
            ("ghost", "A"),
            ("rect", "1"),
            ("rect", "AB"),
            ("rect", ""),
            ("rect", "é"),
        ] {
            assert!(settings.set_editor_key(tool, key).is_err(), "{tool} {key}");
        }
        assert_eq!(sound_keys(&settings.editor_keys), settings.editor_keys);
    }

    #[test]
    fn a_field_that_does_not_read_keeps_the_others() {
        // Saved by Notepad, a number out of its range, a theme of another version, a shortcut without `on`.
        let (settings, error) = parse(
            "\u{feff}{\"timer\": 300, \"quality\": 50, \"theme\": \"nope\", \"onboarded\": true, \
             \"shortcuts\": {\"area\": {\"keys\": \"PrintScreen\"}}}",
        );
        assert!(error.is_some(), "the file is still set aside");
        assert_eq!(settings.quality, 50);
        assert!(settings.onboarded);
        assert_eq!(settings.timer, Settings::default().timer);
        assert!(matches!(settings.theme, Theme::System));
        assert_eq!(
            settings.shortcuts[&Action::Area],
            Binding {
                keys: "PrintScreen".into(),
                on: true
            }
        );
        assert!(
            parse("{\"quality\": 50}").1.is_none(),
            "a good file is not set aside"
        );
    }

    /// `fixtures/settings.json` holds every setting as the published versions write it (they only ever added
    /// fields), each at a value that is not the factory one. Add a line there for a new setting; a line that has to
    /// change or go is a setting users lose at the update.
    #[test]
    fn a_file_of_a_published_version_reads_whole() {
        let text = include_str!("../fixtures/settings.json");
        let file: serde_json::Value = serde_json::from_str(text).unwrap();
        let (mut settings, error) = parse(text);
        assert!(error.is_none(), "the file is set aside: {error:?}");
        bound(&mut settings);
        let read = serde_json::to_value(&settings).unwrap();
        let factory = serde_json::to_value(Settings::default()).unwrap();
        for (key, value) in read.as_object().unwrap() {
            assert_eq!(file.get(key), Some(value), "{key} is not read as written");
            assert_ne!(
                value, &factory[key],
                "{key} holds its factory value: losing it would not show"
            );
        }
        assert_eq!(read, file, "a setting of the file is no longer read");
    }
}
