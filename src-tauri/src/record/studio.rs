//! Contract for the manual project controls. Release builds have no project engine.
use serde::Serialize;

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub use contract::*;

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
mod contract {
    use serde::{Deserialize, Serialize};

    /// What the film really gets, next to what was asked.
    #[derive(Serialize, Clone)]
    pub struct Picture {
        pub requested: u32,
        /// New pictures written over the last recorded second. A still screen gives few.
        pub obtained: Option<u32>,
        pub source: (u32, u32),
        pub encoded: (u32, u32),
        pub encoder: Option<crate::media::Encoder>,
    }

    /// Why the take stopped by itself.
    #[derive(Serialize, Clone, Copy, PartialEq, Debug)]
    #[serde(rename_all = "camelCase")]
    pub enum Interruption {
        /// The bar, the session or the screens.
        Session,
        /// No fresh picture of the source.
        Picture,
        /// The isolated window is minimised or on another desktop.
        Hidden,
        /// It is on screen again: nothing resumes by itself.
        Back,
        /// The isolated window is gone for good.
        Closed,
        /// The pointer cannot be followed.
        Gestures,
        /// A new take could not start. This one is kept.
        Restart,
        /// The film cannot be written any more. What it holds is kept.
        Failed,
    }

    #[derive(Deserialize, PartialEq, Clone, Debug, Default)]
    #[serde(deny_unknown_fields)]
    pub struct Inputs {
        pub mic: bool,
        pub system: bool,
        pub device: Option<String>,
        /// With `system`: these applications alone. Without it, the whole PC. Never empty, so a choice that is
        /// gone cannot become the whole PC.
        #[serde(default)]
        pub apps: Option<Vec<String>>,
    }

    /// One application of the take, or of a test. Without a level its sound is not open, and its part stays silent.
    #[derive(Serialize, Clone)]
    pub struct AppLevel {
        pub name: String,
        pub level: Option<f32>,
        /// The other programs open now whose sound comes with it, the last ones first.
        pub contains: Vec<String>,
        /// There may be more: they could not all be read.
        pub stale: bool,
        /// It has no level because it ended.
        pub closed: bool,
    }

    /// The film an isolated window would give now.
    #[derive(Serialize, Clone)]
    pub struct Framing {
        pub source: (u32, u32),
        pub encoded: (u32, u32),
    }

    /// An application that can be chosen now.
    #[derive(Serialize, Clone)]
    pub struct AppChoice {
        pub id: String,
        pub name: String,
        pub level: f32,
        /// Cannot be chosen together: one contains the sound of the other.
        pub related: Vec<String>,
        pub contains: Vec<String>,
        pub stale: bool,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct Plan {
        pub x: u32,
        pub y: u32,
        pub width: u32,
        pub height: u32,
        pub delay: u8,
        /// The window to film alone, wherever it goes. Without it, the area of the screen.
        pub window: Option<isize>,
        pub cursor: bool,
        pub gestures: bool,
        pub inputs: Inputs,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub enum Probe {
        Inspect,
        /// The applications that can be chosen, and which of these ended.
        Apps(Vec<String>),
        Window(isize),
        Test(Inputs),
        Levels,
        Close,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum Control {
        Ready,
        Disable,
        Erase,
        Mark,
    }
}

#[derive(Default, Serialize, Clone)]
pub struct Levels {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<std::path::PathBuf>,
    pub mic: Option<f32>,
    pub system: Option<f32>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub apps: Vec<AppLevel>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<AppChoice>>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub closed: Vec<String>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<Framing>,
}

#[derive(Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub gestures: bool,
    pub erased: bool,
    pub erase_failed: bool,
    pub countdown: u8,
    pub mic: bool,
    pub system: bool,
    pub levels: Levels,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub picture: Option<Picture>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub interrupted: Option<Interruption>,
    /// One window is filmed, and nothing around or over it.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub isolated: bool,
    /// That window is now larger than the film: its right or its bottom is left out.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub cropped: bool,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub layout: crate::settings::BarLayout,
    /// KeenShot's own shortcuts that work now, for the bar to recall. Nothing else the user types is ever known.
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub aids: Vec<(crate::shortcuts::Action, String)>,
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub marks: usize,
}

impl Status {
    /// The bar is a column: it goes beside the area.
    pub fn vertical(&self) -> bool {
        #[cfg(any(test, all(debug_assertions, feature = "studio")))]
        return self.layout == crate::settings::BarLayout::Vertical;
        #[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
        false
    }

    /// The glass of the control bar in logical pixels, for what `RecordBar.tsx` lays out in it: each application has
    /// one line, with the programs it brings.
    pub fn bar(&self) -> (f64, f64) {
        #[cfg(any(test, all(debug_assertions, feature = "studio")))]
        {
            use crate::settings::BarLayout;
            let apps = self.levels.apps.len() as f64;
            let (width, height, aids) = match (self.layout, apps > 0.) {
                (BarLayout::Full, _) => (558., 92. + 18. * apps, 22.),
                (BarLayout::Compact, _) => (360., 108. + 34. * apps, 30.),
                // The microphone and the sound of the PC each have their line.
                (BarLayout::Vertical, false) if self.mic && self.system => (208., 192., 58.),
                (BarLayout::Vertical, false) => (208., 172., 58.),
                (BarLayout::Vertical, true) => (208., 150. + 52. * apps, 58.),
            };
            (width, height + if self.aids.is_empty() { 0. } else { aids })
        }
        #[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
        (558., 92.)
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub use super::project::live::{control, probe, prompter, start};

#[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
pub use disabled::*;

#[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
mod disabled {
    use super::*;
    use tauri::WebviewWindow;

    pub type Plan = serde::de::IgnoredAny;
    pub type Probe = serde::de::IgnoredAny;
    pub type Control = serde::de::IgnoredAny;

    pub fn probe(_: WebviewWindow, _: Probe) -> Result<Levels, String> {
        Err("unavailable".into())
    }

    pub fn start(_: WebviewWindow, _: Plan) -> Result<(), String> {
        Err("unavailable".into())
    }

    pub fn control(_: WebviewWindow, _: Control) -> Result<(), String> {
        Err("unavailable".into())
    }

    pub fn prompter(_: WebviewWindow, _: Option<String>) -> Result<String, String> {
        Err("unavailable".into())
    }
}
