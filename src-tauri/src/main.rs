// KeenShot core: the only layer that talks to Windows. It owns the state and the windows;
// the UI renders and sends the typed commands of `commands.rs`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod glass;
mod surfaces;

use std::thread;

use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, RunEvent};

/// Reports a failed window operation. There is no log file yet: stderr shows in `pnpm tauri dev`.
fn report(what: &str, result: tauri::Result<()>) {
    if let Err(error) = result {
        eprintln!("{what}: {error}");
    }
}

fn open_preferences(app: &AppHandle) {
    // Windows deadlocks when a window is created from an event handler: build it on another thread.
    let app = app.clone();
    thread::spawn(move || report("open preferences", surfaces::open_preferences(&app)));
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::quit,
            commands::overlay_ready,
            commands::overlay_dismiss,
            commands::overlay_hide,
            commands::glass_backdrop,
        ])
        .setup(|app| {
            let icon = app.default_window_icon().expect("bundled icon").clone();
            TrayIconBuilder::new()
                .icon(icon)
                .tooltip("KeenShot")
                .on_tray_icon_event(|tray, event| {
                    let TrayIconEvent::Click { button, button_state: MouseButtonState::Up, .. } = event else {
                        return;
                    };
                    match button {
                        MouseButton::Left => report("show overlays", surfaces::show_overlays(tray.app_handle())),
                        // Stands in for the tray menu, which is a KeenShot surface still to build.
                        MouseButton::Right => open_preferences(tray.app_handle()),
                        _ => {}
                    }
                })
                .build(app)?;
            surfaces::init_overlays(app.handle())?;

            // Debug builds only: KEENSHOT_DEV_OPEN=preferences,overlay opens surfaces at launch,
            // so a change can be checked without clicking the tray icon.
            // "overlay" dims the screens for three seconds, then dismisses the selection.
            #[cfg(debug_assertions)]
            if let Ok(open) = std::env::var("KEENSHOT_DEV_OPEN") {
                let app = app.handle().clone();
                thread::spawn(move || {
                    thread::sleep(std::time::Duration::from_secs(2));
                    if open.contains("overlay") {
                        report("show overlays", surfaces::show_overlays(&app));
                        thread::sleep(std::time::Duration::from_secs(3));
                        report("dismiss overlays", surfaces::dismiss_overlays(&app));
                    }
                    if open.contains("preferences") {
                        report("open preferences", surfaces::open_preferences(&app));
                    }
                });
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to start KeenShot")
        .run(|_, event| {
            // KeenShot lives in the tray: closing the last visible window must not end it.
            if let RunEvent::ExitRequested { api, code: None, .. } = event {
                api.prevent_exit();
            }
        });
}
