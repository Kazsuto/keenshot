//! What KeenShot asks of Windows and its shell: clock, foreground window, pointer, desktop
//! icons and wallpaper, clipboard, recycle bin, File Explorer, file and folder dialogs, drag and drop,
//! start at sign-in and the Print Screen key.

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, RgbaImage};
use windows::core::{implement, w, Interface, BOOL, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::ApplicationModel::{StartupTask, StartupTaskState};
use windows::Win32::Foundation::{
    CloseHandle, GlobalFree, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
    ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE, HGLOBAL, HWND, POINT, SIZE, S_OK,
};
use windows::Win32::Globalization::GetDateFormatEx;
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, DeleteObject, GetSysColor, BITMAPINFOHEADER, COLOR_BACKGROUND,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IDataObject, IServiceProvider,
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, CF_DIB, CF_HDROP,
    CF_UNICODETEXT, CLIPBOARD_FORMAT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
    RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    BHID_DataObject, CLSID_DragDropHelper, DragQueryFileW, FileOpenDialog, IDragSourceHelper,
    IFileOpenDialog, IFolderView2, IShellBrowser, IShellItem, IShellWindows,
    SHCreateItemFromParsingName, SHFileOperationW, SID_STopLevelBrowser, ShellWindows, DROPFILES,
    FILEOPENDIALOGOPTIONS, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    FOF_WANTNUKEWARNING, FOLDERFLAGS, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FO_DELETE, FWF_NOICONS,
    HDROP, SHDRAGIMAGE, SHFILEOPSTRUCTW, SIGDN_FILESYSPATH, SWC_DESKTOP, SWFO_NEEDDISPATCH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowTextW, GetWindowThreadProcessId,
    SetCursorPos, SystemParametersInfoW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use crate::output::{Format, Moment};
use crate::text;

/// The path as a wide string ending with two zeros, as the shell wants its lists of paths.
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0, 0]).collect()
}

/// The local date and time, month and weekday named in the language of Windows, and `app` and `title`.
pub fn moment(app: String, title: String) -> Moment {
    // SAFETY: no argument; returns the local time by value.
    let now = unsafe { GetLocalTime() };
    let named = |pattern: PCWSTR| {
        let mut buffer = [0u16; 64];
        // SAFETY: `now` lives for the call; `buffer` is a slice whose length the call takes, and `length` counts what it wrote.
        let length = unsafe {
            GetDateFormatEx(
                PCWSTR::null(),
                Default::default(),
                Some(&now),
                pattern,
                Some(&mut buffer),
                PCWSTR::null(),
            )
        };
        String::from_utf16_lossy(&buffer[..(length.max(1) - 1) as usize])
    };
    Moment {
        year: now.wYear,
        month: now.wMonth,
        day: now.wDay,
        hour: now.wHour,
        minute: now.wMinute,
        second: now.wSecond,
        month_name: named(w!("MMMM")),
        weekday: named(w!("dddd")),
        app,
        title,
    }
}

/// The application in front, by the name of its program file, and the title of its window.
pub fn foreground() -> (String, String) {
    // SAFETY: no argument; returns a handle by value.
    window_source(unsafe { GetForegroundWindow() }.0 as isize)
}

/// The program file name of the application that owns `window` (`HWND`), and the window's title.
pub fn window_source(window: isize) -> (String, String) {
    // SAFETY: `title` and `program` are buffers whose lengths the calls take, and `length` and `size` count what they wrote; the process handle is closed once, after the read. A stale window handle only makes the calls fail.
    unsafe {
        let window = HWND(window as *mut std::ffi::c_void);
        let mut title = [0u16; 512];
        let length = GetWindowTextW(window, &mut title).max(0) as usize;
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let mut program = [0u16; 1024];
        let mut size = program.len() as u32;
        let app = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process)
            .and_then(|handle| {
                let read = QueryFullProcessImageNameW(
                    handle,
                    PROCESS_NAME_WIN32,
                    PWSTR(program.as_mut_ptr()),
                    &mut size,
                );
                let _ = CloseHandle(handle);
                read
            })
            .map(|_| {
                let path = PathBuf::from(String::from_utf16_lossy(&program[..size as usize]));
                path.file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        (app, String::from_utf16_lossy(&title[..length]))
    }
}

/// Moves the pointer by `dx`, `dy` physical pixels.
pub fn nudge(dx: i32, dy: i32) {
    let mut point = POINT::default();
    // SAFETY: `point` is a writable POINT.
    unsafe {
        if GetCursorPos(&mut point).is_ok() {
            let _ = SetCursorPos(point.x + dx, point.y + dy);
        }
    }
}

/// One successful COM or OLE call, including S_FALSE. Never move its release to another thread.
pub(crate) struct Apartment(unsafe fn(), std::marker::PhantomData<*mut ()>);

impl Apartment {
    pub(crate) fn join(mode: COINIT) -> Result<Option<Self>, String> {
        // SAFETY: null reserved argument. An existing incompatible apartment is borrowed, never released.
        let result = unsafe { CoInitializeEx(None, mode) };
        if result == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            return Ok(None);
        }
        result.ok().map_err(text)?;
        Ok(Some(Self(CoUninitialize, std::marker::PhantomData)))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: the matching initializer succeeded on this thread and the guard drops once.
        unsafe { (self.0)() };
    }
}

