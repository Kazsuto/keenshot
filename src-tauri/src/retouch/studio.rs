//! Private video documents use a different window label and permissions
//! from Quick. No file path from a page ever becomes a project source.

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
mod decoder;
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
mod documents;
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
mod native;
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
mod portions;
#[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
pub use disabled::*;
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub use documents::*;
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
use portions::Portions;

#[cfg(not(any(test, all(debug_assertions, feature = "studio"))))]
mod disabled {
    use tauri::{AppHandle, WebviewWindow};
    pub type Open = serde::de::IgnoredAny;
    pub type Action = serde::de::IgnoredAny;
    pub type Order = serde::de::IgnoredAny;
    pub fn control(
        _: WebviewWindow,
        _: String,
        _: u64,
        _: Order,
        _: Option<tauri::ipc::JavaScriptChannelId>,
    ) -> Result<(i64, i64), String> {
        Err("unavailable".into())
    }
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
