// KeenShot core: the only layer that talks to Windows. It owns the state and the windows;
// the UI renders and sends the typed commands of `commands.rs`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(test)]
mod acl_test;
mod agent;
mod audio;
mod capture;
mod clients;
mod commands;
#[cfg(test)]
mod config_test;
mod editor;
mod feedback;
mod glass;
mod history;
mod library;
mod links;
mod marks;
mod media;
mod modes;
mod ocr;
mod output;
mod pick;
mod pins;
mod pipe;
mod record;
mod retouch;
mod scroll;
mod sensitive;
mod settings;
mod shell;
mod shortcuts;
mod style;
mod surfaces;
mod thumbs;
pub mod timeline;
mod updates;
#[cfg(any(test, all(debug_assertions, feature = "studio")))]
mod video_project;

use std::thread;

use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, RunEvent};

use settings::TrayClick;
use surfaces::Start;

/// The id of the tray icon, which the preferences show or hide.
pub const TRAY: &str = "keenshot";

/// Reports a failed window operation. There is no log file yet: stderr shows in `pnpm tauri dev`.
fn report(what: &str, result: tauri::Result<()>) {
    if let Err(error) = result {
        eprintln!("{what}: {error}");
    }
}

/// An error as the text a command returns.
pub fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Writes a file whole or not at all: to a hidden `.<name>.part` file next to it, renamed once written, so no other
/// file of the folder is touched. Its folder is made if needed.
pub fn write_whole(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    whole(path, |file| std::io::Write::write_all(file, bytes))
}

/// Reads a text file, again for up to 2 s while it is held: a file locked for a moment at sign-in (a sync client, an
/// antivirus) is read rather than taken for missing or unreadable.
/// ponytail: still held after 2 s, the error comes back.
pub fn read_held(path: &std::path::Path) -> std::io::Result<String> {
    let mut read = std::fs::read_to_string(path);
    for _ in 0..10 {
        match &read {
            Err(error)
                if !matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData
                ) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(200));
                read = std::fs::read_to_string(path);
            }
            _ => break,
        }
    }
    read
}

/// `write_whole` for any content: `write` fills the `.part` file, which is removed when anything fails.
fn whole(
    path: &std::path::Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().ok_or("no folder")?).map_err(text)?;
    let part = path.with_file_name(format!(
        ".{}.part",
        path.file_name().ok_or("no file name")?.to_string_lossy()
    ));
    let written = std::fs::File::create(&part)
        .and_then(|mut file| {
            write(&mut file)?;
            // On the disk before the rename: NTFS keeps a rename across a power cut, not data still in the cache.
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map_err(text)
}

/// KeenShot's data folder: settings, history, feedback, agents' captures and recordings in progress. For the `.exe`,
/// `%APPDATA%\<identifier>`. In the Store package, Windows sends a folder the package creates under `%APPDATA%` to
/// a copy private to the package, where `write_whole`'s rename fails and an agent outside the package cannot read:
/// the folder is then always named by its real path (`packaged_data`). Found once per launch: the choice between
/// the two folders must not change while KeenShot runs.
pub fn data_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    #[cfg(test)]
    if let Some(root) = app.try_state::<std::path::PathBuf>() {
        return Ok(root.join("drafts"));
    }
    static FOUND: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    if let Some(found) = FOUND.get() {
        return Ok(found.clone());
    }
    let roaming = app.path().app_data_dir().map_err(text)?;
    if !bridge::packaged() {
        return Ok(FOUND.get_or_init(|| roaming).clone());
    }
    let cache = windows::Storage::ApplicationData::Current()
        .and_then(|data| data.LocalCacheFolder())
        .and_then(|folder| folder.Path())
        .map_err(text)?;
    let private = std::path::PathBuf::from(cache.to_os_string())
        .join("Roaming")
        .join(&app.config().identifier);
    Ok(FOUND
        .get_or_init(|| packaged_data(private, roaming, |path| path.exists()))
        .clone())
}

/// The package's private copy (`<LocalCache>\Roaming\<identifier>`) once it exists; else `%APPDATA%\<identifier>`
/// when it exists, which is then the real folder a `.exe` KeenShot left, shared with it; else the private copy,
/// created by its real path.
fn packaged_data(
    private: std::path::PathBuf,
    roaming: std::path::PathBuf,
    exists: impl Fn(&std::path::Path) -> bool,
) -> std::path::PathBuf {
    match exists(&private) || !exists(&roaming) {
        true => private,
        false => roaming,
    }
}

