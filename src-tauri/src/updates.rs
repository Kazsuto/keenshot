//! The only request KeenShot sends over the network: while the setting allows it, once a day, it asks
//! GitHub for the latest published release and says when it is newer than the version running.
//! It goes through the `curl.exe` that ships with Windows, so no HTTP stack is built in.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use tauri::AppHandle;

use crate::{settings, surfaces};

const LATEST: &str = "https://api.github.com/repos/Kazsuto/keenshot/releases/latest";
/// Where the "new version" message leads.
pub const PAGE: &str = "https://github.com/Kazsuto/keenshot/releases/latest";

/// The version a message already announced, so the daily check says it once.
static TOLD: Mutex<Option<String>> = Mutex::new(None);

/// Checks a minute after launch, then every day, each time only if the setting is on.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(60));
        if settings::get(&app).updates {
            check(&app, false);
        }
        std::thread::sleep(Duration::from_secs(24 * 60 * 60 - 60));
    });
}

/// Asks for the latest release. `asked` (the "Check now" button): every outcome gets a message;
/// otherwise only a new version does, once.
pub fn check(app: &AppHandle, asked: bool) {
    let current = app.package_info().version.to_string();
    match latest() {
        Ok(Some(tag)) if newer(&tag, &current) => {
            let mut told = TOLD.lock().unwrap();
            if asked || told.as_deref() != Some(tag.as_str()) {
                *told = Some(tag);
                surfaces::toast(app, "update");
            }
        }
        Ok(_) if asked => surfaces::toast(app, "upToDate"),
        Ok(_) => {}
        Err(error) => {
            eprintln!("update check: {error}");
            if asked {
                surfaces::toast(app, "updateFailed");
            }
        }
    }
}

/// The tag of the latest release, `None` while none is published.
fn latest() -> Result<Option<String>, String> {
    let root = std::env::var_os("SystemRoot").ok_or("no SystemRoot")?;
    // CREATE_NO_WINDOW: no console flashes on the screen.
    let output = Command::new(PathBuf::from(root).join(r"System32\curl.exe"))
        .args(["--silent", "--max-time", "20", "--write-out", "\n%{http_code}", "--user-agent", "KeenShot"])
        .args(["--header", "Accept: application/vnd.github+json", LATEST])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|error| format!("curl: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, status) = text.rsplit_once('\n').ok_or("no answer")?;
    match status {
        "200" => {
            let release: serde_json::Value = serde_json::from_str(body).map_err(|error| error.to_string())?;
            Ok(release["tag_name"].as_str().map(str::to_owned))
        }
        "404" => Ok(None),
        other => Err(format!("HTTP {other}")),
    }
}

/// Whether the release `tag` (`v1.2.0`) is a later version than `current` (`1.1.3`).
fn newer(tag: &str, current: &str) -> bool {
    let parts = |version: &str| -> Vec<u64> {
        let version = version.trim_start_matches(['v', 'V']);
        let version = version.split(['-', '+']).next().unwrap_or_default();
        version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
    };
    parts(tag) > parts(current)
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn compares_versions_by_number() {
        assert!(newer("v0.2.0", "0.1.0"));
        assert!(newer("1.10.0", "1.9.3"));
        assert!(newer("v1.0.0", "0.9.9"));
        assert!(!newer("v0.1.0", "0.1.0"));
        assert!(!newer("v0.1.0-beta", "0.1.0"));
        assert!(!newer("0.0.9", "0.1.0"));
    }
}