/// The view of the desktop folder, which shows the desktop icons.
fn desktop_view() -> Result<(IFolderView2, Option<Apartment>), String> {
    let com = Apartment::join(COINIT_APARTMENTTHREADED)?;
    // SAFETY: COM is joined on this thread first; every interface comes from a call that succeeded, and `window` is a writable i32.
    unsafe {
        let windows: IShellWindows =
            CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).map_err(text)?;
        let (desktop, none) = (VARIANT::from(0i32), VARIANT::default()); // CSIDL_DESKTOP
        let mut window = 0;
        let found = windows
            .FindWindowSW(&desktop, &none, SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH)
            .map_err(text)?;
        let provider: IServiceProvider = found.cast().map_err(text)?;
        let browser: IShellBrowser = provider.QueryService(&SID_STopLevelBrowser).map_err(text)?;
        let view = browser
            .QueryActiveShellView()
            .map_err(text)?
            .cast()
            .map_err(text)?;
        Ok((view, com))
    }
}

pub fn icons_shown() -> bool {
    icons().unwrap_or(false)
}

/// Whether the desktop icons show, or why that cannot be read.
pub fn icons() -> Result<bool, String> {
    let view = desktop_view()?;
    // SAFETY: `view` is a live interface on the thread that made it.
    let flags = unsafe { view.0.GetCurrentFolderFlags() }.map_err(text)?;
    Ok(flags & FWF_NOICONS.0 as u32 == 0)
}

/// Shows or hides the desktop icons without moving them, as the desktop's "Show desktop icons" entry does.
/// File Explorer remembers it: should KeenShot stop while they are hidden, that entry of the desktop's
/// right-click menu (View) shows them again. Hiding the icons' window instead does not hold, desktop
/// tools show it again within a second.
#[cfg_attr(test, allow(dead_code))]
pub fn show_icons(show: bool) {
    let flags = if show { FOLDERFLAGS(0) } else { FWF_NOICONS };
    if let Err(error) = desktop_view().and_then(|view| {
        // SAFETY: `view` is a live interface on the thread that made it.
        unsafe {
            view.0
                .SetCurrentFolderFlags(FWF_NOICONS.0 as u32, flags.0 as u32)
        }
        .map_err(text)
    }) {
        eprintln!("desktop icons: {error}");
    }
}

/// The current desktop wallpaper, or one pixel of the desktop's plain colour when it has none or it cannot be read.
/// Read once and kept until `wallpaper_stamp` changes: every window capture on the wallpaper needs it, and
/// decoding the user's photo takes far longer than the capture.
// ponytail: one wallpaper for every screen; ask IDesktopWallpaper per monitor if screens differ.
pub fn wallpaper() -> Arc<RgbaImage> {
    static KEPT: Mutex<Option<(String, Arc<RgbaImage>)>> = Mutex::new(None);
    let stamp = wallpaper_stamp();
    // Locked while it decodes: two captures at once read it once.
    let mut kept = KEPT.lock().unwrap();
    if let Some((_, image)) = kept.as_ref().filter(|(at, _)| *at == stamp) {
        return image.clone();
    }
    let image = Arc::new(match wallpaper_file() {
        // No larger than covering every screen at once: a photo of 24 megapixels would keep 96 MB.
        Some(image) => {
            // SAFETY: indices, no pointer.
            let (width, height) = unsafe {
                (
                    GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as f64,
                    GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as f64,
                )
            };
            let cover = (width / image.width() as f64).max(height / image.height() as f64);
            crate::thumbs::scaled(&image, cover)
        }
        None => {
            // SAFETY: an index, no pointer.
            let color = unsafe { GetSysColor(COLOR_BACKGROUND) }; // 0x00BBGGRR
            RgbaImage::from_pixel(
                1,
                1,
                image::Rgba([color as u8, (color >> 8) as u8, (color >> 16) as u8, 255]),
            )
        }
    });
    *kept = Some((stamp, image.clone()));
    image
}