/// `to` as a second name of the file `from` (a hard link), or a copy where the volume refuses one (another
/// drive, FAT): a recording kept in the temporary folder, the history and the captures folder then takes its
/// room on the disk once. Safe because KeenShot never writes a kept file in place: `write_whole` and the
/// retouch replace a file by renaming another over it, which leaves the other names on the old content.
pub fn link_or_copy(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    std::fs::hard_link(from, to).or_else(|_| copy_whole(from, to))
}

/// Copies `from` to `to`. In the Store package, read and written again where Windows' copy refuses: Windows encrypts
/// the package's data folder (EFS), and on Windows Home its copy, a hard link or a rename out of it to a folder that
/// is not encrypted fails, while a file read and written again comes out plain. The `.exe` keeps Windows' answer.
pub fn copy_whole(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    match std::fs::copy(from, to) {
        Ok(_) => Ok(()),
        Err(_) if bridge::packaged() => copy_again(from, to),
        Err(error) => Err(text(error)),
    }
}

/// Reads `from` and writes it again as `to`, whole or not at all (`whole`): `from` is read to its end before
/// anything takes the name `to`, so the two may be one file, or two names of one (a kept recording).
fn copy_again(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    whole(to, |file| {
        let mut source = std::fs::File::open(from)?;
        // A megabyte at a time: a recording weighs hundreds.
        let mut target = std::io::BufWriter::with_capacity(1 << 20, file);
        std::io::copy(&mut source, &mut target)?;
        std::io::Write::flush(&mut target)
    })
}

/// Runs the arguments of a launch, this one's or a second one's (`cwd`: its folder): a `keenshot://` link, or else
/// the file to edit. False when they name neither.
fn open_args(
    app: &tauri::AppHandle,
    args: &[String],
    cwd: &std::path::Path,
    at_launch: bool,
) -> bool {
    // The link first, before anything looks at the disk: a launcher that left its quotes unescaped could slip
    // an `--edit <path>`, or a network path that checking would reach, past the checks of the link commands.
    if let Some(link) = links::find(args) {
        links::open(app, link, at_launch);
        return true;
    }
    // A relative path names a file of the launch's folder, not of this one's. Never looked for on a share: the
    // check alone would reach it (`editor::from_args` refuses it).
    let args: Vec<String> = args
        .iter()
        .map(|arg| match cwd.join(arg) {
            // Metadata probes can follow junctions before project admission.
            #[cfg(any(test, all(debug_assertions, feature = "studio")))]
            path if !arg.starts_with('-') && retouch::studio::descriptor(&path) => {
                path.to_string_lossy().into_owned()
            }
            path if !arg.starts_with('-') && links::on_this_pc(&path) && path.is_file() => {
                path.to_string_lossy().into_owned()
            }
            _ => arg.clone(),
        })
        .collect();
    editor::from_args(app, &args)
}

fn preview_allowed(
    label: &str,
    path: &std::path::Path,
    folder: impl FnOnce() -> Result<std::path::PathBuf, String>,
) -> bool {
    match label {
        "library" => folder().is_ok_and(|folder| library::contains(&folder, path)),
        _ => retouch::preview(label, path),
    }
}

/// A separate data directory and single instance for each local timing run.
#[cfg(debug_assertions)]
fn video_run_id() -> Option<u128> {
    parse_run_id(&std::env::var("KEENSHOT_DEV_VIDEO_RUN").ok()?)
}

#[cfg(any(test, debug_assertions))]
fn parse_run_id(value: &str) -> Option<u128> {
    value.parse().ok()
}

