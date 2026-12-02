//! What KeenShot asks of Windows and its shell: clock, foreground window, pointer, desktop
//! icons and wallpaper, clipboard, recycle bin, File Explorer, file and folder dialogs, drag and drop.

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use image::RgbaImage;
use windows::core::{implement, w, Interface, BOOL, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GlobalFree, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HANDLE, HGLOBAL, HWND,
    POINT, SIZE, S_OK,
};
use windows::Win32::Globalization::GetDateFormatEx;
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, GetSysColor, BITMAPINFOHEADER, COLOR_BACKGROUND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IDataObject, IServiceProvider, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, CF_DIB, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY,
    DROPEFFECT_NONE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU};
use windows::Win32::UI::Shell::{
    BHID_DataObject, CLSID_DragDropHelper, IFolderView2, IShellBrowser, IShellWindows, ShellWindows, SID_STopLevelBrowser,
    FOLDERFLAGS, FWF_NOICONS, SWC_DESKTOP, SWFO_NEEDDISPATCH, FileOpenDialog, IDragSourceHelper, IFileOpenDialog, IShellItem,
    SHCreateItemFromParsingName, SHFileOperationW, DROPFILES, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI,
    FOF_SILENT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FO_DELETE, SHDRAGIMAGE, SHFILEOPSTRUCTW, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    SetCursorPos, SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use crate::output::{Format, Moment};

fn text(error: windows::core::Error) -> String {
    error.to_string()
}

/// The path as a wide string ending with two zeros, as the shell wants its lists of paths.
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0, 0]).collect()
}

/// The local date and time, month and weekday named in the language of Windows, and `app` and `title`.
pub fn moment(app: String, title: String) -> Moment {
    let now = unsafe { GetLocalTime() };
    let named = |pattern: PCWSTR| {
        let mut buffer = [0u16; 64];
        let length = unsafe {
            GetDateFormatEx(PCWSTR::null(), Default::default(), Some(&now), pattern, Some(&mut buffer), PCWSTR::null())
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
    window_source(unsafe { GetForegroundWindow() }.0 as isize)
}

/// The program file name of the application that owns `window` (`HWND`), and the window's title.
pub fn window_source(window: isize) -> (String, String) {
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
                let read =
                    QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(program.as_mut_ptr()), &mut size);
                let _ = CloseHandle(handle);
                read
            })
            .map(|_| {
                let path = PathBuf::from(String::from_utf16_lossy(&program[..size as usize]));
                path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
            })
            .unwrap_or_default();
        (app, String::from_utf16_lossy(&title[..length]))
    }
}


/// Moves the pointer by `dx`, `dy` physical pixels.
pub fn nudge(dx: i32, dy: i32) {
    let mut point = POINT::default();
    unsafe {
        if GetCursorPos(&mut point).is_ok() {
            let _ = SetCursorPos(point.x + dx, point.y + dy);
        }
    }
}

/// The view of the desktop folder, which shows the desktop icons.
fn desktop_view() -> Result<IFolderView2, String> {
    unsafe {
        // Any apartment will do: an error here only says the thread already has one.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).map_err(text)?;
        let (desktop, none) = (VARIANT::from(0i32), VARIANT::default()); // CSIDL_DESKTOP
        let mut window = 0;
        let found = windows.FindWindowSW(&desktop, &none, SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH).map_err(text)?;
        let provider: IServiceProvider = found.cast().map_err(text)?;
        let browser: IShellBrowser = provider.QueryService(&SID_STopLevelBrowser).map_err(text)?;
        browser.QueryActiveShellView().map_err(text)?.cast().map_err(text)
    }
}

pub fn icons_shown() -> bool {
    let flags = desktop_view().and_then(|view| unsafe { view.GetCurrentFolderFlags() }.map_err(text));
    flags.is_ok_and(|flags| flags & FWF_NOICONS.0 as u32 == 0)
}

/// Shows or hides the desktop icons without moving them, as the desktop's "Show desktop icons" entry does.
/// File Explorer remembers it: should KeenShot stop while they are hidden, that entry of the desktop's
/// right-click menu (View) shows them again. Hiding the icons' window instead does not hold, desktop
/// tools show it again within a second.
pub fn show_icons(show: bool) {
    let flags = if show { FOLDERFLAGS(0) } else { FWF_NOICONS };
    if let Err(error) = desktop_view().and_then(|view| unsafe { view.SetCurrentFolderFlags(FWF_NOICONS.0 as u32, flags.0 as u32) }.map_err(text)) {
        eprintln!("desktop icons: {error}");
    }
}