/// Changes when the wallpaper does: its files and their times, and the desktop's colour. Cheap, unlike reading it.
pub fn wallpaper_stamp() -> String {
    // SAFETY: an index, no pointer.
    let color = unsafe { GetSysColor(COLOR_BACKGROUND) };
    let files = wallpaper_paths().into_iter().map(|path| {
        let time = std::fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .ok();
        format!("{}|{time:?}", path.display())
    });
    std::iter::once(color.to_string())
        .chain(files)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The files the wallpaper is read from, the user's pick first; none when Windows does not say.
fn wallpaper_paths() -> Vec<PathBuf> {
    let mut path = [0u16; 1024];
    // SAFETY: `path` is a buffer of `path.len()` u16, the length passed, as SPI_GETDESKWALLPAPER expects.
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            Some(path.as_mut_ptr() as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if asked.is_err() {
        return Vec::new();
    }
    let length = path.iter().position(|&unit| unit == 0).unwrap_or(0);
    let chosen = PathBuf::from(String::from_utf16_lossy(&path[..length]));
    // Windows keeps its own copy, which outlives the file the user picked.
    let copy = std::env::var_os("APPDATA")
        .map(|data| PathBuf::from(data).join(r"Microsoft\Windows\Themes\TranscodedWallpaper"));
    [
        Some(chosen).filter(|path| !path.as_os_str().is_empty()),
        copy,
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn wallpaper_file() -> Option<RgbaImage> {
    wallpaper_paths().into_iter().find_map(|path| {
        let reader = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        reader.decode().ok().map(|image| image.to_rgba8())
    })
}

/// Blue, green, red, alpha bytes of the image, rows from the bottom up when `bottom_up`.
fn bgra(image: &RgbaImage, bottom_up: bool, premultiply: bool) -> Vec<u8> {
    let row = image.width() as usize * 4;
    let mut out = Vec::with_capacity(image.as_raw().len());
    let rows: Box<dyn Iterator<Item = &[u8]>> = if bottom_up {
        Box::new(image.chunks_exact(row).rev())
    } else {
        Box::new(image.chunks_exact(row))
    };
    for pixel in rows.flat_map(|row| row.as_chunks::<4>().0) {
        let scale = |value: u8| {
            if premultiply {
                (value as u16 * pixel[3] as u16 / 255) as u8
            } else {
                value
            }
        };
        out.extend([scale(pixel[2]), scale(pixel[1]), scale(pixel[0]), pixel[3]]);
    }
    out
}

/// `bytes` in movable global memory, as the clipboard takes it.
fn global(bytes: &[u8]) -> Result<HGLOBAL, String> {
    // SAFETY: the block is allocated `bytes.len()` long and written only once locked, a null lock
    // freeing it instead; the caller owns the block after.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(text)?;
        let target = GlobalLock(memory) as *mut u8;
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err("the clipboard memory cannot be locked".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

/// The bytes of a plain structure, as Windows lays it out.
fn raw<T>(value: &T) -> Vec<u8> {
    // SAFETY: reads `size_of::<T>()` bytes of a live `&T`; only used on plain Windows structs, which have no padding to read.
    unsafe { std::slice::from_raw_parts(value as *const T as *const u8, std::mem::size_of::<T>()) }
        .to_vec()
}

/// Puts the image on the clipboard as a device-independent bitmap every application pastes, as a PNG,
/// which browsers and office applications paste with its transparency, and the file if there is one,
/// which File Explorer pastes as a copy of that file.
pub fn copy_image(image: &RgbaImage, file: Option<&Path>) -> Result<(), String> {
    copy_clip(&clip(image)?, file)
}

/// An image as the clipboard takes it: its bitmap and its PNG, made once and put as often as needed.
pub struct Clip {
    bitmap: Vec<u8>,
    png: Vec<u8>,
}

pub fn clip(image: &RgbaImage) -> Result<Clip, String> {
    let header = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: image.width() as i32,
        biHeight: image.height() as i32, // positive: rows run bottom-up, the only order every application reads
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut bitmap = raw(&header);
    bitmap.extend(bgra(image, true, false));
    // Fast compression: the copy must not keep the user waiting for a few bytes less.
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(crate::text)?;
    Ok(Clip { bitmap, png })
}

/// `copy_image` with the clipboard's bytes already made.
pub fn copy_clip(clip: &Clip, file: Option<&Path>) -> Result<(), String> {
    // SAFETY: a static null-terminated name.
    let png_format = CLIPBOARD_FORMAT(unsafe { RegisterClipboardFormatW(w!("PNG")) } as u16);
    let list = file.map(file_list);
    let mut blocks = vec![(CF_DIB, &clip.bitmap[..]), (png_format, &clip.png[..])];
    if let Some(list) = &list {
        blocks.push((CF_HDROP, list));
    }
    put(globals(blocks)?)
}

/// A global block for each of `blocks`, or none: those allocated already are freed when one fails.
fn globals(
    blocks: Vec<(CLIPBOARD_FORMAT, &[u8])>,
) -> Result<Vec<(CLIPBOARD_FORMAT, HGLOBAL)>, String> {
    let mut formats = Vec::with_capacity(blocks.len());
    for (format, bytes) in blocks {
        match global(bytes) {
            Ok(memory) => formats.push((format, memory)),
            Err(error) => {
                for (_, memory) in formats {
                    // SAFETY: allocated just above and given to no one.
                    let _ = unsafe { GlobalFree(Some(memory)) };
                }
                return Err(error);
            }
        }
    }
    Ok(formats)
}

/// Puts a file alone on the clipboard, as File Explorer does: a video pastes as a video.
pub fn copy_file(file: &Path) -> Result<(), String> {
    put(vec![(CF_HDROP, global(&file_list(file))?)])
}

/// Puts text on the clipboard, its lines ending as Windows applications expect.
pub fn copy_text(text: &str) -> Result<(), String> {
    let bytes: Vec<u8> = text
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    put(vec![(CF_UNICODETEXT, global(&bytes)?)])
}

/// A list of wide paths, after the header that says where it starts.
fn file_list(file: &Path) -> Vec<u8> {
    let list = DROPFILES {
        pFiles: std::mem::size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    let mut files = raw(&list);
    files.extend(wide(file).iter().flat_map(|unit| unit.to_le_bytes()));
    files
}

/// A number that changes whenever anything is copied: tells whether the clipboard still holds what we put.
pub fn clipboard_sequence() -> u32 {
    // SAFETY: no argument.
    unsafe { GetClipboardSequenceNumber() }
}

/// Empties the clipboard and gives it `formats`.
fn put(formats: Vec<(CLIPBOARD_FORMAT, HGLOBAL)>) -> Result<(), String> {
    // SAFETY: the clipboard is opened, emptied and closed here in pairs; each global block goes to the clipboard or is freed, never both.
    unsafe {
        let opened = OpenClipboard(None).map_err(text);
        if opened.is_ok() {
            let _ = EmptyClipboard();
        }
        let mut result = opened.clone();
        for (format, memory) in formats {
            let set = opened.clone().and_then(|_| {
                SetClipboardData(format.0 as u32, Some(HANDLE(memory.0))).map_err(text)
            });
            // The clipboard owns the memory once it took it; it is ours to free otherwise.
            if let Err(error) = set {
                let _ = GlobalFree(Some(memory));
                result = result.and(Err(error));
            }
        }
        if opened.is_ok() {
            let _ = CloseClipboard();
        }
        result
    }
}

/// What the clipboard holds for the editor.
pub enum Pasted {
    Image(RgbaImage),
    /// An image file copied in File Explorer.
    File(PathBuf),
}

/// The image on the clipboard: a PNG (browsers and office applications put one), a bitmap, or an
/// image file copied in File Explorer. `None` when it holds no image.
pub fn paste() -> Result<Option<Pasted>, String> {
    // SAFETY: `read_clipboard` runs between this `OpenClipboard` and its `CloseClipboard`.
    unsafe {
        OpenClipboard(None).map_err(text)?;
        let pasted = read_clipboard();
        let _ = CloseClipboard();
        pasted
    }
}

/// The bytes of a clipboard format, if the clipboard holds it. The clipboard must be open.
/// # Safety
/// The clipboard is open (`OpenClipboard`) on this thread.
unsafe fn clipboard_bytes(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open (caller), so its handle stays valid; the block is read while locked, for the
    // size Windows gives, and copied out before `GlobalUnlock`.
    unsafe {
        let handle = GetClipboardData(format).ok()?;
        let memory = HGLOBAL(handle.0);
        let pointer = GlobalLock(memory) as *const u8;
        if pointer.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(pointer, GlobalSize(memory)).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

/// # Safety
/// The clipboard is open (`OpenClipboard`) on this thread.
unsafe fn read_clipboard() -> Result<Option<Pasted>, String> {
    // SAFETY: the clipboard is open (caller); `path` is a buffer whose length the call takes, and `length` counts
    // what it wrote.
    unsafe {
        let png = RegisterClipboardFormatW(w!("PNG"));
        if let Some(bytes) = (png != 0).then(|| clipboard_bytes(png)).flatten() {
            let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                .map_err(crate::text)?;
            return Ok(Some(Pasted::Image(image.to_rgba8())));
        }
        if let Some(bytes) = clipboard_bytes(CF_DIB.0 as u32) {
            return from_dib(&bytes).map(|image| Some(Pasted::Image(image)));
        }
        let Ok(handle) = GetClipboardData(CF_HDROP.0 as u32) else {
            return Ok(None);
        };
        let mut path = [0u16; 1024];
        let length = DragQueryFileW(HDROP(handle.0), 0, Some(&mut path)) as usize;
        let path = PathBuf::from(String::from_utf16_lossy(&path[..length]));
        Ok(is_image(&path).then_some(Pasted::File(path)))
    }
}

/// A device-independent bitmap of 24 or 32 bits, as the clipboard holds it, made RGBA.
fn from_dib(bytes: &[u8]) -> Result<RgbaImage, String> {
    let field = |at: usize, size: usize| -> Result<u32, String> {
        let slice = bytes
            .get(at..at + size)
            .ok_or("the clipboard bitmap is cut short")?;
        Ok(slice
            .iter()
            .rev()
            .fold(0, |value, byte| value << 8 | *byte as u32))
    };
    let (header, width, height) = (
        field(0, 4)? as usize,
        field(4, 4)? as i32,
        field(8, 4)? as i32,
    );
    let (bits, compression, palette) = (field(14, 2)?, field(16, 4)?, field(32, 4)? as usize);
    if (bits != 24 && bits != 32)
        || (compression != 0 && compression != 3)
        || width <= 0
        || height == 0
    {
        return Err(format!(
            "unsupported clipboard bitmap ({bits} bits, compression {compression})"
        ));
    }
    // A 40-byte header with bit fields is followed by its three colour masks; the masks KeenShot
    // meets are the standard ones, so they are skipped rather than read.
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    };
    let start = header + masks + palette * 4;
    let (width, rows) = (width as u32, height.unsigned_abs());
    let depth = bits as usize / 8;
    let stride = (width as usize * depth + 3) & !3;
    let pixels = bytes
        .get(start..start + stride * rows as usize)
        .ok_or("the clipboard bitmap is cut short")?;
    let mut image = RgbaImage::new(width, rows);
    for (y, row) in pixels.chunks_exact(stride).enumerate() {
        // A positive height runs from the bottom row up.
        let y = if height > 0 {
            rows - 1 - y as u32
        } else {
            y as u32
        };
        for (x, pixel) in row.chunks_exact(depth).take(width as usize).enumerate() {
            let alpha = if depth == 4 { pixel[3] } else { 255 };
            image.put_pixel(
                x as u32,
                y,
                image::Rgba([pixel[2], pixel[1], pixel[0], alpha]),
            );
        }
    }
    // Many applications leave the fourth byte at zero: a bitmap without any alpha is opaque.
    if image.pixels().all(|pixel| pixel[3] == 0) {
        image.pixels_mut().for_each(|pixel| pixel[3] = 255);
    }
    Ok(image)
}

/// Moves a file to the recycle bin, without asking. Where it cannot go there (a drive without a recycle bin, a
/// file too large for it), Windows asks before deleting it for good, and an answer of no keeps it.
pub fn recycle(path: &Path) -> Result<(), String> {
    let from = wide(path);
    let flags =
        FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_NOERRORUI | FOF_SILENT;
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(from.as_ptr()),
        fFlags: flags.0 as u16,
        ..Default::default()
    };
    // SAFETY: `operation.pFrom` points to `from`, a double null-terminated list alive for the call.
    match unsafe { SHFileOperationW(&mut operation) } {
        // A no to the warning still returns 0.
        0 if operation.fAnyOperationsAborted.as_bool() => Err("the file was kept".into()),
        0 => Ok(()),
        code => Err(format!("the recycle bin refused the file (code {code})")),
    }
}

/// Opens File Explorer on the folder of the file, the file selected.
pub fn reveal(path: &Path) -> Result<(), String> {
    // Explorer wants the quotes around the path only, not around the whole argument as `arg` would put them.
    let mut argument = std::ffi::OsString::from("/select,\"");
    argument.push(path);
    argument.push("\"");
    explorer()?
        .raw_arg(argument)
        .spawn()
        .map(|_| ())
        .map_err(crate::text)
}

/// File Explorer by its full path: a bare name is looked for in the current folder and the `PATH` first.
fn explorer() -> Result<Command, String> {
    let root = std::env::var_os("SystemRoot").ok_or("no SystemRoot")?;
    Ok(Command::new(PathBuf::from(root).join("explorer.exe")))
}

/// Whether File Explorer can be given `url` to open as it is: it reads commas as switches (`/root,`) and could be
/// led to a local or network path, so an address with a comma, a quote or a backslash is not.
pub fn plain_url(url: &str) -> bool {
    !url.contains([',', '"', '\\'])
}

/// Opens the file in the application Windows associates with it.
pub fn open(path: &Path) -> Result<(), String> {
    // Quoted whole, as `reveal` does: unquoted, Explorer reads a comma of the name as a switch and opens a folder.
    let mut argument = std::ffi::OsString::from("\"");
    argument.push(path);
    argument.push("\"");
    explorer()?
        .raw_arg(argument)
        .spawn()
        .map(|_| ())
        .map_err(crate::text)
}

/// Asks where to save an image, `name` proposed and its `format` chosen in the list of types.
/// `None` when the user cancels.
pub fn save_dialog(name: &str, format: Format) -> Option<PathBuf> {
    const FORMATS: [Format; 4] = [Format::Png, Format::Jpeg, Format::Webp, Format::Avif];
    let extensions = FORMATS.map(Format::extension);
    let index = FORMATS.iter().position(|each| *each == format).unwrap_or(0);
    save_as(name, &extensions, index)
}

/// Asks where to save a file of one type, `extension` (a recording: `mp4`, `gif`).
pub fn save_file_dialog(name: &str, extension: &str) -> Option<PathBuf> {
    save_as(name, &[extension], 0)
}

/// The save dialog, offering `extensions` with the one at `index` chosen. `None` when the user cancels.
fn save_as(name: &str, extensions: &[&str], index: usize) -> Option<PathBuf> {
    let mut file = [0u16; 1024];
    for (slot, unit) in file.iter_mut().zip(name.encode_utf16().take(1000)) {
        *slot = unit;
    }
    // A label then a pattern for each type, the list ending with an empty pair.
    let filters: Vec<u16> = extensions
        .iter()
        .flat_map(|extension| {
            format!("{}\0*.{extension}\0", extension.to_uppercase())
                .encode_utf16()
                .collect::<Vec<_>>()
        })
        .chain([0])
        .collect();
    let extension = HSTRING::from(extensions[index]);
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filters.as_ptr()),
        nFilterIndex: index as u32 + 1,
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        // The dialog then adds the extension of the type the user picks.
        lpstrDefExt: PCWSTR(extension.as_ptr()),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: `dialog` points to `file` (of the length in `nMaxFile`), the double null-terminated `filters` and `extension`, all alive for the call.
    unsafe { GetSaveFileNameW(&mut dialog) }.as_bool().then(|| {
        let length = file.iter().position(|&unit| unit == 0).unwrap_or(0);
        PathBuf::from(String::from_utf16_lossy(&file[..length]))
    })
}

/// Asks for a folder, opening on `start`, the dialog held by the window `owner`. `None` when the user
/// cancels.
#[cfg(not(test))]
pub fn pick_folder(
    owner: &tauri::WebviewWindow,
    start: PathBuf,
) -> Result<Option<PathBuf>, String> {
    pick(
        owner.hwnd().map_err(text)?.0 as isize,
        Some(start),
        false,
        &[],
    )
}

#[cfg(test)]
pub fn pick_folder(owner: &tauri::WebviewWindow, _: PathBuf) -> Result<Option<PathBuf>, String> {
    trial_selection(owner, "save.txt")
}

#[cfg(test)]
pub(crate) fn trial_selection(
    window: &tauri::WebviewWindow,
    name: &str,
) -> Result<Option<PathBuf>, String> {
    use tauri::Manager;
    Ok(
        std::fs::read_to_string(window.state::<PathBuf>().join(name))
            .map_err(text)?
            .lines()
            .next()
            .map(PathBuf::from),
    )
}

/// Asks for an image file to open, or a video and a KeenShot project too when `videos`. `None` when the user cancels.
pub fn pick_image(videos: bool) -> Result<Option<PathBuf>, String> {
    pick(0, None, videos, &[])
}

#[cfg(all(not(test), debug_assertions, feature = "studio"))]
pub fn pick_video_project(owner: isize) -> Result<Option<PathBuf>, String> {
    pick(owner, None, false, &["mp4", "json"])
}

/// The files of sound a film takes.
#[cfg(all(not(test), debug_assertions, feature = "studio"))]
pub fn pick_sound(owner: isize) -> Result<Option<PathBuf>, String> {
    pick(owner, None, false, &["mp3", "m4a", "aac", "wav", "flac"])
}

/// The image files KeenShot opens, by extension: those the editor's web view decodes.
pub const IMAGES: [&str; 7] = ["png", "jpg", "jpeg", "webp", "avif", "bmp", "gif"];

pub fn is_image(path: &Path) -> bool {
    has_extension(path, &IMAGES)
}

/// Whether the extension of `path` is one of `extensions`, whatever its case.
pub fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extensions
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// The open dialog, for a folder when `start` names one, for a file of `only` or else for an image. Runs on a thread of
/// its own: the dialog needs a single-threaded COM apartment.
fn pick(
    owner: isize,
    start: Option<PathBuf>,
    videos: bool,
    only: &'static [&'static str],
) -> Result<Option<PathBuf>, String> {
    // SAFETY: COM is joined on this thread, single-threaded as the dialog needs; the display name is a CoTaskMem string, freed once after being read.
    std::thread::spawn(move || unsafe {
        let _com = Apartment::join(COINIT_APARTMENTTHREADED)?.ok_or("the dialog needs an STA")?;
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(text)?;
        let kind = if start.is_some() {
            FOS_PICKFOLDERS
        } else {
            FILEOPENDIALOGOPTIONS(0)
        };
        dialog
            .SetOptions(dialog.GetOptions().map_err(text)? | kind | FOS_FORCEFILESYSTEM)
            .map_err(text)?;
        // Format names only: they read the same in every language.
        let videos: &[&str] = if videos { &crate::retouch::VIDEOS } else { &[] };
        // The editor's opener (the one that takes videos) takes projects too.
        let projects: &[&str] = if videos.is_empty() {
            &[]
        } else if cfg!(all(debug_assertions, feature = "studio")) {
            &[crate::editor::PROJECT, "json"]
        } else {
            &[crate::editor::PROJECT]
        };
        let extensions: Vec<&str> = if only.is_empty() {
            IMAGES
                .iter()
                .chain(videos)
                .chain(projects)
                .copied()
                .collect()
        } else {
            only.to_vec()
        };
        let name = HSTRING::from(
            extensions
                .iter()
                .filter(|e| **e != "jpg" && **e != "m4v")
                .map(|e| e.to_uppercase())
                .collect::<Vec<_>>()
                .join(", "),
        );
        let spec = HSTRING::from(
            extensions
                .iter()
                .map(|e| format!("*.{e}"))
                .collect::<Vec<_>>()
                .join(";"),
        );
        if start.is_none() {
            dialog
                .SetFileTypes(&[COMDLG_FILTERSPEC {
                    pszName: PCWSTR(name.as_ptr()),
                    pszSpec: PCWSTR(spec.as_ptr()),
                }])
                .map_err(text)?;
        }
        if let Some(start) = start.filter(|start| start.is_dir()) {
            if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                &HSTRING::from(start.as_path()),
                None,
            ) {
                let _ = dialog.SetFolder(&folder);
            }
        }
        if dialog.Show(Some(HWND(owner as _))).is_err() {
            return Ok(None); // cancelled
        }
        let name = dialog
            .GetResult()
            .and_then(|item| item.GetDisplayName(SIGDN_FILESYSPATH))
            .map_err(text)?;
        let path = name.to_string().map(PathBuf::from).map_err(crate::text);
        CoTaskMemFree(Some(name.0 as _));
        path.map(Some)
    })
    .join()
    .map_err(|_| "the folder dialog failed".to_string())?
}

/// Drags a file out (`drag_file`) on the main thread, which owns the windows and so drag and drop, until the
/// mouse button is released. Returns whether a target took it, and `keep_down` at that moment.
pub fn drag_on_main(
    app: &tauri::AppHandle,
    path: PathBuf,
    preview: Option<RgbaImage>,
) -> Result<(bool, bool), String> {
    let (reply, outcome) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = reply.send((drag_file(&path, preview.as_ref()), keep_down()));
    })
    .map_err(text)?;
    let (dropped, keep) = outcome.recv().map_err(text)?;
    Ok((dropped?, keep))
}

/// True while Alt or Ctrl is held: the keys that keep a thumbnail after its file was dropped.
fn keep_down() -> bool {
    // SAFETY: reads key states, no pointer.
    unsafe { GetAsyncKeyState(VK_MENU.0 as i32) < 0 || GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 }
}

#[implement(IDropSource)]
struct DropSource;

#[allow(non_snake_case)]
impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys & MK_LBUTTON == MODIFIERKEYS_FLAGS(0) {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Drags the file out of KeenShot, `preview` following the pointer if there is one, until the mouse button is released.
/// True when a target took the file. Call it on the main thread while the button is down.
fn drag_file(path: &Path, preview: Option<&RgbaImage>) -> Result<bool, String> {
    // SAFETY: runs on the main thread (caller), where OLE is initialized; `pixels` holds `width` * `height` 32-bit pixels for CreateBitmap, and the bitmap goes to the helper or is deleted.
    unsafe {
        // Already done by the window runtime on its thread; a second call only counts a reference.
        OleInitialize(None).map_err(text)?;
        let _ole = Apartment(OleUninitialize, std::marker::PhantomData);
        let item: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from(path), None).map_err(text)?;
        // The shell's own data object for the file: every format a target may ask for.
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).map_err(text)?;
        let source: IDropSource = DropSource.into();

        let helper = CoCreateInstance::<_, IDragSourceHelper>(
            &CLSID_DragDropHelper,
            None,
            CLSCTX_INPROC_SERVER,
        );
        if let (Ok(helper), Some(preview)) = (helper, preview) {
            let (width, height) = (preview.width() as i32, preview.height() as i32);
            let pixels = bgra(preview, false, true);
            let bitmap = CreateBitmap(width, height, 1, 32, Some(pixels.as_ptr().cast()));
            let image = SHDRAGIMAGE {
                sizeDragImage: SIZE {
                    cx: width,
                    cy: height,
                },
                ptOffset: POINT {
                    x: width / 2,
                    y: height / 2,
                },
                hbmpDragImage: bitmap,
                ..Default::default()
            };
            // The helper owns the bitmap once it took it.
            if helper.InitializeFromBitmap(&image, &data).is_err() {
                let _ = DeleteObject(bitmap.into());
            }
        }

        let mut effect = DROPEFFECT::default();
        let result = DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect);
        Ok(result == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE)
    }
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Where Task Manager's startup apps page turns a `Run` value off without removing it.
const APPROVED: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");

/// The Store package's start at sign-in, in place of the `Run` value: the `StartupTask` its manifest declares.
fn startup_task() -> windows::core::Result<StartupTask> {
    StartupTask::GetAsync(&HSTRING::from("KeenShot"))?.join()
}

/// Whether a start at sign-in of the Store package runs: turned off by the user (Task Manager) or a policy, it does not.
fn startup_on(state: StartupTaskState) -> bool {
    state == StartupTaskState::Enabled || state == StartupTaskState::EnabledByPolicy
}

/// KeenShot starts when the user signs in to Windows: its `Run` value is there and Task Manager has not turned it off,
/// or, in the Store package, its startup task is on.
pub fn autostart() -> bool {
    if bridge::packaged() {
        return startup_task()
            .and_then(|task| task.State())
            .is_ok_and(startup_on);
    }
    autostart_listed() && !autostart_turned_off()
}

/// The `Run` value is there, whatever Task Manager says of it; in the Store package, the startup task is on.
pub fn autostart_listed() -> bool {
    if bridge::packaged() {
        return autostart();
    }
    // SAFETY: static null-terminated names; no value is read back.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            w!("KeenShot"),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    }
    .is_ok()
}

/// Task Manager turned the start at sign-in off: the first byte of its 12-byte value is odd (0x03 off, 0x02 or 0x06 on).
fn autostart_turned_off() -> bool {
    let mut data = [0u8; 64];
    let mut size = data.len() as u32;
    // SAFETY: static null-terminated names; `data` has room for the `size` bytes the call may write.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            APPROVED,
            w!("KeenShot"),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .is_ok()
        && size > 0
        && data[0] & 1 == 1
}

/// Forgets what Task Manager said of the start at sign-in, so turning it on in KeenShot turns it on in Windows too.
pub fn approve_autostart() {
    // The Store package's startup task: turned off in Task Manager, only Task Manager turns it on again.
    if bridge::packaged() {
        return;
    }
    // SAFETY: static null-terminated names. Without the value there is nothing to forget.
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, w!("KeenShot")) };
}

