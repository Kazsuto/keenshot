//! The window of the drawings, the same one in a take and in its isolated trial. It is shown, hidden and restyled through
//! Tauri alone: whatever Windows does behind its back, Tauri undoes with its next order.
use super::*;
use tauri::WindowEvent;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Its handle, 0 for none.
static SHEET: AtomicU64 = AtomicU64::new(0);
static ASKED: AtomicBool = AtomicBool::new(false);

/// Left, top, width and height on the desktop.
pub type Place = (i32, i32, i32, i32);

fn sheet() -> HWND {
    HWND(SHEET.load(SeqCst) as *mut c_void)
}

/// From now on `window` is the one the drawings are in. The pointer goes through it until the tools say so.
pub fn adopt(window: &WebviewWindow) -> Result<(), String> {
    let handle = window.hwnd().map_err(crate::text)?.0 as u64;
    window.set_ignore_cursor_events(true).map_err(crate::text)?;
    let (app, label) = (window.app_handle().clone(), window.label().to_owned());
    window.on_window_event(move |event| match event {
        // A window that takes the keyboard comes to the front, over the bar.
        WindowEvent::Focused(true) => surfaces::raise_tools(&app),
        WindowEvent::Destroyed => {
            let _ = SHEET.compare_exchange(handle, 0, SeqCst, SeqCst);
            board::lost(&app, &label);
        }
        _ => {}
    });
    SHEET.store(handle, SeqCst);
    Ok(())
}

pub fn forget() {
    SHEET.store(0, SeqCst);
}

fn settled(sheet: HWND, place: Option<Place>) -> bool {
    let mut now = Default::default();
    // SAFETY: a stale handle only makes these calls fail; `now` is a writable local.
    unsafe {
        let shown = IsWindowVisible(sheet).as_bool();
        place.map_or(!shown, |place| {
            shown
                && GetWindowRect(sheet, &mut now).is_ok()
                && (
                    now.left,
                    now.top,
                    now.right - now.left,
                    now.bottom - now.top,
                ) == place
        })
    }
}

/// Lays the drawings there, or hides them. Called by the capture loop: nothing here waits for the UI thread.
pub fn lay(app: &AppHandle, place: Option<Place>) {
    if sheet().is_invalid() || settled(sheet(), place) || ASKED.swap(true, SeqCst) {
        return;
    }
    let ui = app.clone();
    let asked = app.run_on_main_thread(move || {
        ASKED.store(false, SeqCst);
        settle(&ui, place);
    });
    if asked.is_err() {
        ASKED.store(false, SeqCst);
    }
}

fn settle(app: &AppHandle, place: Option<Place>) {
    let sheet = sheet();
    let own = |window: &WebviewWindow| window.hwnd().is_ok_and(|handle| handle == sheet);
    let Some(window) = surfaces::boards(app).find(own) else {
        return;
    };
    let Some((x, y, width, height)) = place else {
        return crate::report("drawings", window.hide());
    };
    let flags = SWP_NOACTIVATE | SWP_NOZORDER;
    // SAFETY: a window of this app, on its own thread; the hook sees this thread alone and goes at once.
    unsafe {
        let _ = SetWindowPos(sheet, None, x, y, width, height, flags);
        if IsWindowVisible(sheet).as_bool() {
            return;
        }
        // Tauri activates each window it shows, and the application would lose the keyboard.
        let calm = SetWindowsHookExW(WH_CBT, Some(inactive), None, GetCurrentThreadId());
        crate::report("drawings", window.show());
        if let Ok(calm) = calm {
            let _ = UnhookWindowsHookEx(calm);
        }
    }
    surfaces::raise_tools(app);
}

unsafe extern "system" fn inactive(code: i32, wide: WPARAM, long: LPARAM) -> LRESULT {
    if code == HCBT_ACTIVATE as i32 {
        return LRESULT(1);
    }
    // SAFETY: the arguments Windows gave.
    unsafe { CallNextHookEx(None, code, wide, long) }
}

/// The pointer draws, or goes through to the application under the drawings.
pub fn reach(app: &AppHandle, on: bool) {
    for window in surfaces::boards(app) {
        crate::report("drawing", window.set_ignore_cursor_events(!on));
    }
}

/// Whether the keyboard may come to the drawings.
pub fn open_to_keyboard(app: &AppHandle, on: bool) {
    for window in surfaces::boards(app) {
        crate::report("typing", window.set_focusable(on));
    }
}

/// Whether the drawings have the keyboard.
#[cfg(not(test))]
pub fn typing() -> bool {
    // SAFETY: no argument.
    !sheet().is_invalid() && unsafe { GetForegroundWindow() } == sheet()
}