/// The current desktop wallpaper, or `None` when it is a plain color or cannot be read.
// ponytail: one wallpaper for every screen; ask IDesktopWallpaper per monitor if screens differ.
pub fn wallpaper() -> Option<RgbaImage> {
    let mut path = [0u16; 1024];
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            Some(path.as_mut_ptr() as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    let length = path.iter().position(|&unit| unit == 0).unwrap_or(0);
    let chosen = PathBuf::from(String::from_utf16_lossy(&path[..length]));
    // Windows keeps its own copy, which outlives the file the user picked.
    let copy = std::env::var_os("APPDATA").map(|data| PathBuf::from(data).join(r"Microsoft\Windows\Themes\TranscodedWallpaper"));
    [Some(chosen).filter(|path| !path.as_os_str().is_empty()), copy].into_iter().flatten().find_map(|path| {
        let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
        reader.decode().ok().map(|image| image.to_rgba8())
    })
}

/// The plain color of the desktop.
pub fn desktop_color() -> [u8; 3] {
    let color = unsafe { GetSysColor(COLOR_BACKGROUND) }; // 0x00BBGGRR
    [color as u8, (color >> 8) as u8, (color >> 16) as u8]
}

/// Blue, green, red, alpha bytes of the image, rows from the bottom up when `bottom_up`.
fn bgra(image: &RgbaImage, bottom_up: bool, premultiply: bool) -> Vec<u8> {
    let row = image.width() as usize * 4;
    let mut out = Vec::with_capacity(image.as_raw().len());
    let rows: Box<dyn Iterator<Item = &[u8]>> =
        if bottom_up { Box::new(image.chunks_exact(row).rev()) } else { Box::new(image.chunks_exact(row)) };
    for pixel in rows.flat_map(|row| row.as_chunks::<4>().0) {
        let scale = |value: u8| if premultiply { (value as u16 * pixel[3] as u16 / 255) as u8 } else { value };
        out.extend([scale(pixel[2]), scale(pixel[1]), scale(pixel[0]), pixel[3]]);
    }
    out
}

/// `bytes` in movable global memory, as the clipboard takes it.
fn global(bytes: &[u8]) -> Result<HGLOBAL, String> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(text)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory) as *mut u8, bytes.len());
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

/// The bytes of a plain structure, as Windows lays it out.
fn raw<T>(value: &T) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts(value as *const T as *const u8, std::mem::size_of::<T>()) }.to_vec()
}