/// Makes KeenShot start at sign-in, this executable, or stop doing so. When the Store package's startup task stays
/// off, the error is a code the preferences show as a sentence (`AUTOSTART_REFUSED` in `Preferences.tsx`): the user
/// turned it off in Task Manager's startup apps (only there can it be turned on again), or a policy did.
pub fn set_autostart(on: bool) -> Result<(), String> {
    if bridge::packaged() {
        let task = startup_task().map_err(text)?;
        if !on {
            return task.Disable().map_err(text);
        }
        return match task.RequestEnableAsync().and_then(|asked| asked.join()) {
            Ok(StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy) => Ok(()),
            Ok(StartupTaskState::DisabledByUser) => Err("disabled by user".into()),
            Ok(StartupTaskState::DisabledByPolicy) => Err("disabled by policy".into()),
            Ok(state) => Err(format!("startup task left {}", state.0)),
            Err(error) => Err(text(error)),
        };
    }
    let result = if on {
        let exe = std::env::current_exe().map_err(crate::text)?;
        let line: Vec<u16> = format!("\"{}\"", exe.display())
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: `line` is null-terminated and its byte length is passed.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                w!("KeenShot"),
                REG_SZ.0,
                Some(line.as_ptr().cast()),
                (line.len() * 2) as u32,
            )
        }
    } else {
        // SAFETY: static null-terminated names.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("KeenShot")) } {
            // Already gone, as an update's installer leaves it.
            ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
            result => result,
        }
    };
    result.ok().map_err(text)
}

