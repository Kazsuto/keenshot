//! The library: every capture file at the top of the captures folder, in a window of its own (`Library.tsx`).
//! The UI names a file by its name in that folder, never by a path; a deletion goes to the recycle bin.

use std::fs;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::UNIX_EPOCH;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tauri::http::{Request, Response};
use tauri::AppHandle;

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

/// The files of the captures folder, its subfolders left out.
pub fn list(app: &AppHandle) -> Result<Listing, String> {
    let folder = settings::folder(app)?;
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

/// Check the requested parent before touching the filesystem. Do not follow a link at the leaf.
pub(crate) fn contains(folder: &Path, path: &Path) -> bool {
    path.parent() == Some(folder)
        && path
            .file_name()
            .is_some_and(|name| !name.to_string_lossy().contains(':'))
        && kind(path).is_some()
}

fn local_file(attributes: u32, tag: u32) -> bool {
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT,
    };
    use windows::Win32::System::SystemServices::{IO_REPARSE_TAG_CLOUD, IO_REPARSE_TAG_CLOUD_MASK};
    let recall = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
        || (attributes & recall.0 == 0 && tag & !IO_REPARSE_TAG_CLOUD_MASK == IO_REPARSE_TAG_CLOUD)
}

fn open_regular(path: &Path) -> Result<(fs::File, u64), String> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    let file = fs::File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(crate::text)?;
    let len = regular_size(&file)?;
    Ok((file, len))
}

pub(crate) fn regular_size(file: &fs::File) -> Result<u64, String> {
    use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FileAttributeTagInfo, GetFileInformationByHandleEx, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_ATTRIBUTE_TAG_INFO,
    };
    let meta = file.metadata().map_err(crate::text)?;
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        // SAFETY: the open file owns this handle and info is an exact-size writable tag buffer.
        unsafe {
            GetFileInformationByHandleEx(
                HANDLE(file.as_raw_handle()),
                FileAttributeTagInfo,
                std::ptr::from_mut(&mut info).cast(),
                size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
            )
        }
        .map_err(crate::text)?;
    }
    if !meta.is_file() || !local_file(meta.file_attributes(), info.ReparseTag) {
        return Err("not a regular file".into());
    }
    Ok(meta.len())
}