/// Puts the image on the clipboard as a device-independent bitmap every application pastes and,
/// with it, the file, which File Explorer pastes as a copy of that file.
pub fn copy_image(image: &RgbaImage, file: &Path) -> Result<(), String> {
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
    // A list of wide paths, after the header that says where it starts.
    let list = DROPFILES { pFiles: std::mem::size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
    let mut files = raw(&list);
    files.extend(wide(file).iter().flat_map(|unit| unit.to_le_bytes()));

    let formats = [(CF_DIB, global(&bitmap)?), (CF_HDROP, global(&files)?)];
    unsafe {
        let opened = OpenClipboard(None).map_err(text);
        if opened.is_ok() {
            let _ = EmptyClipboard();
        }
        let mut result = opened.clone();
        for (format, memory) in formats {
            let set = opened.clone().and_then(|_| SetClipboardData(format.0 as u32, Some(HANDLE(memory.0))).map_err(text));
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

/// Moves a file to the recycle bin, without asking.
pub fn recycle(path: &Path) -> Result<(), String> {
    let from = wide(path);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    match unsafe { SHFileOperationW(&mut operation) } {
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
    Command::new("explorer").raw_arg(argument).spawn().map(|_| ()).map_err(|error| error.to_string())
}

/// Opens the file in the application Windows associates with it.
pub fn open(path: &Path) -> Result<(), String> {
    Command::new("explorer").arg(path).spawn().map(|_| ()).map_err(|error| error.to_string())
}

/// Asks where to save an image, `name` proposed and its `format` chosen in the list of types.
/// `None` when the user cancels.
pub fn save_dialog(name: &str, format: Format) -> Option<PathBuf> {
    const FORMATS: [Format; 4] = [Format::Png, Format::Jpeg, Format::Webp, Format::Avif];
    let mut file = [0u16; 1024];
    for (slot, unit) in file.iter_mut().zip(name.encode_utf16().take(1000)) {
        *slot = unit;
    }
    // A label then a pattern for each type, the list ending with an empty pair.
    let filters: Vec<u16> = FORMATS
        .iter()
        .flat_map(|format| {
            let extension = format.extension();
            format!("{}\0*.{extension}\0", extension.to_uppercase()).encode_utf16().collect::<Vec<_>>()
        })
        .chain([0])
        .collect();
    let extension = HSTRING::from(format.extension());
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filters.as_ptr()),
        nFilterIndex: FORMATS.iter().position(|each| *each == format).unwrap_or(0) as u32 + 1,
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        // The dialog then adds the extension of the type the user picks.
        lpstrDefExt: PCWSTR(extension.as_ptr()),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe { GetSaveFileNameW(&mut dialog) }.as_bool().then(|| {
        let length = file.iter().position(|&unit| unit == 0).unwrap_or(0);
        PathBuf::from(String::from_utf16_lossy(&file[..length]))
    })
}

/// Asks for a folder, opening on `start`, the dialog held by the window `owner`. `None` when the user
/// cancels. Runs on a thread of its own: the dialog needs a single-threaded COM apartment.
pub fn pick_folder(owner: isize, start: PathBuf) -> Result<Option<PathBuf>, String> {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(text)?;
        dialog.SetOptions(dialog.GetOptions().map_err(text)? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).map_err(text)?;
        if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start.as_path()), None) {
            let _ = dialog.SetFolder(&folder);
        }
        if dialog.Show(Some(HWND(owner as _))).is_err() {
            return Ok(None); // cancelled
        }
        let name = dialog.GetResult().and_then(|item| item.GetDisplayName(SIGDN_FILESYSPATH)).map_err(text)?;
        let path = name.to_string().map(PathBuf::from).map_err(|error| error.to_string());
        CoTaskMemFree(Some(name.0 as _));
        path.map(Some)
    })
    .join()
    .map_err(|_| "the folder dialog failed".to_string())?
}

/// True while Alt or Ctrl is held: the keys that keep a thumbnail after its file was dropped.
pub fn keep_down() -> bool {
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

/// Drags the file out of KeenShot, `preview` following the pointer, until the mouse button is released.
/// True when a target took the file. Call it on the main thread while the button is down.
pub fn drag_file(path: &Path, preview: &RgbaImage) -> Result<bool, String> {
    unsafe {
        // Already done by the window runtime on its thread; a second call only counts a reference.
        let _ = OleInitialize(None);
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None).map_err(text)?;
        // The shell's own data object for the file: every format a target may ask for.
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).map_err(text)?;
        let source: IDropSource = DropSource.into();

        if let Ok(helper) = CoCreateInstance::<_, IDragSourceHelper>(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)
        {
            let (width, height) = (preview.width() as i32, preview.height() as i32);
            let pixels = bgra(preview, false, true);
            let bitmap = CreateBitmap(width, height, 1, 32, Some(pixels.as_ptr().cast()));
            let image = SHDRAGIMAGE {
                sizeDragImage: SIZE { cx: width, cy: height },
                ptOffset: POINT { x: width / 2, y: height / 2 },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgra_swaps_channels_and_flips_rows() {
        let image = RgbaImage::from_raw(1, 2, vec![1, 2, 3, 255, 10, 20, 30, 128]).unwrap();
        assert_eq!(bgra(&image, true, false), [30, 20, 10, 128, 3, 2, 1, 255]);
        assert_eq!(bgra(&image, false, true), [3, 2, 1, 255, 15, 10, 5, 128]);
    }

    #[test]
    fn moment_names_the_month() {
        let moment = moment(String::new(), String::new());
        assert!((1..=12).contains(&moment.month));
        assert!(!moment.month_name.is_empty() && !moment.month_name.contains('\0'));
    }
}
