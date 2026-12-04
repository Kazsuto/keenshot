//! The library: every capture file at the top of the captures folder, in a window of its own (`Library.tsx`).
//! The UI names a file by its name in that folder, never by a path; a deletion goes to the recycle bin.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::history::Kind;
use crate::output::Format;
use crate::{editor, settings, shell, thumbs};

#[derive(Serialize)]
pub struct File {
    name: String,
    kind: Kind,
    bytes: u64,
    /// Milliseconds since 1970.
    created: u64,
}

#[derive(Serialize)]
pub struct Listing {
    folder: PathBuf,
    files: Vec<File>,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Annotate,
    Pin,
    Reveal,
    Trash,
    Drag,
}

/// What the library lists: the images KeenShot pastes, and the videos it records.
fn kind(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "gif" => Some(Kind::Gif),
        "mp4" | "webm" => Some(Kind::Video),
        extension => shell::IMAGES.contains(&extension).then_some(Kind::Image),
    }
}

/// The files of the captures folder, its subfolders left out, and lets the pages load them.
pub fn list(app: &AppHandle) -> Result<Listing, String> {
    let folder = settings::folder(app)?;
    let _ = app.asset_protocol_scope().allow_directory(&folder, false);
    let files = fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|item| {
            let meta = item.metadata().ok().filter(|meta| meta.is_file())?;
            let kind = kind(&item.path())?;
            let time = meta.created().or_else(|_| meta.modified()).ok()?;
            Some(File {
                name: item.file_name().into_string().ok()?,
                kind,
                bytes: meta.len(),
                created: time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64),
            })
        })
        .collect();
    Ok(Listing { folder, files })
}

/// The file `name` of the captures folder. A name that would leave the folder is refused.
fn path(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    let plain = !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':']);
    let path = settings::folder(app)?.join(name);
    if !plain || kind(&path).is_none() || !path.is_file() {
        return Err(format!("{name} is not in the captures folder"));
    }
    Ok(path)
}

pub fn act(app: &AppHandle, action: Action, name: &str) -> Result<(), String> {
    crate::commands::trace(format_args!("library {action:?} {name}"));
    let path = path(app, name)?;
    match action {
        Action::Annotate if kind(&path) == Some(Kind::Video) => crate::retouch::open(app, path, None),
        Action::Annotate => editor::open(app, editor::Image::File(path), None, Default::default(), Default::default()),
        Action::Pin => crate::pins::open(app, editor::Image::File(path), Default::default()),
        Action::Reveal => shell::reveal(&path),
        Action::Trash => shell::recycle(&path),
        Action::Drag => drag(app, path),
    }
}

/// Drags the file to another application, as a thumbnail does, until the mouse button is released.
fn drag(app: &AppHandle, path: PathBuf) -> Result<(), String> {
    // The core reads PNG and JPEG; other files drag without a picture.
    let small = image::open(&path).ok().map(|image| thumbs::fitted(&image.to_rgba8(), thumbs::SIZE));
    let (dropped, _) = shell::drag_on_main(app, path, small)?;
    crate::commands::trace(format_args!("library drag dropped={dropped}"));
    Ok(())
}

/// Puts file `name` on the clipboard: its pixels, decoded by the page, and the file itself.
pub fn copy(app: &AppHandle, name: &str, image: &RgbaImage) -> Result<(), String> {
    shell::copy_image(image, Some(&path(app, name)?))
}

/// Writes a copy of file `name` in `format` next to it, the original untouched; returns the new name.
pub fn convert(app: &AppHandle, name: &str, image: &RgbaImage, format: Format) -> Result<String, String> {
    let original = path(app, name)?;
    let stem = original.file_stem().and_then(|stem| stem.to_str()).ok_or("the file has no name")?;
    let target = thumbs::free_path(&settings::folder(app)?, &format!("{stem}.{}", format.extension()));
    thumbs::write(app, image, &target)?;
    Ok(target.file_name().and_then(|name| name.to_str()).unwrap_or_default().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_lists_images_gifs_and_recordings() {
        assert_eq!(kind(Path::new("a.PNG")), Some(Kind::Image));
        assert_eq!(kind(Path::new("a.bmp")), Some(Kind::Image));
        assert_eq!(kind(Path::new("a.gif")), Some(Kind::Gif));
        assert_eq!(kind(Path::new("a.webm")), Some(Kind::Video));
        assert_eq!(kind(Path::new("a.mov")), None);
        assert_eq!(kind(Path::new("a.keenshot")), None);
    }
}
