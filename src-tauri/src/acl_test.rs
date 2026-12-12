//! The proof that a window reaches only the commands its capability grants (`build.rs`, `capabilities/`): the real
//! capabilities of the app, a window they name and one they do not, the same command sent from both.

use tauri::test::{get_ipc_response, mock_builder, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{WebviewUrl, WebviewWindowBuilder};

/// A window label some capability other than `default.json` names, and a command of the app it grants: read from
/// the files, so the test holds whatever the surfaces become.
fn granted_window_and_command() -> (String, String) {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    for entry in std::fs::read_dir(folder).unwrap() {
        let capability: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap()).unwrap();
        let window = capability["windows"][0].as_str().unwrap();
        let command = capability["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|permission| permission.as_str()?.strip_prefix("allow-"));
        // `drag.json` and `window-buttons.json` grant window basics only.
        if let (false, Some(command)) = (window == "*", command) {
            return (window.replace('*', "1"), command.replace('-', "_"));
        }
    }
    panic!("no window capability");
}

type Window = tauri::WebviewWindow<tauri::test::MockRuntime>;

fn invoke(window: &Window, command: &str) -> bool {
    get_ipc_response(
        window,
        InvokeRequest {
            cmd: command.into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            // The address of the app's own pages on Windows (`surfaces::own_page`).
            url: "http://tauri.localhost".parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(serde_json::json!({})),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
    .inspect_err(|error| eprintln!("{command}: {error}"))
    .is_ok()
}

#[test]
fn a_command_is_refused_to_a_window_without_its_permission() {
    let (label, command) = granted_window_and_command();
    // The handler answers any command it is given: only the access check can refuse.
    let app = mock_builder()
        .invoke_handler(|invoke| {
            invoke.resolver.resolve("done");
            true
        })
        .build(tauri::generate_context!())
        .unwrap();
    let granted = WebviewWindowBuilder::new(&app, &label, WebviewUrl::default())
        .build()
        .unwrap();
    let stranger = WebviewWindowBuilder::new(&app, "stranger", WebviewUrl::default())
        .build()
        .unwrap();
    assert!(invoke(&granted, &command), "{label} may send {command}");
    assert!(
        !invoke(&stranger, &command),
        "another window may not send {command}"
    );
    // What `default.json` grants every window still works from the stranger.
    assert!(invoke(&stranger, "settings_get"));
}