fn compatible_mp4(header: &[u8]) -> bool {
    if header.len() < 20 || &header[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    size.is_multiple_of(4)
        && header.get(16..size).is_some_and(|brands| {
            brands
                .as_chunks::<4>()
                .0
                .iter()
                .any(|brand| matches!(brand, b"mp41" | b"mp42"))
        })
}

fn open_media(path: &Path) -> Result<(fs::File, String), String> {
    let (mut file, len) = open_regular(path)?;
    let mut header = [0; 8192];
    let size = len.min(header.len() as u64) as usize;
    file.read_exact(&mut header[..size]).map_err(crate::text)?;
    file.rewind().map_err(crate::text)?;
    // No extension fallback: a renamed document is not a preview.
    use tauri::utils::mime_type::MimeType;
    let mut mime = MimeType::parse_with_fallback(&header[..size], "", MimeType::OctetStream);
    if mime == "application/octet-stream"
        && shell::has_extension(path, &["mp4"])
        && compatible_mp4(&header[..size])
    {
        mime = "video/mp4".into();
    }
    let valid = match kind(path) {
        Some(Kind::Video) if shell::has_extension(path, &["webm"]) => mime == "video/webm",
        Some(Kind::Video) => mime == "video/mp4" || mime == "video/x-m4v",
        Some(_) => mime == image_type(path),
        None => crate::retouch::is_video(path) && mime.starts_with("video/"),
    };
    if !valid {
        return Err("unexpected media type".into());
    }
    Ok((file, mime))
}

/// A page made to be printed and its pictures, for its own window only. It loads nothing else and runs nothing.
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn printed_page(label: &str, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let sheet = crate::retouch::studio::sheet(label, request.uri().path());
    let (status, body, kind) = match sheet.filter(|_| request.method() == "GET") {
        Some((body, kind)) => (200, body.to_vec(), kind),
        None => (403, Vec::new(), "text/plain"),
    };
    let mut response = Response::new(body);
    *response.status_mut() = tauri::http::StatusCode::from_u16(status).unwrap_or_default();
    let policy = "default-src 'none'; img-src 'self'; style-src 'unsafe-inline'";
    for (name, value) in [
        ("Content-Type", kind),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Content-Security-Policy", policy),
    ] {
        let value = tauri::http::HeaderValue::from_static(value);
        response.headers_mut().insert(name, value);
    }
    response
}

#[cfg(any(test, all(debug_assertions, feature = "studio")))]
pub(crate) fn project_preview(label: &str, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    response.headers_mut().insert(
        "Cache-Control",
        tauri::http::HeaderValue::from_static("no-store"),
    );
    if let Some(origin) = request.headers().get("Origin") {
        if origin == "http://tauri.localhost"
            || origin == "https://tauri.localhost"
            || (cfg!(debug_assertions) && origin == "http://localhost:1420")
        {
            response
                .headers_mut()
                .insert("Access-Control-Allow-Origin", origin.clone());
        }
    }
    if let Some(address) = request
        .uri()
        .path()
        .strip_prefix("/project-")
        .filter(|p| p.contains('/') && request.method() == "GET")
    {
        let portion = crate::retouch::studio::portion(label, address);
        #[cfg(test)]
        if let Err(error) = &portion {
            eprintln!("preview portion failed: {error}");
        }
        if let Ok((mut bytes, mime)) = portion {
            // A video element asks for a part of its file to move in it.
            let len = bytes.len() as u64;
            let asked = request.headers().get("Range").and_then(|range| {
                match http_range::HttpRange::parse_bytes(range.as_bytes(), len).ok()?[..] {
                    [one] => Some(one),
                    _ => None,
                }
            });
            if let Some(http_range::HttpRange { start, length }) = asked {
                let span = format!("bytes {start}-{}/{len}", start + length - 1);
                if let Ok(span) = span.parse() {
                    bytes = bytes[start as usize..(start + length) as usize].to_vec();
                    *response.status_mut() = tauri::http::StatusCode::PARTIAL_CONTENT;
                    response.headers_mut().insert("Content-Range", span);
                }
            }
            response.headers_mut().insert(
                "Accept-Ranges",
                tauri::http::HeaderValue::from_static("bytes"),
            );
            response
                .headers_mut()
                .insert("Content-Type", tauri::http::HeaderValue::from_static(mime));
            response
                .headers_mut()
                .insert("Content-Length", bytes.len().into());
            *response.body_mut() = bytes;
            return response;
        }
    }
    let poster = request
        .uri()
        .path()
        .strip_prefix("/project-")
        .filter(|_| request.method() == "GET")
        .and_then(|token| crate::retouch::studio::poster(label, token).ok());
    if let Some(bytes) = poster {
        response.headers_mut().insert(
            "Content-Type",
            tauri::http::HeaderValue::from_static("image/png"),
        );
        *response.body_mut() = bytes;
    } else {
        *response.status_mut() = tauri::http::StatusCode::FORBIDDEN;
    }
    response
}

pub(crate) fn preview(
    request: &Request<Vec<u8>>,
    allowed: impl FnOnce(&Path) -> bool,
) -> Response<Vec<u8>> {
    let serve = || -> Result<_, String> {
        let encoded = request
            .uri()
            .path()
            .strip_prefix('/')
            .ok_or("missing path")?;
        let decoded = percent_encoding::percent_decode_str(encoded)
            .decode_utf8()
            .map_err(crate::text)?;
        let path = Path::new(decoded.as_ref());
        if !allowed(path) {
            return Err("outside preview scope".into());
        }
        let (mut file, mime) = open_media(path)?;
        let len = file.metadata().map_err(crate::text)?.len();
        let mut response = Response::builder()
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Type", &mime)
            .header("Accept-Ranges", "bytes")
            .header("Access-Control-Expose-Headers", "Content-Range");
        if let Some(origin) = request.headers().get("Origin") {
            if origin == "http://tauri.localhost"
                || origin == "https://tauri.localhost"
                || (cfg!(debug_assertions) && origin == "http://localhost:1420")
            {
                response = response.header("Access-Control-Allow-Origin", origin);
            }
        }
        if request.method() == "HEAD" {
            return response
                .header("Content-Length", len)
                .body(Vec::new())
                .map_err(crate::text);
        }
        let mut body = Vec::new();
        if let Some(range) = request.headers().get("Range") {
            let ranges =
                http_range::HttpRange::parse_bytes(range.as_bytes(), len).unwrap_or_default();
            // Bound multipart allocations while keeping the same per-range cap as Tauri.
            if ranges.is_empty() || ranges.len() > 16 {
                return response
                    .status(416)
                    .header("Content-Range", format!("bytes */{len}"))
                    .body(body)
                    .map_err(crate::text);
            }
            response = response.status(206);
            let multiple = ranges.len() > 1;
            if multiple {
                response.headers_mut().ok_or("invalid headers")?.insert(
                    "Content-Type",
                    "multipart/byteranges; boundary=keenshot-range"
                        .parse()
                        .map_err(crate::text)?,
                );
            }
            for range in ranges {
                let start = range.start;
                let count = range.length.min(1000 * 1024);
                let span = format!("bytes {start}-{}/{len}", start + count - 1);
                if multiple {
                    body.extend_from_slice(format!("--keenshot-range\r\nContent-Type: {mime}\r\nContent-Range: {span}\r\n\r\n").as_bytes());
                } else {
                    response = response.header("Content-Range", span);
                }
                file.seek(SeekFrom::Start(start)).map_err(crate::text)?;
                (&mut file)
                    .take(count)
                    .read_to_end(&mut body)
                    .map_err(crate::text)?;
                if multiple {
                    body.extend_from_slice(b"\r\n");
                }
            }
            if multiple {
                body.extend_from_slice(b"--keenshot-range--\r\n");
            }
        } else {
            file.read_to_end(&mut body).map_err(crate::text)?;
        }
        response
            .header("Content-Length", body.len())
            .body(body)
            .map_err(crate::text)
    };
    serve().unwrap_or_else(|_| {
        let mut denied = Response::new(Vec::new());
        *denied.status_mut() = tauri::http::StatusCode::FORBIDDEN;
        denied
    })
}

/// The file `name` of the captures folder. A name that would leave the folder is refused.
fn path(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    checked_path(&settings::folder(app)?, name, None)
}

fn checked_path(folder: &Path, name: &str, action: Option<Action>) -> Result<PathBuf, String> {
    let plain = !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':']);
    let path = folder.join(name);
    if !plain || !contains(folder, &path) {
        return Err(format!("{name} is not in the captures folder"));
    }
    if matches!(action, Some(Action::Reveal | Action::Trash)) {
        open_regular(&path)?;
    } else {
        open_media(&path)?;
    }
    Ok(path)
}

