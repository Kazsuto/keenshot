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
        /// The disk is nearly full: finishing the take needs what is left.
        Space,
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

    /// What becomes of the mouse pointer in a take.
    #[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
    #[serde(rename_all = "camelCase")]
    pub enum Cursor {
        /// In the pictures, for good.
        Filmed,
        /// Out of the pictures, and drawn again from the gestures.
        Rebuilt,
        Hidden,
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
        pub cursor: Cursor,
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
        /// Shows or hides the drawing tools.
        Tools,
        /// Draws, or uses the application under the drawings.
        Draw,
        Pen(Pen),
        Order(Order),
        /// Gives the keyboard back to the application a click on the bar took it from.
        Release,
    }

    #[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Debug, Default)]
    #[serde(rename_all = "camelCase")]
    pub enum Tool {
        Select,
        #[default]
        Pencil,
        Hl,
        Arrow,
        Rect,
        Rectf,
        Ell,
        Ellf,
        Text,
    }

    #[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
    #[serde(deny_unknown_fields)]
    pub struct Pen {
        pub tool: Tool,
        /// `#rrggbb`.
        pub color: String,
        /// 1 to 3.
        pub size: u8,
    }

    impl Default for Pen {
        fn default() -> Self {
            Pen {
                tool: Tool::default(),
                color: "#ff453a".into(),
                size: 2,
            }
        }
    }

    impl Pen {
        pub fn valid(&self) -> bool {
            let hex = self.color.strip_prefix('#');
            (1..=3).contains(&self.size)
                && hex.is_some_and(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        }
    }

    /// What the bar asks of the drawings on screen.
    #[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Debug)]
    #[serde(rename_all = "camelCase")]
    pub enum Order {
        Undo,
        Redo,
        Delete,
        Clear,
        /// Lays down the picture on the clipboard.
        Paste,
    }

    /// What the page over the film says of itself.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub enum Drawn {
        /// The drawings on screen, from the back to the front, by the name of their record.
        Show {
            round: u32,
            shown: Vec<String>,
            /// Those it can bring back: their records stay.
            past: Vec<String>,
            state: Held,
        },
        /// A text is being typed, or no longer.
        Keyboard(bool),
    }

    /// What the orders of the bar can act on now.
    #[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Debug, Default)]
    #[serde(deny_unknown_fields)]
    pub struct Held {
        pub undo: bool,
        pub redo: bool,
        pub picked: bool,
        pub any: bool,
    }

    /// The drawing tools of the take.
    #[derive(Serialize, Clone, PartialEq, Debug, Default)]
    pub struct Board {
        /// The tools show in the bar.
        pub open: bool,
        /// The pointer draws. Otherwise it goes through to the application.
        pub active: bool,
        pub pen: Pen,
        pub held: Held,
        /// Another take: what was drawn before is gone.
        pub round: u32,
        /// The film, in pixels.
        pub film: (u32, u32),
        /// No other drawing fits in this take.
        pub full: bool,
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
    /// The film has no pointer but the one its gestures give.
    pub rebuilt: bool,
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
    #[cfg(any(test, all(debug_assertions, feature = "studio")))]
    pub board: Board,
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
            let count = self.aids.len() as f64;
            // Three on a line, or one under the other.
            let lines = 16. * (count / 3.).ceil();
            let (width, height, aids) = match (self.layout, apps > 0.) {
                (BarLayout::Full, _) => (558., 92. + 18. * apps, 6. + lines),
                (BarLayout::Compact, _) => (360., 108. + 34. * apps, 14. + lines),
                // The microphone and the sound of the PC each have their line.
                (BarLayout::Vertical, false) if self.mic && self.system => {
                    (208., 192., 10. + 16. * count)
                }
                (BarLayout::Vertical, false) => (208., 172., 10. + 16. * count),
                (BarLayout::Vertical, true) => (208., 150. + 52. * apps, 10. + 16. * count),
            };
            let aids = if count > 0. { aids } else { 0. };
            let tools = match (self.board.open, self.layout) {
                (false, _) => 0.,
                (true, BarLayout::Full) => 88.,
                (true, BarLayout::Compact) => 124.,
                (true, BarLayout::Vertical) => 224.,
            };
            (width, height + aids + tools)
        }
        #[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
        (558., 92.)
    }
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub use super::project::live::{control, draw, probe, prompter, start};

/// A drawing goes to the take the window lies over, or to the project it edits.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn keep(window: &tauri::WebviewWindow, record: &[u8]) -> Result<String, String> {
    match window.label().starts_with("project-") {
        true => crate::retouch::studio::keep(window, record),
        false => super::project::live::keep(window, record),
    }
}

/// The picture on the clipboard, read when the user asks to lay it down and never before. The project keeps it once, no
/// larger than its film: its name, then its PNG.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub fn paste(window: &tauri::WebviewWindow) -> Result<tauri::ipc::Response, String> {
    let film = match window.label().starts_with("project-") {
        true => crate::retouch::studio::film(window),
        false => super::project::live::film(window),
    }?;
    let image = super::project::live::clipboard(window)?;
    let image = crate::thumbs::fitted(&image, (film.0.into(), film.1.into()));
    let png = crate::output::encode(&image, crate::output::Format::Png, 100)?;
    let name = keep(window, &png)?;
    Ok(tauri::ipc::Response::new([name.as_bytes(), &png].concat()))
}

#[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
pub use disabled::*;

#[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
mod disabled {
    use super::*;
    use tauri::WebviewWindow;

    pub type Plan = serde::de::IgnoredAny;
    pub type Probe = serde::de::IgnoredAny;
    pub type Control = serde::de::IgnoredAny;
    pub type Drawn = serde::de::IgnoredAny;

    pub fn probe(_: WebviewWindow, _: Probe) -> Result<Levels, String> {
        Err("unavailable".into())
    }

    pub fn start(_: WebviewWindow, _: Plan) -> Result<(), String> {
        Err("unavailable".into())
    }

    pub fn control(_: WebviewWindow, _: Control) -> Result<(), String> {
        Err("unavailable".into())
    }

    pub fn keep(_: &WebviewWindow, _: &[u8]) -> Result<String, String> {
        Err("unavailable".into())
    }

    pub fn paste(_: &WebviewWindow) -> Result<tauri::ipc::Response, String> {
        Err("unavailable".into())
    }

    pub fn draw(_: WebviewWindow, _: Drawn) -> Result<(), String> {
        Err("unavailable".into())
    }

    pub fn prompter(_: WebviewWindow, _: Option<String>) -> Result<String, String> {
        Err("unavailable".into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pasted_picture_is_no_larger_than_the_film() {
        for (size, expected) in [
            ((8000, 6000), (1440, 1080)),
            ((12_000, 10), (1920, 2)),
            ((1920, 1080), (1920, 1080)),
            ((40, 20), (40, 20)),
        ] {
            let image = image::RgbaImage::new(size.0, size.1);
            let fitted = crate::thumbs::fitted(&image, (1920., 1080.));
            assert_eq!(fitted.dimensions(), expected);
        }
    }
}