fn main() {
    let mut context = tauri::generate_context!();
    // A debug build keeps its own data folder, `%APPDATA%\app.keenshot.dev`: it never reads, cleans or writes the
    // installed KeenShot's, even through a file virtualization that shows both folders as one.
    if cfg!(debug_assertions) {
        context.config_mut().identifier.push_str(".dev");
    }
    #[cfg(debug_assertions)]
    if let Some(id) = video_run_id() {
        context
            .config_mut()
            .identifier
            .push_str(&format!(".video-{id}"));
    }
    tauri::Builder::default()
        // First plugin, so a second launch stops before it creates anything. The first instance has nothing to do.
        // A second launch only hands over its arguments: a `keenshot://` link runs its command, a file (alone or
        // after `--edit`) opens in the editor; without one, the preferences open, the way back when the tray icon is hidden
        // (the control bar during a recording).
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            if !open_args(app, &args, std::path::Path::new(&cwd), false) {
                let app = app.clone();
                thread::spawn(move || {
                    // During a recording, its control bar: the preferences would show in the video.
                    if record::busy() {
                        report("record bar", surfaces::show_record_bar(&app))
                    } else {
                        report(
                            "open preferences",
                            surfaces::open_preferences_on(&app, None),
                        )
                    }
                });
            }
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(thumbs::Thumbs::default())
        // Tauri's asset scope is shared and additive. Recheck the requesting window on every read.
        .register_asynchronous_uri_scheme_protocol("asset", |context, request, responder| {
            let app = context.app_handle().clone();
            let label = context.webview_label().to_owned();
            tauri::async_runtime::spawn_blocking(move || {
                #[cfg(any(test, all(debug_assertions, feature = "studio")))]
                if label.starts_with("project-") {
                    return responder.respond(library::project_preview(&label, &request));
                }
                let response = library::preview(&request, |path| {
                    preview_allowed(&label, path, || settings::folder(&app))
                });
                responder.respond(response);
            });
        })
        // The small pictures of the library and history tiles (`library::tile`), made off the main thread.
        .register_asynchronous_uri_scheme_protocol("tile", |context, request, responder| {
            let app = context.app_handle().clone();
            let address = request.uri().to_string();
            let label = context.webview_label().to_owned();
            thread::spawn(move || {
                let (status, body, kind) = match library::tile(&app, &label, &address) {
                    Ok((body, kind)) => (200, body, kind),
                    Err(error) => {
                        eprintln!("tile: {error}");
                        (404, Vec::new(), "text/plain")
                    }
                };
                let response = tauri::http::Response::builder()
                    .status(status)
                    .header("Content-Type", kind)
                    .header("X-Content-Type-Options", "nosniff")
                    .body(body);
                if let Ok(response) = response {
                    responder.respond(response);
                }
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::quit,
            commands::toast_act,
            commands::updates_check,
            commands::updates_state,
            commands::updates_get,
            commands::preferences_open,
            commands::selection_start,
            commands::overlay_text,
            commands::ocr_languages,
            commands::annotations_copy,
            commands::annotations_paste,
            commands::editor_open,
            commands::editor_fill,
            commands::editor_info,
            commands::editor_image,
            commands::editor_output,
            commands::editor_words,
            commands::editor_sensitive,
            commands::editor_capture,
            commands::editor_added,
            commands::editor_project,
            commands::editor_feedback,
            commands::editor_feedback_state,
            commands::editor_feedback_mark,
            commands::editor_feedback_image,
            commands::agents_waiting,
            commands::retouch_info,
            commands::retouch_estimate,
            commands::retouch_output,
            commands::selection_capture,
            commands::record_start,
            commands::project_probe,
            commands::project_start,
            commands::project_control,
            commands::project_prompter,
            commands::project_draw,
            commands::project_drawing,
            commands::project_paste,
            commands::project_list,
            commands::project_open,
            commands::project_document,
            commands::project_player,
            commands::record_screen,
            commands::record_do,
            commands::record_state,
            commands::record_microphones,
            commands::record_meter,
            commands::record_level,
            commands::record_recover,
            commands::overlay_windows,
            commands::screen_capture,
            commands::overlay_mode,
            commands::scroll_start,
            commands::scroll_do,
            commands::scroll_state,
            commands::scroll_preview,
            commands::overlay_shot,
            commands::cursor_nudge,
            commands::capture_mode,
            commands::timer_cancel,
            commands::windows_list,
            commands::window_image,
            commands::window_capture,
            commands::overlay_ready,
            commands::overlay_dismiss,
            commands::overlay_hide,
            commands::glass_backdrop,
            commands::pin_open,
            commands::pin_image,
            commands::pin_ready,
            commands::pin_zoom,
            commands::pin_resize,
            commands::pin_move,
            commands::pin_do,
            commands::history_open,
            commands::history_list,
            commands::history_search,
            commands::history_do,
            commands::history_clear,
            commands::library_open,
            commands::library_list,
            commands::library_do,
            commands::library_image,
            commands::thumbs_state,
            commands::thumb_image,
            commands::thumb_do,
            commands::thumb_hover,
            commands::thumb_drag,
            commands::settings_get,
            commands::settings_set,
            commands::shortcuts_get,
            commands::shortcut_set,
            commands::editor_key_set,
            commands::shortcuts_suspend,
            commands::autostart_get,
            commands::autostart_set,
            commands::agents_set,
            commands::path_get,
            commands::path_set,
            clients::agent_clients,
            clients::agent_connect,
            commands::keyboard_settings_open,
            commands::welcome_done,
            commands::name_preview,
            commands::folder_info,
            commands::folder_pick,
            commands::style_source,
            commands::style_result,
            commands::wallpaper_image,
            commands::wallpaper_stamp,
        ])
        .setup(|app| {
            app.manage(settings::load(app.handle()));
            let icon = app.default_window_icon().expect("bundled icon").clone();
            TrayIconBuilder::with_id(TRAY)
                .icon(icon)
                .tooltip("KeenShot")
                .on_tray_icon_event(|tray, event| {
                    let TrayIconEvent::Click {
                        button,
                        button_state: MouseButtonState::Up,
                        position,
                        ..
                    } = event
                    else {
                        return;
                    };
                    let app = tray.app_handle();
                    let click = match button {
                        MouseButton::Left => settings::get(app).tray_click,
                        MouseButton::Right => TrayClick::Menu,
                        _ => TrayClick::Nothing,
                    };
                    match click {
                        TrayClick::Area => {
                            report("show overlays", surfaces::show_overlays(app, Start::Area))
                        }
                        TrayClick::Editor => {
                            report("show overlays", surfaces::show_overlays(app, Start::Editor))
                        }
                        TrayClick::Menu => {
                            // Windows deadlocks when a window is created from an event handler: build it on another thread.
                            let app = tray.app_handle().clone();
                            thread::spawn(move || {
                                report(
                                    "open menu",
                                    surfaces::open_menu(
                                        &app,
                                        position,
                                        &modes::tray_route(&app),
                                        surfaces::tray_menu_height(),
                                    ),
                                )
                            });
                        }
                        TrayClick::Nothing => {}
                    }
                })
                .build(app)?
                .set_visible(settings::get(app.handle()).tray_icon)?;
            // Not fatal: a missing overlay is made again at the next change of screens, and KeenShot stays in the tray.
            report("overlays", surfaces::sync_overlays(app.handle()));
            thumbs::init(app.handle())?;
            if let Some(thumbs) = app.get_webview_window("thumbs") {
                if let Err(error) = surfaces::watch_screens(app.handle(), &thumbs) {
                    eprintln!("watch screens: {error}");
                }
            }
            history::init(app.handle());
            feedback::prune(app.handle());
            agent::clean(app.handle());
            pipe::start(app.handle());
            record::init(app.handle());
            let args: Vec<String> = std::env::args().collect();
            if bridge::packaged() {
                // The Store package declares its links and its start at sign-in in its manifest, the Store updates
                // it, and it makes no network request. Its startup task is off until asked for: a user who comes
                // from the `.exe` with the start at sign-in on, which its uninstaller removed, gets it back. Windows
                // keeps it off once turned off in Task Manager. On a thread: the call waits for Windows.
                if settings::get(app.handle()).autostart {
                    thread::spawn(|| {
                        if let Err(error) = shell::set_autostart(true) {
                            eprintln!("autostart: {error}");
                        }
                    });
                }
            } else {
                if let Err(error) = shell::register_links() {
                    eprintln!("register links: {error}");
                }
                // The installer of an update uninstalls the previous version first, which removes the start at
                // sign-in: write it again, for this executable. A value left by a version without the setting
                // counts as on. Not from a debug build, which would point Windows at itself.
                #[cfg(not(debug_assertions))]
                {
                    if !settings::get(app.handle()).autostart && shell::autostart_listed() {
                        if let Err(error) =
                            settings::update(app.handle(), |settings| settings.autostart = true)
                        {
                            eprintln!("autostart: {error}");
                        }
                    }
                    if settings::get(app.handle()).autostart {
                        if let Err(error) = shell::set_autostart(true) {
                            eprintln!("autostart: {error}");
                        }
                    }
                }
                // Only a thread that sleeps ten seconds before its first check.
                updates::start(app.handle());
            }
            let cwd = std::env::current_dir().unwrap_or_default();
            open_args(app.handle(), &args, &cwd, true);
            shortcuts::apply(app.handle());
            if shortcuts::refused_any() {
                surfaces::toast(app.handle(), "shortcutTaken");
            }
            if !settings::get(app.handle()).onboarded {
                report("open welcome", surfaces::open_welcome(app.handle()));
            }

            // Debug builds only: KEENSHOT_DEV_OPEN=preferences,select,wait,fullscreen... opens surfaces and
            // starts capture modes at launch, in that order, so a change can be checked without the tray icon.
            // "overlay" dims the screens for three seconds, then dismisses the selection; "select" leaves it
            // open; "history", "library" and "welcome" (the first launch) open them; "bar" opens the all-in-one bar; "editor" opens a selection for the editor; "clipboard"
            // opens the clipboard's image in the editor; "wait" pauses five seconds; any other name is a
            // capture mode (`modes::Mode`).
            #[cfg(debug_assertions)]
            if let Ok(open) = std::env::var("KEENSHOT_DEV_OPEN") {
                let app = app.handle().clone();
                thread::spawn(move || {
                    let pause = |seconds| thread::sleep(std::time::Duration::from_secs(seconds));
                    pause(2);
                    for name in open.split(',') {
                        match name {
                            "overlay" => {
                                report("show overlays", surfaces::show_overlays(&app, Start::Area));
                                pause(3);
                                report("dismiss overlays", surfaces::dismiss_overlays(&app));
                            }
                            "select" => {
                                report("show overlays", surfaces::show_overlays(&app, Start::Area))
                            }
                            "bar" => report("show bar", surfaces::show_overlays(&app, Start::Bar)),
                            "editor" => report(
                                "show overlays",
                                surfaces::show_overlays(&app, Start::Editor),
                            ),
                            "record" => report(
                                "show overlays",
                                surfaces::show_overlays(&app, Start::Record),
                            ),
                            "recordscreen" => record::toggle_screen(&app),
                            "scroll" => report(
                                "show overlays",
                                surfaces::show_overlays(&app, Start::Scroll),
                            ),
                            "done" => scroll::act(scroll::Order::Done),
                            "stop" => record::act(&app, record::Action::Stop),
                            "clipboard" => {
                                if let Err(error) = editor::open_clipboard(&app) {
                                    eprintln!("clipboard: {error}");
                                }
                            }
                            "preferences" => report(
                                "open preferences",
                                surfaces::open_preferences_on(&app, None),
                            ),
                            "welcome" => report("open welcome", surfaces::open_welcome(&app)),
                            "history" => report("open history", surfaces::open_history(&app)),
                            "library" => report("open library", surfaces::open_library(&app)),
                            "menu" => {
                                let cursor = app.cursor_position().unwrap_or_default();
                                let route = modes::tray_route(&app);
                                report(
                                    "open menu",
                                    surfaces::open_menu(
                                        &app,
                                        cursor,
                                        &route,
                                        surfaces::tray_menu_height(),
                                    ),
                                );
                            }
                            "wait" => pause(5),
                            _ => {
                                match serde_json::from_value(serde_json::Value::String(name.into()))
                                {
                                    Ok(mode) => {
                                        modes::spawn(&app, mode, false, modes::Then::Settings)
                                    }
                                    Err(_) => eprintln!("KEENSHOT_DEV_OPEN: unknown {name}"),
                                }
                            }
                        }
                    }
                });
            }
            Ok(())
        })
        .build(context)
        .expect("failed to start KeenShot")
        .run(|app, event| match event {
            // KeenShot lives in the tray: closing the last visible window must not end it.
            RunEvent::ExitRequested {
                api, code: None, ..
            } => api.prevent_exit(),
            RunEvent::Exit => {
                modes::release_icons();
                agent::clean(app);
            }
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_video_run_id_is_only_a_number() {
        assert_eq!(super::parse_run_id(&u128::MAX.to_string()), Some(u128::MAX));
        for invalid in ["", "..", "12/34", "0.dev", "-1"] {
            assert_eq!(super::parse_run_id(invalid), None);
        }
    }

    #[test]
    fn review_preview_is_not_shared_with_unrelated_windows() {
        let folder = std::env::temp_dir();
        let path = folder.join("example.png");
        let allowed = |label: &str| super::preview_allowed(label, &path, || Ok(folder.clone()));
        assert!(allowed("library"));
        assert!(!allowed("menu"));
    }

    #[test]
    fn the_store_package_names_its_data_folder_by_its_real_path() {
        use std::path::{Path, PathBuf};
        let private = PathBuf::from(r"C:\L\Packages\K_x\LocalCache\Roaming\app.keenshot");
        let roaming = PathBuf::from(r"C:\R\app.keenshot");
        let choose = |there: &[&Path]| {
            super::packaged_data(private.clone(), roaming.clone(), |path| {
                there.contains(&path)
            })
        };
        // A new Store user: the private copy, created by its real path.
        assert_eq!(choose(&[]), private);
        // A user coming from the `.exe`: its real folder, shared with it.
        assert_eq!(choose(&[&roaming]), roaming);
        // The private copy, once there, wins: the choice does not change from one launch to the next.
        assert_eq!(choose(&[&private]), private);
        assert_eq!(choose(&[&private, &roaming]), private);
    }

    /// "Save as" over the recording itself, or over another name of it, once emptied it and every copy kept.
    #[test]
    fn a_file_copied_again_onto_itself_keeps_its_content() {
        let folder = std::env::temp_dir().join(format!("keenshot-copy-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (file, link) = (folder.join("a.mp4"), folder.join("b.mp4"));
        std::fs::write(&file, "recording").unwrap();
        std::fs::hard_link(&file, &link).unwrap();
        super::copy_again(&file, &file).unwrap();
        super::copy_again(&file, &link).unwrap();
        // Whatever Windows' own copy answers, outside the Store package.
        let _ = super::copy_whole(&file, &file);
        let _ = super::copy_whole(&file, &link);
        assert_eq!(std::fs::read(&file).unwrap(), b"recording");
        assert_eq!(std::fs::read(&link).unwrap(), b"recording");
        // A copy that fails leaves the target as it was, and no `.part` file.
        assert!(super::copy_again(&folder.join("none.mp4"), &link).is_err());
        assert_eq!(std::fs::read(&link).unwrap(), b"recording");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The quoted names of `text` between `start` and the next `]`.
    fn names(text: &str, start: &str, quoted: bool) -> Vec<String> {
        let list = text.split_once(start).expect(start).1;
        let list = list.split_once(']').expect("]").0;
        list.split(',')
            .map(|item| item.trim())
            .filter(|item| !item.is_empty())
            .map(|item| match quoted {
                true => item.trim_matches('"').to_string(),
                false => item.rsplit("::").next().unwrap_or(item).to_string(),
            })
            .collect()
    }

    /// A command registered without its permission in `build.rs` would be refused to every window.
    #[test]
    fn every_command_is_declared_to_tauri() {
        let mut handled = names(include_str!("main.rs"), "generate_handler![", false);
        let mut declared = names(include_str!("../build.rs"), "= &[", true);
        handled.sort();
        declared.sort();
        assert_eq!(handled, declared);
    }

    /// A command the page names (`src/commands.ts`) and the core does not have fails only once a user reaches it:
    /// the entries of `Commands`, and the commands sent with raw bytes.
    #[test]
    fn the_page_and_the_core_name_the_same_commands() {
        let page = include_str!("../../src/commands.ts");
        let typed = page.split_once("\ntype Commands = {").expect("Commands").1;
        let typed = typed.split_once("\n};").expect("};").0;
        let name = |text: &str| {
            let name = text.split(['"', ':']).next()?;
            let plain =
                !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_');
            plain.then(|| name.to_string())
        };
        let named: Vec<String> = typed
            .lines()
            .filter(|line| line.contains(": ("))
            .filter_map(|line| name(line.strip_prefix("  ")?))
            .chain(
                page.lines()
                    .filter_map(|line| name(line.split_once("invoke<")?.1.split_once(">(\"")?.1)),
            )
            .collect();
        let handled = names(include_str!("main.rs"), "generate_handler![", false);
        let missing = |from: &[String], of: &[String]| -> Vec<String> {
            of.iter()
                .filter(|name| !from.contains(name))
                .cloned()
                .collect()
        };
        assert_eq!(
            (missing(&handled, &named), missing(&named, &handled)),
            (Vec::new(), Vec::new()),
            "named by the page only, then by the core only"
        );
    }
}