/// Makes Windows hand `keenshot://` links to this executable, which passes them to the running KeenShot.
/// Written at each launch, so the links follow the executable when it moves; the uninstaller removes it.
pub fn register_links() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(crate::text)?;
    let set = |key: PCWSTR, name: PCWSTR, value: &str| {
        let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let bytes = (value.len() * 2) as u32;
        // SAFETY: `value` is null-terminated and `bytes` is its byte length.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                REG_SZ.0,
                Some(value.as_ptr().cast()),
                bytes,
            )
        }
        .ok()
        .map_err(text)
    };
    set(
        w!(r"Software\Classes\keenshot"),
        PCWSTR::null(),
        "URL:KeenShot",
    )?;
    set(w!(r"Software\Classes\keenshot"), w!("URL Protocol"), "")?;
    set(
        w!(r"Software\Classes\keenshot\DefaultIcon"),
        PCWSTR::null(),
        &format!("\"{}\",0", exe.display()),
    )?;
    set(
        w!(r"Software\Classes\keenshot\shell\open\command"),
        PCWSTR::null(),
        &format!("\"{}\" \"%1\"", exe.display()),
    )
}

/// Windows opens its own capture tool on Print Screen (a setting of Windows, on unless the user turned it off).
pub fn print_screen_reserved() -> bool {
    let mut value = 1u32;
    let mut size = 4u32;
    // SAFETY: `value` is a u32 and `size` its 4 bytes, as RRF_RT_REG_DWORD expects.
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Control Panel\Keyboard"),
            w!("PrintScreenKeyForSnippingEnabled"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    value != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_failed_drag_balances_nested_ole() {
        std::thread::spawn(|| {
            // SAFETY: this fresh thread owns the successful OLE call and balances it here.
            unsafe { OleInitialize(None) }.unwrap();
            let missing =
                std::env::temp_dir().join(format!("absent-{}/file.png", std::process::id()));
            assert!(drag_file(&missing, None).is_err());
            // SAFETY: release our OLE count, then probe for a leaked initialization on this same thread.
            let status = unsafe {
                OleUninitialize();
                let result = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                if result.is_ok() {
                    windows::Win32::System::Com::CoUninitialize();
                }
                result
            };
            assert_eq!(status, S_OK);
        })
        .join()
        .unwrap();
    }

    /// The busy blocks of the process heap, where global memory is allocated, that are `size` bytes long.
    fn heap_blocks(size: usize) -> usize {
        use windows::Win32::System::Memory::{
            GetProcessHeap, HeapLock, HeapUnlock, HeapWalk, PROCESS_HEAP_ENTRY,
        };
        use windows::Win32::System::SystemServices::PROCESS_HEAP_ENTRY_BUSY;
        // SAFETY: the heap is locked for the whole walk, and `entry` starts zeroed as `HeapWalk` asks.
        unsafe {
            let heap = GetProcessHeap().unwrap();
            HeapLock(heap).unwrap();
            let mut entry = PROCESS_HEAP_ENTRY::default();
            let mut found = 0;
            while HeapWalk(heap, &mut entry).is_ok() {
                if entry.wFlags & PROCESS_HEAP_ENTRY_BUSY as u16 != 0
                    && entry.cbData as usize == size
                {
                    found += 1;
                }
            }
            let _ = HeapUnlock(heap);
            found
        }
    }

    #[test]
    fn the_clipboard_blocks_already_allocated_are_freed_when_one_fails() {
        // An odd size no other test allocates; an empty block cannot be locked, so `global` fails on it.
        const SIZE: usize = 3_000_017;
        let bitmap = vec![1u8; SIZE];
        let before = heap_blocks(SIZE);
        let result = globals(vec![
            (CF_DIB, &bitmap[..]),
            (CLIPBOARD_FORMAT(0xC000), &[][..]),
        ]);
        assert!(result.is_err(), "an empty block was allocated");
        assert_eq!(
            heap_blocks(SIZE),
            before,
            "the bitmap block allocated before the failure is still held"
        );
        // The count does see a block that is held.
        let held = global(&bitmap).unwrap();
        assert_eq!(heap_blocks(SIZE), before + 1);
        // SAFETY: allocated just above and given to no one.
        let _ = unsafe { GlobalFree(Some(held)) };
    }

    #[test]
    fn a_startup_task_turned_off_by_the_user_or_a_policy_reads_as_off() {
        assert!(startup_on(StartupTaskState::Enabled));
        assert!(startup_on(StartupTaskState::EnabledByPolicy));
        assert!(!startup_on(StartupTaskState::Disabled));
        assert!(!startup_on(StartupTaskState::DisabledByUser));
        assert!(!startup_on(StartupTaskState::DisabledByPolicy));
    }

    #[test]
    fn bgra_swaps_channels_and_flips_rows() {
        let image = RgbaImage::from_raw(1, 2, vec![1, 2, 3, 255, 10, 20, 30, 128]).unwrap();
        assert_eq!(bgra(&image, true, false), [30, 20, 10, 128, 3, 2, 1, 255]);
        assert_eq!(bgra(&image, false, true), [3, 2, 1, 255, 15, 10, 5, 128]);
    }

    #[test]
    fn a_clipboard_bitmap_reads_back() {
        let image = RgbaImage::from_fn(3, 2, |x, y| {
            image::Rgba([x as u8 * 80, y as u8 * 90, 7, 200])
        });
        let header = BITMAPINFOHEADER {
            biSize: 40,
            biWidth: 3,
            biHeight: 2,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut dib = raw(&header);
        dib.extend(bgra(&image, true, false));
        assert_eq!(from_dib(&dib).unwrap(), image, "bottom-up, alpha kept");

        // 24 bits, top-down, rows padded to four bytes: opaque.
        let header = BITMAPINFOHEADER {
            biSize: 40,
            biWidth: 1,
            biHeight: -2,
            biPlanes: 1,
            biBitCount: 24,
            ..Default::default()
        };
        let mut dib = raw(&header);
        dib.extend([3, 2, 1, 0, 30, 20, 10, 0]);
        let read = from_dib(&dib).unwrap();
        assert_eq!(read.as_raw(), &[1, 2, 3, 255, 10, 20, 30, 255]);
        assert!(from_dib(&dib[..44]).is_err(), "cut short");
    }

    #[test]
    fn moment_names_the_month() {
        let moment = moment(String::new(), String::new());
        assert!((1..=12).contains(&moment.month));
        assert!(!moment.month_name.is_empty() && !moment.month_name.contains('\0'));
    }
}
