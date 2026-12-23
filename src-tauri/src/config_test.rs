//! The security of `tauri.conf.json` and `capabilities/`, checked on every `cargo test`: a change that widens what a
//! page may do fails here, and must be argued for by changing this file too (`.agents/rules/tauri.md`).

use std::path::Path;

use serde_json::Value;

/// All a capability for every window (`"windows": ["*"]`) may grant: the window basics, and the settings every page
/// renders with (`followSettings` in `main.tsx`).
const FOR_EVERY_WINDOW: &[&str] = &[
    "core:event:allow-listen",
    "core:event:allow-unlisten",
    "allow-settings-get",
];

/// Never granted to a page: the whole file system, starting programs, raw SQL.
fn forbidden(permission: &str) -> bool {
    permission == "fs:default"
        || permission.starts_with("fs:allow-") && permission.contains("recursive")
        || permission.starts_with("shell:")
        || permission.starts_with("sql:")
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The problems of the capabilities in `folder`.
fn capability_problems(folder: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let capability = read(&path);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let every = capability["windows"]
            .as_array()
            .is_some_and(|windows| windows.iter().any(|window| window == "*"));
        for permission in capability["permissions"].as_array().into_iter().flatten() {
            // A permission may be an object with a scope: its identifier is what matters here.
            let id = permission
                .as_str()
                .or_else(|| permission["identifier"].as_str())
                .unwrap_or_default();
            if forbidden(id) {
                problems.push(format!("{name}: {id} is never granted"));
            }
            if every && !FOR_EVERY_WINDOW.contains(&id) {
                problems.push(format!("{name}: {id} granted to every window"));
            }
        }
        if capability.get("remote").is_some() {
            problems.push(format!("{name}: a remote page may never call the core"));
        }
    }
    problems
}

/// The problems of a content security policy.
fn csp_problems(csp: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let directives: Vec<(&str, Vec<&str>)> = csp
        .split(';')
        .filter_map(|directive| {
            let mut words = directive.split_whitespace();
            Some((words.next()?, words.collect()))
        })
        .collect();
    let script = directives
        .iter()
        .find(|(name, _)| *name == "script-src")
        .or_else(|| directives.iter().find(|(name, _)| *name == "default-src"));
    match script {
        Some((_, sources)) if sources.contains(&"'unsafe-inline'") => {
            problems.push("script-src allows 'unsafe-inline'".into())
        }
        None => problems.push("no script-src nor default-src".into()),
        _ => {}
    }
    for (name, sources) in &directives {
        for source in sources {
            let host = source
                .split("://")
                .nth(1)
                .map(|rest| rest.split([':', '/']).next().unwrap_or(rest));
            let remote = match host {
                Some(host) => host != "localhost" && !host.ends_with(".localhost"),
                None => matches!(*source, "http:" | "https:" | "ws:" | "wss:"),
            };
            if *source == "'unsafe-eval'" || *source == "*" || source.starts_with("*.") || remote {
                problems.push(format!("{name} allows {source}"));
            }
        }
    }
    problems
}

#[test]
fn capabilities_grant_no_more_than_needed() {
    assert_eq!(
        capability_problems(&root().join("capabilities")),
        Vec::<String>::new()
    );
}

#[test]
fn the_csp_allows_no_remote_or_inline_script() {
    let config = read(&root().join("tauri.conf.json"));
    let security = &config["app"]["security"];
    assert_eq!(
        csp_problems(security["csp"].as_str().unwrap()),
        Vec::<String>::new()
    );
    assert_eq!(
        config["app"]["windows"],
        serde_json::json!([]),
        "windows are made by the core"
    );
    assert!(
        no_static_grants(&security["assetProtocol"]),
        "no static scope: grant a file at runtime"
    );
}

fn no_static_grants(protocol: &Value) -> bool {
    serde_json::from_value::<tauri::utils::config::AssetProtocolConfig>(protocol.clone())
        .is_ok_and(|config| config.scope.allowed_paths().is_empty())
}

