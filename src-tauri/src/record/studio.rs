//! Contract for the manual project controls. Release builds have no project engine.
use serde::Serialize;

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub use contract::*;

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
mod contract {
    use serde::Deserialize;

    #[derive(Deserialize, PartialEq, Clone, Debug, Default)]
    #[serde(deny_unknown_fields)]
    pub struct Inputs {
        pub mic: bool,
        pub system: bool,
        pub device: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct Plan {
        pub x: u32,
        pub y: u32,
        pub width: u32,
        pub height: u32,
        pub delay: u8,
        pub cursor: bool,
        pub gestures: bool,
        pub inputs: Inputs,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub enum Probe {
        Inspect,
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
    }
}

#[derive(Default, Serialize, Clone)]
pub struct Levels {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<std::path::PathBuf>,
    pub mic: Option<f32>,
    pub system: Option<f32>,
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
    pub interrupted: bool,
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub use super::project::live::{control, probe, start};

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
}
