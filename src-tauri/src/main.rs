// KeenShot core: the only layer that talks to Windows. It owns the state and the windows;
// the UI renders and sends the typed commands of `commands.rs`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod commands;
mod glass;
mod output;
mod settings;
mod shell;
mod surfaces;
mod thumbs;

use std::thread;

use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, RunEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// Global shortcut of the area capture.
// ponytail: fixed until the preferences let the user change it and report a conflict.
const AREA_SHORTCUT: &str = "Ctrl+Shift+Digit1";

/// Reports a failed window operation. There is no log file yet: stderr shows in `pnpm tauri dev`.
fn report(what: &str, result: tauri::Result<()>) {
    if let Err(error) = result {
        eprintln!("{what}: {error}");
    }
}

fn main() {
    tauri::Builder::default()
        // First plugin, so a second launch stops before it creates anything. The first instance has nothing to do.
        .plugin(tauri_plugin_single_instance::init(|_, _, _| {}))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(thumbs::Thumbs::default())
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::quit,
            commands::preferences_open,
            commands::selection_start,
            commands::selection_capture,
            commands::overlay_ready,
            commands::overlay_dismiss,
            commands::overlay_hide,
            commands::glass_backdrop,
            commands::thumbs_state,
            commands::thumb_image,
            commands::thumb_do,
            commands::thumb_hover,
            commands::thumb_drag,
            commands::settings_get,
            commands::settings_set,
            commands::name_preview,
            commands::folder_info,
            commands::folder_pick,
        ])
        .setup(|app| {
            app.manage(settings::load(app.handle()));
            let icon = app.default_window_icon().expect("bundled icon").clone();
            TrayIconBuilder::new()
                .icon(icon)
                .tooltip("KeenShot")
                .on_tray_icon_event(|tray, event| {
                    let TrayIconEvent::Click { button, button_state: MouseButtonState::Up, position, .. } = event
                    else {
                        return;
                    };
                    match button {
                        // ponytail: always the area capture until the preferences offer the other left-click actions.
                        MouseButton::Left => report("show overlays", surfaces::show_overlays(tray.app_handle())),
                        MouseButton::Right => {
                            // Windows deadlocks when a window is created from an event handler: build it on another thread.
                            let app = tray.app_handle().clone();
                            thread::spawn(move || {
                                report("open menu", surfaces::open_menu(&app, position, "menu", surfaces::TRAY_MENU))
                            });
                        }
                        _ => {}
                    }
                })
                .build(app)?;
            surfaces::init_overlays(app.handle())?;
            thumbs::init(app.handle())?;
            // A shortcut another app already holds must not stop KeenShot from starting.
            let registered = app.global_shortcut().on_shortcut(AREA_SHORTCUT, |app, _, event| {
                if event.state() == ShortcutState::Pressed {
                    report("area shortcut", surfaces::toggle_overlays(app));
                }
            });
            if let Err(error) = registered {
                eprintln!("area shortcut {AREA_SHORTCUT}: {error}");
            }

            // Debug builds only: KEENSHOT_DEV_OPEN=preferences,overlay,menu opens surfaces at launch,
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
                    if open.contains("menu") {
                        let cursor = app.cursor_position().unwrap_or_default();
                        report("open menu", surfaces::open_menu(&app, cursor, "menu", surfaces::TRAY_MENU));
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