#[test]
fn the_checks_catch_what_they_promise() {
    for scope in [
        serde_json::json!(["example.png"]),
        serde_json::json!({"allow": ["example.png"]}),
    ] {
        assert!(
            !no_static_grants(&serde_json::json!({"scope": scope})),
            "{scope}"
        );
    }
    let bad = std::env::temp_dir().join(format!("keenshot-capabilities-{}", std::process::id()));
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(
        bad.join("default.json"),
        r#"{"identifier": "default", "windows": ["*"], "permissions": ["core:default", "allow-folder-pick"]}"#,
    )
    .unwrap();
    std::fs::write(
        bad.join("one.json"),
        r#"{"identifier": "one", "windows": ["main"], "permissions": ["fs:default", "shell:allow-execute", "sql:allow-execute"]}"#,
    )
    .unwrap();
    let problems = capability_problems(&bad);
    assert_eq!(problems.len(), 5);
    assert!(problems.contains(&"default.json: core:default granted to every window".into()));
    std::fs::remove_dir_all(bad).unwrap();

    for csp in [
        "default-src 'self'; script-src 'self' 'unsafe-eval'",
        "default-src 'self' 'unsafe-inline'",
        "script-src 'self' 'unsafe-inline'",
        "default-src 'self'; connect-src https://api.example.com",
        "default-src 'self'; img-src *",
        "default-src 'self'; img-src https:",
    ] {
        assert!(!csp_problems(csp).is_empty(), "{csp}");
    }
    assert!(csp_problems("default-src 'self'; connect-src ipc: http://ipc.localhost").is_empty());
}

#[test]
fn review_window_permissions_are_scoped() {
    let app = tauri::test::mock_builder()
        .build(tauri::generate_context!())
        .unwrap();
    let allowed = |label: &str, plugin: &str, command: &str| {
        let window = tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::default())
            .build()
            .unwrap();
        window
            .resolve_command_scope::<Value>(plugin, command)
            .unwrap()
            .is_some()
    };
    assert!(allowed("editor-1", "window", "destroy"));
    assert!(allowed("editor-2", "window", "is_maximized"));
    assert!(allowed("library", "window", "start_dragging"));
    assert!(allowed("preferences", "window", "internal_toggle_maximize"));
    // The private document has a draggable title bar. Only the Rust
    // document command may destroy it after a close decision.
    assert!(allowed("project-1", "window", "start_dragging"));
    assert!(allowed("project-2", "window", "internal_toggle_maximize"));
    assert!(!allowed("project-3", "window", "destroy"));
    assert!(!allowed("project-4", "window", "close"));
    assert!(allowed("overlay-1", "event", "listen"));
    assert!(!allowed("menu", "window", "destroy"));
    assert!(!allowed("overlay-2", "event", "emit"));
    assert!(!allowed("overlay-3", "tray", "remove_by_id"));
    let mut grants = std::collections::BTreeMap::<String, Vec<String>>::new();
    for file in std::fs::read_dir(root().join("capabilities")).unwrap() {
        let capability = read(&file.unwrap().path());
        for permission in capability["permissions"].as_array().unwrap() {
            let id = permission
                .as_str()
                .or_else(|| permission["identifier"].as_str())
                .unwrap();
            if id.starts_with("core:") {
                for window in capability["windows"].as_array().unwrap() {
                    grants
                        .entry(id.into())
                        .or_default()
                        .push(window.as_str().unwrap().into());
                }
            }
        }
    }
    for windows in grants.values_mut() {
        windows.sort();
    }
    let drag = [
        "editor-*",
        "library",
        "pin-*",
        "preferences",
        "project-*",
        "prompter-*",
        "recbar-*",
        "retouch-*",
        "welcome",
    ];
    assert_eq!(
        serde_json::json!(grants),
        serde_json::json!({
            "core:event:allow-listen": ["*"],
            "core:event:allow-unlisten": ["*"],
            "core:window:allow-close": ["editor-*", "history", "library", "menu", "pin-*", "preferences", "prompter-*", "retouch-*", "toast-*", "update-*", "welcome", "windows-*"],
            "core:window:allow-destroy": ["editor-*"],
            "core:window:allow-is-maximized": ["editor-*"],
            "core:window:allow-start-dragging": drag,
            "core:window:allow-internal-toggle-maximize": drag,
            "core:window:allow-minimize": ["editor-*", "retouch-*"],
            "core:window:allow-toggle-maximize": ["editor-*", "retouch-*"]
        })
    );
}
