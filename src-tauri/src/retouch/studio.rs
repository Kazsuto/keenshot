//! Private video documents use a different window label and permissions
//! from Quick. No file path from a page ever becomes a project source.

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
mod documents;
#[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
pub use disabled::*;
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub use documents::*;

#[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
mod disabled {
    use tauri::{AppHandle, WebviewWindow};
    pub type Open = serde::de::IgnoredAny;
    pub type Action = serde::de::IgnoredAny;
    pub type View = ();
    pub type Entry = ();
    pub fn list(_: &AppHandle) -> Result<Vec<Entry>, String> {
        Err("unavailable".into())
    }
    pub fn open(_: &WebviewWindow, _: Open) -> Result<(), String> {
        Err("unavailable".into())
    }
    pub fn document(_: &WebviewWindow, _: Action) -> Result<Option<View>, String> {
        Err("unavailable".into())
    }
}
