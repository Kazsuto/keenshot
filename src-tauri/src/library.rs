//! The library: every capture file at the top of the captures folder, in a window of its own (`Library.tsx`).
//! The UI names a file by its name in that folder, never by a path; a deletion goes to the recycle bin.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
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
                created: time
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| since.as_millis() as u64),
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
        Action::Annotate => editor::open_path(app, path),
        Action::Pin => crate::pins::open(app, editor::Image::File(path), Default::default()),
        Action::Reveal => shell::reveal(&path),
        Action::Trash => shell::recycle(&path),
        Action::Drag => drag(app, path),
    }
}

/// The picture of a tile, for a `tile://` address: `?library=<name>` names a file of the captures folder,
/// `?history=<id>` a copy of the history. Shrunk to cover twice a tile of 120 × 80, as PNG, so the page never
/// decodes a whole capture for a tile; a video gives its first frame. A file the core does not decode (WebP,
/// AVIF, GIF) is sent whole, for the page to decode as before. Returns the bytes and their content type.
pub fn tile(app: &AppHandle, address: &str) -> Result<(Vec<u8>, &'static str), String> {
    let address = tauri::Url::parse(address).map_err(crate::text)?;
    let path = match address.query_pairs().next() {
        Some((key, name)) if key == "library" => path(app, &name)?,
        Some((key, id)) if key == "history" => {
            crate::history::copy_of(app, id.parse().map_err(crate::text)?)?
        }
        _ => return Err(format!("{address} names no file")),
    };
    let _turn = Turn::take();
    let image = match crate::retouch::is_video(&path) {
        // The first frame made small by Media Foundation, wide enough to cover a 16:9 tile: no length is read.
        true => {
            crate::media::Frames::open(&path, Some(480))?
                .next()?
                .ok_or("the video has no frame")?
                .1
        }
        false => match crate::history::decode(&path) {
            Ok(image) => image,
            Err(_) => return Ok((fs::read(&path).map_err(crate::text)?, image_type(&path))),
        },
    };
    let cover = (240.0 / image.width() as f64).max(160.0 / image.height() as f64);
    let png = crate::output::encode(&thumbs::scaled(&image, cover), Format::Png, 100)?;
    Ok((png, "image/png"))
}

/// The content type of an image file sent whole, by its extension (`shell::IMAGES`).
fn image_type(path: &Path) -> &'static str {
    let extension = path.extension().and_then(|extension| extension.to_str());
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("bmp") => "image/bmp",
        Some("gif") => "image/gif",
        _ => "application/octet-stream",
    }
}

/// A place among the few tiles made at once: a page opening on a hundred 4K captures would otherwise decode
/// them all together, each taking its 33 MB. Given back when dropped.
struct Turn;

const AT_ONCE: usize = 4;
static MAKING: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

impl Turn {
    fn take() -> Turn {
        let mut making = FREED
            .wait_while(MAKING.lock().unwrap(), |making| *making >= AT_ONCE)
            .unwrap();
        *making += 1;
        Turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *MAKING.lock().unwrap() -= 1;
        FREED.notify_one();
    }
}

/// Drags the file to another application, as a thumbnail does, until the mouse button is released.
fn drag(app: &AppHandle, path: PathBuf) -> Result<(), String> {
    // The core reads PNG and JPEG; other files drag without a picture.
    let small = image::open(&path)
        .ok()
        .map(|image| thumbs::fitted(&image.to_rgba8(), thumbs::SIZE));
    let (dropped, _) = shell::drag_on_main(app, path, small)?;
    crate::commands::trace(format_args!("library drag dropped={dropped}"));
    Ok(())
}

/// Puts file `name` on the clipboard: its pixels, decoded by the page, and the file itself.
pub fn copy(app: &AppHandle, name: &str, image: &RgbaImage) -> Result<(), String> {
    shell::copy_image(image, Some(&path(app, name)?))
}

/// Writes a copy of file `name` in `format` next to it, the original untouched; returns the new name.
pub fn convert(
    app: &AppHandle,
    name: &str,
    image: &RgbaImage,
    format: Format,
) -> Result<String, String> {
    let original = path(app, name)?;
    let stem = original
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or("the file has no name")?;
    convert_in(&settings::folder(app)?, stem, format, |target| {
        thumbs::write(app, image, target)
    })
}

fn convert_in(
    folder: &Path,
    stem: &str,
    format: Format,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<String, String> {
    let target = thumbs::save_named(folder, &format!("{stem}.{}", format.extension()), write)?;
    Ok(target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_conversion_keeps_a_file_created_during_encoding() {
        let folder = std::env::temp_dir().join(format!("convert-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let other = folder.join("a.png");
        let name = convert_in(&folder, "a", Format::Png, |path| {
            fs::write(&other, b"earlier").unwrap();
            crate::write_whole(path, b"converted")
        })
        .unwrap();
        assert_eq!(fs::read(other).unwrap(), b"earlier");
        assert_eq!(name, "a (2).png");
        assert_eq!(fs::read(folder.join(name)).unwrap(), b"converted");
        fs::remove_dir_all(folder).unwrap();
    }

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
