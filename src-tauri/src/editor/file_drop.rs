//! Explorer drops on the empty editor and Studio history. Only take names from OLE: Tauri's default handler
//! inspects paths and grants access to directories before delivering its event.
use std::ffi::OsString;
use std::os::windows::{ffi::OsStringExt, fs::MetadataExt};
use std::path::{Component, Path, PathBuf};

use tauri::{AppHandle, Emitter, Manager, WebviewWindow, WindowEvent};
use windows::core::{implement, Ref, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, POINTL};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop,
    ReleaseStgMedium, RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::EnumChildWindows;

/// After the drive check, walk from the root without following a junction or link to a share.
pub(super) fn regular_file(path: &Path) -> bool {
    let mut at = PathBuf::new();
    for part in path.components() {
        at.push(part);
        match part {
            Component::Prefix(_) | Component::RootDir => continue,
            Component::Normal(name) if !name.to_string_lossy().contains(':') => {}
            _ => return false,
        }
        let Ok(meta) = at.symlink_metadata() else {
            return false;
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return false;
        }
        if at == path {
            return meta.is_file();
        }
    }
    false
}

#[implement(IDropTarget)]
struct Target {
    app: AppHandle,
    label: String,
}

pub(crate) fn install(window: &WebviewWindow) -> tauri::Result<()> {
    unsafe extern "system" fn clear_child(hwnd: HWND, _: LPARAM) -> BOOL {
        // SAFETY: EnumChildWindows supplied a descendant of this window. Let OLE find the parent.
        let _ = unsafe { RevokeDragDrop(hwnd) };
        true.into()
    }

    let (send, receive) = std::sync::mpsc::channel();
    let editor = window.clone();
    window.run_on_main_thread(move || {
        let install = || -> tauri::Result<()> {
            let hwnd = editor.hwnd()?;
            let target: IDropTarget = Target {
                app: editor.app_handle().clone(),
                label: editor.label().to_owned(),
            }
            .into();
            // SAFETY: the hidden window belongs to this UI thread. OLE owns a reference until
            // Tao revokes the window target at WM_DESTROY, before the Destroyed event.
            unsafe {
                OleInitialize(None).map_err(std::io::Error::other)?;
                if let Err(error) = RegisterDragDrop(hwnd, &target) {
                    OleUninitialize();
                    return Err(std::io::Error::other(error).into());
                }
                let _ = EnumChildWindows(Some(hwnd), Some(clear_child), LPARAM(0));
            }
            editor.on_window_event(|event| {
                if let WindowEvent::Destroyed = event {
                    // SAFETY: balances the successful initialization on this window's UI thread.
                    unsafe { OleUninitialize() };
                }
            });
            Ok(())
        };
        let _ = send.send(install());
    })?;
    receive.recv().map_err(std::io::Error::other)?
}

/// Read exactly one path, without asking the shell to resolve any items.
fn single_path(data: &IDataObject) -> Option<PathBuf> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    // SAFETY: GetData supplies an HDROP in global memory for this format. DragQueryFileW
    // writes at most the buffer length. Release the medium once, including on refusal.
    unsafe {
        let mut medium = data.GetData(&format).ok()?;
        let files = HDROP(medium.u.hGlobal.0);
        let path = (DragQueryFileW(files, u32::MAX, None) == 1).then(|| {
            let mut name = vec![0; 32768];
            let n = DragQueryFileW(files, 0, Some(&mut name)) as usize;
            (0 < n && n < name.len() - 1).then(|| PathBuf::from(OsString::from_wide(&name[..n])))
        });
        ReleaseStgMedium(&mut medium);
        path.flatten()
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let _ = self.app.emit_to(&self.label, "editor:hover", true);
        self.DragOver(keys, pt, effect)
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        // SAFETY: OLE supplies the writable allowed effects for this callback.
        if let Some(effect) = unsafe { effect.as_mut() } {
            *effect &= DROPEFFECT_COPY;
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        let _ = self.app.emit_to(&self.label, "editor:hover", false);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.DragLeave()?;
        self.DragOver(keys, pt, effect)?;
        // SAFETY: the same effect pointer remains valid until this callback returns.
        if unsafe { effect.as_ref() } == Some(&DROPEFFECT_COPY) {
            let path = data.as_ref().and_then(single_path);
            let (app, label) = (self.app.clone(), self.label.clone());
            // Opening another window from this callback would deadlock the main thread.
            std::thread::Builder::new().spawn(move || super::dropped(&app, &label, path))?;
        }
        Ok(())
    }
}

/// Exercise the Explorer data format on the hidden history window without
/// starting a system drag, activating a window or moving the pointer.
#[cfg(test)]
pub(crate) fn trial_drop(window: WebviewWindow, path: PathBuf) {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};
    let target: IDropTarget = Target {
        app: window.app_handle().clone(),
        label: window.label().to_owned(),
    }
    .into();
    let mut effect = DROPEFFECT_COPY;
    // SAFETY: the window thread has OLE initialized by install. Only the
    // trial's own local files are used. The data and effect outlive Drop.
    unsafe {
        let item: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from(path.as_path()), None).unwrap();
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).unwrap();
        target
            .Drop(&data, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut effect)
            .unwrap();
    }
}
