//! What KeenShot asks of the Windows shell: clipboard, recycle bin, File Explorer, save dialog, drag and drop.

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use image::RgbaImage;
use windows::core::{implement, w, BOOL, HRESULT, HSTRING, PWSTR};
use windows::Win32::Foundation::{
    GlobalFree, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HANDLE, POINT, SIZE, S_OK,
};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, BITMAPINFOHEADER};
use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, CF_DIB, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU};
use windows::Win32::UI::Shell::{
    CLSID_DragDropHelper, IDragSourceHelper, IShellItem, SHCreateItemFromParsingName, SHFileOperationW,
    BHID_DataObject, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHDRAGIMAGE,
    SHFILEOPSTRUCTW,
};

fn text(error: windows::core::Error) -> String {
    error.to_string()
}

/// The path as a wide string ending with two zeros, as the shell wants its lists of paths.
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0, 0]).collect()
}

/// Local date and time, in a form valid in a file name: `2026-01-31 16.22.05`.
pub fn stamp() -> String {
    let now = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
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

/// Puts the image on the clipboard, as a device-independent bitmap every application pastes.
pub fn copy_image(image: &RgbaImage) -> Result<(), String> {
    let header = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: image.width() as i32,
        biHeight: image.height() as i32, // positive: rows run bottom-up, the only order every application reads
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let pixels = bgra(image, true, false);
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, 40 + pixels.len()).map_err(text)?;
        let target = GlobalLock(memory) as *mut u8;
        std::ptr::copy_nonoverlapping(&header as *const _ as *const u8, target, 40);
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), target.add(40), pixels.len());
        let _ = GlobalUnlock(memory);
        let set = OpenClipboard(None).and_then(|_| {
            let _ = EmptyClipboard();
            let set = SetClipboardData(CF_DIB.0 as u32, Some(HANDLE(memory.0)));
            let _ = CloseClipboard();
            set
        });
        // The clipboard owns the memory once it took it; it is ours to free otherwise.
        if set.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        set.map(|_| ()).map_err(text)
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

/// Asks where to save a PNG, `name` proposed. `None` when the user cancels.
pub fn save_dialog(name: &str) -> Option<PathBuf> {
    let mut file = [0u16; 1024];
    for (slot, unit) in file.iter_mut().zip(name.encode_utf16().take(1000)) {
        *slot = unit;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: w!("PNG\0*.png\0"),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrDefExt: w!("png"),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe { GetSaveFileNameW(&mut dialog) }.as_bool().then(|| {
        let length = file.iter().position(|&unit| unit == 0).unwrap_or(0);
        PathBuf::from(String::from_utf16_lossy(&file[..length]))
    })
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
    fn stamp_is_a_valid_file_name() {
        let stamp = stamp();
        assert_eq!(stamp.len(), 19);
        assert!(!stamp.contains([':', '/', '\\']));
    }
}