pub fn act(app: &AppHandle, action: Action, name: &str) -> Result<(), String> {
    crate::commands::trace(format_args!("library {action:?} {name}"));
    let path = checked_path(&settings::folder(app)?, name, Some(action))?;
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
/// AVIF) is sent whole, for the page to decode as before. Returns the bytes and their content type.
pub fn tile(
    app: &AppHandle,
    label: &str,
    address: &str,
) -> Result<(Vec<u8>, &'static str), String> {
    let address = tauri::Url::parse(address).map_err(crate::text)?;
    let path = match address.query_pairs().next() {
        Some((key, name)) if label == "library" && key == "library" => path(app, &name)?,
        Some((key, id)) if label == "history" && key == "history" => {
            crate::history::copy_of(app, id.parse().map_err(crate::text)?)?
        }
        _ => return Err(format!("{address} names no file")),
    };
    tile_file(path)
}

fn tile_file(path: PathBuf) -> Result<(Vec<u8>, &'static str), String> {
    let _turn = Turn::take();
    let image = match crate::retouch::is_video(&path) {
        // The first frame made small by Media Foundation, wide enough to cover a 16:9 tile: no length is read.
        true => {
            crate::media::Frames::open(&path, Some(480))?
                .next()?
                .ok_or("the video has no frame")?
                .1
        }
        false if kind(&path) == Some(Kind::Gif) => gif_poster(&path)?,
        false => match crate::history::decode(&path) {
            Ok(image) => image,
            Err(_) => return Ok((fs::read(&path).map_err(crate::text)?, image_type(&path))),
        },
    };
    let cover = (240.0 / image.width() as f64).max(160.0 / image.height() as f64);
    let png = crate::output::encode(&thumbs::scaled(&image, cover), Format::Png, 100)?;
    Ok((png, "image/png"))
}

/// Decode only the first frame, including its position on a potentially larger canvas.
fn gif_poster(path: &Path) -> Result<RgbaImage, String> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    options.check_frame_consistency(true);
    let decoder = options
        .read_info(BufReader::new(fs::File::open(path).map_err(crate::text)?))
        .map_err(crate::text)?;
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    if width == 0 || height == 0 || width * height > 16 * 1024 * 1024 {
        return Err("invalid or oversized GIF canvas".into());
    }
    let frame = decoder
        .into_iter()
        .next()
        .ok_or("empty GIF")?
        .map_err(crate::text)?;
    let pixels = RgbaImage::from_raw(
        frame.width.into(),
        frame.height.into(),
        frame.buffer.into_owned(),
    )
    .ok_or("invalid GIF frame")?;
    if pixels.dimensions() == (width, height) {
        return Ok(pixels);
    }
    let mut canvas = RgbaImage::new(width, height);
    image::imageops::replace(&mut canvas, &pixels, frame.left.into(), frame.top.into());
    Ok(canvas)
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
    fn regular_size_uses_the_open_handle() {
        let exe = fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let len = exe.metadata().unwrap().len();
        assert!(len > 0);
        assert_eq!(regular_size(&exe).unwrap(), len);
    }

    #[test]
    fn tour_local_cloud_markers_do_not_authorize_redirects() {
        use windows::Win32::Storage::FileSystem::*;
        use windows::Win32::System::SystemServices::*;
        let folder = Path::new("pictures");
        let allowed = |path: &str, flags: u32, tag| {
            contains(folder, Path::new(path))
                && local_file(FILE_ATTRIBUTE_REPARSE_POINT.0 | flags, tag)
        };
        let file = "pictures/image.png";
        assert!(!allowed("outside/image.png", 0, IO_REPARSE_TAG_CLOUD));
        assert!(!allowed(
            "pictures/../outside/image.png",
            0,
            IO_REPARSE_TAG_CLOUD
        ));
        for tag in [
            IO_REPARSE_TAG_SYMLINK,
            IO_REPARSE_TAG_MOUNT_POINT,
            0,
            0x90000001,
        ] {
            assert!(!allowed(file, 0, tag));
        }
        for flag in [
            FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_OPEN,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        ] {
            assert!(!allowed(file, flag.0, IO_REPARSE_TAG_CLOUD));
        }
        assert!(allowed(file, 0, IO_REPARSE_TAG_CLOUD));
        assert!(allowed(file, 0, IO_REPARSE_TAG_CLOUD_1));
    }

    #[test]
    fn tour_unrecognized_files_allow_only_reveal_and_trash() {
        let root = std::env::temp_dir().join(format!("actions-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("empty.png"), b"").unwrap();
        fs::write(root.join("note.png"), b"%PDF-1.7").unwrap();
        let mut allowed = Vec::new();
        for name in ["empty.png", "note.png"] {
            for action in [Action::Reveal, Action::Trash] {
                allowed.push(checked_path(&root, name, Some(action)).is_ok());
                assert!(checked_path(&root, "../note.png", Some(action)).is_err());
                assert!(checked_path(&root, "note.png:secret.png", Some(action)).is_err());
            }
            for action in [
                None,
                Some(Action::Pin),
                Some(Action::Drag),
                Some(Action::Annotate),
            ] {
                assert!(checked_path(&root, name, action).is_err());
            }
        }
        fs::remove_dir_all(root).unwrap();
        assert_eq!(allowed, [true; 4]);
    }

    #[test]
    fn tour_mp4_compatible_brand_must_be_inside_ftyp() {
        let root = std::env::temp_dir().join(format!("brand-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("video.mp4");
        for bad in [
            b"\0\0\0\x10ftypiso8\0\0\0\0mp42",
            b"\0\0\0\x18ftypiso8\0\0\0\0mp42",
            b"\0\0\0\x14freeiso8\0\0\0\0mp42",
        ] {
            fs::write(&path, bad).unwrap();
            assert!(open_media(&path).is_err());
        }
        fs::write(&path, b"\0\0\0\x14ftypiso8\0\0\0\0mp42").unwrap();
        let result = open_media(&path).map(|(_, mime)| mime);
        fs::remove_dir_all(root).unwrap();
        assert_eq!(result, Ok("video/mp4".into()));
    }

    #[test]
    fn review_library_only_serves_current_media() {
        let root = std::env::temp_dir().join(format!("preview-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let next = root.join("next");
        fs::create_dir(&next).unwrap();
        let old = root.join("a.png");
        let other = root.join("note.txt");
        let video = next.join("clip.mp4");
        RgbaImage::new(1, 1).save(&old).unwrap();
        fs::write(&other, b"fixture").unwrap();
        let fake = root.join("note.png");
        fs::write(&fake, b"fixture").unwrap();
        fs::write(&video, b"\0\0\0\x14ftypisom\0\0\0\0isom").unwrap();
        let read = |folder: &Path, file: &Path, range: &str| {
            let url = format!(
                "asset://localhost/{}",
                percent_encoding::utf8_percent_encode(
                    file.to_str().unwrap(),
                    percent_encoding::NON_ALPHANUMERIC
                )
            );
            let request = Request::builder()
                .uri(url)
                .header("Range", range)
                .body(vec![])
                .unwrap();
            preview(&request, |path| contains(folder, path))
        };
        let allowed =
            |folder: &Path, file: &Path| read(folder, file, "bytes=0-").status().is_success();
        assert!(allowed(&root, &old));
        for format in [Format::Jpeg, Format::Webp, Format::Avif] {
            let file = root.join(format!("été + 1.{}", format.extension()));
            fs::write(
                &file,
                crate::output::encode(&RgbaImage::new(32, 32), format, 90).unwrap(),
            )
            .unwrap();
            assert!(allowed(&root, &file), "{format:?}");
        }
        let unrelated = allowed(&root, &other);
        let renamed = allowed(&root, &fake);
        let nested = allowed(&root, &video);
        assert!(allowed(&next, &video));
        let stale = allowed(&next, &old);
        let chunk = read(&next, &video, "bytes=4-7");
        assert_eq!(chunk.status(), 206);
        assert_eq!(chunk.headers()["Content-Range"], "bytes 4-7/20");
        assert_eq!(chunk.body(), b"ftyp");
        assert_eq!(read(&next, &video, "bytes=-4").body(), b"isom");
        assert_eq!(read(&next, &video, "bytes=21-").status(), 416);
        assert_eq!(read(&next, &video, "bytes=0-1,4-7").status(), 206);
        assert!(allowed(&root, &old));
        fs::remove_dir_all(root).unwrap();
        assert_eq!(
            (unrelated, nested, stale, renamed),
            (false, false, false, false)
        );
    }

    #[test]
    fn review_gif_tile_is_the_first_frame_only() {
        let path = std::env::temp_dir().join(format!("tile-{}.GIF", std::process::id()));
        let mut bytes = Vec::new();
        {
            let mut gif = gif::Encoder::new(&mut bytes, 480, 320, &[255, 0, 0, 0, 0, 255]).unwrap();
            for index in [0, 1] {
                gif.write_frame(&gif::Frame::from_indexed_pixels(
                    480,
                    320,
                    vec![index; 480 * 320],
                    None,
                ))
                .unwrap();
            }
        }
        fs::write(&path, &bytes).unwrap();
        let (small, mime) = tile_file(path.clone()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let mut original = Vec::new();
        open_media(&path)
            .unwrap()
            .0
            .read_to_end(&mut original)
            .unwrap();
        assert_eq!(original, bytes);
        fs::write(&path, b"broken").unwrap();
        let broken = tile_file(path.clone());
        fs::remove_file(path).unwrap();
        assert_eq!(mime, "image/png");
        let image = image::load_from_memory(&small).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (240, 160));
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert!(broken.is_err());
    }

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
