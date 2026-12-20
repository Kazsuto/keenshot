//! The only request KeenShot sends over the network: while the setting allows it, ten seconds after launch and
//! then every day, it asks keenshot.app for the latest published release, and GitHub directly when the site does not
//! give one. The site counts the check by the version the request names. When it is newer than the version running, a
//! card by the clock says so once per launch (`Update.tsx`); until KeenShot is updated, the tray icon wears a dot,
//! the tray menu starts with the download and the preferences show it. The download itself is the browser's.
//! It goes through the `curl.exe` that ships with Windows, so no HTTP stack is built in.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::image::Image;
use tauri::{AppHandle, Emitter};

use crate::{settings, surfaces};

const LATEST: &str = "https://api.github.com/repos/Kazsuto/keenshot/releases/latest";
/// The same release, trimmed to what `release` reads, from the website, which counts each check by version.
const SITE: &str = "https://keenshot.app/api/latest";
/// Where the download leads when the release has no installer.
const PAGE: &str = "https://github.com/Kazsuto/keenshot/releases/latest";
/// Where the installers of the releases are.
const DOWNLOADS: &str = "https://github.com/Kazsuto/keenshot/releases/download/";

/// A version newer than the one running: its number (`0.2.0`), the first lines of its release notes in English
/// and in French (empty when the release has none), and the address of its installer. The card picks the notes
/// in the language it shows its labels in, so that both follow a change of language together.
#[derive(Clone, Serialize)]
pub struct Update {
    pub version: String,
    pub notes: Vec<String>,
    french: Vec<String>,
    #[serde(skip)]
    installer: Option<String>,
}

/// What the preferences show: the version running and the newer one, if any; `store` when the Microsoft Store
/// updates this copy, which then offers no update and no PATH option. The preferences ask for this state anyway:
/// `store` rides with it rather than in a command of its own.
#[derive(Serialize)]
pub struct State {
    current: String,
    available: Option<Update>,
    store: bool,
}

/// The newer version found since launch.
static AVAILABLE: Mutex<Option<Update>> = Mutex::new(None);

/// Checks ten seconds after launch, then every day, each time only if the setting is on.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(10));
        if settings::get(&app).updates {
            if let Err(error) = check(&app, false) {
                eprintln!("update check: {error}");
            }
        }
        std::thread::sleep(Duration::from_secs(24 * 60 * 60 - 10));
    });
}

/// Asks for the latest release and keeps it when it is newer. The first time a version is found, the tray icon
/// and the preferences show it, and the card announces it unless the preferences `asked`.
pub fn check(app: &AppHandle, asked: bool) -> Result<State, String> {
    if let Some(update) = latest(app)?.filter(|update| newer(&update.version, &current(app))) {
        let mut available = AVAILABLE.lock().unwrap();
        let first = available
            .as_ref()
            .is_none_or(|known| known.version != update.version);
        *available = Some(update.clone());
        drop(available);
        if first {
            badge(app);
            let _ = app.emit("updates:changed", ());
            if !asked {
                // The card's height counts the lines of the notes it will most likely show.
                let french = settings::get(app).french() && !update.french.is_empty();
                if let Err(error) = surfaces::open_update(
                    app,
                    if french {
                        &update.french
                    } else {
                        &update.notes
                    },
                ) {
                    eprintln!("update card: {error}");
                }
            }
        }
    }
    Ok(state(app))
}

pub fn state(app: &AppHandle) -> State {
    State {
        current: current(app),
        available: available(),
        store: bridge::packaged(),
    }
}

/// The newer version found since launch, if any.
pub fn available() -> Option<Update> {
    AVAILABLE.lock().unwrap().clone()
}

/// Opens the installer of the newer version in the browser, which downloads it; its page when it has none.
pub fn get() -> Result<(), String> {
    let installer = available().and_then(|update| update.installer);
    crate::shell::open(Path::new(installer.as_deref().unwrap_or(PAGE)))
}

/// The version running. Debug builds take `KEENSHOT_DEV_VERSION` instead, to see an older one offered the latest.
fn current(app: &AppHandle) -> String {
    #[cfg(debug_assertions)]
    if let Ok(version) = std::env::var("KEENSHOT_DEV_VERSION") {
        return version;
    }
    app.package_info().version.to_string()
}

/// A dot in the top right corner of the tray icon, in the color of notices, cut out of the icon by a clear ring.
fn badge(app: &AppHandle) {
    let (Some(tray), Some(icon)) = (app.tray_by_id(crate::TRAY), app.default_window_icon()) else {
        return;
    };
    let (width, height) = (icon.width(), icon.height());
    let mut rgba = icon.rgba().to_vec();
    let radius = width as f64 * 0.21;
    let ring = radius + width as f64 * 0.07;
    let (center_x, center_y) = (width as f64 - ring, ring);
    for y in 0..height {
        for x in 0..width {
            let distance = (x as f64 + 0.5 - center_x).hypot(y as f64 + 0.5 - center_y);
            let pixel = ((y * width + x) * 4) as usize;
            if distance <= radius {
                rgba[pixel..pixel + 4].copy_from_slice(&[0xff, 0xb0, 0x20, 0xff]);
            } else if distance <= ring {
                rgba[pixel + 3] = 0;
            }
        }
    }
    if let Err(error) = tray.set_icon(Some(Image::new_owned(rgba, width, height))) {
        eprintln!("tray badge: {error}");
    }
}

/// The most a release's answer may weigh: its notes and a few assets take tens of kilobytes.
const MOST: usize = 1 << 20;

/// The latest release, `None` while none is published. The site first, named with the version running so that it
/// counts the check; a debug build says `dev`, which the site never counts. GitHub when the site gives no release.
fn latest(app: &AppHandle) -> Result<Option<Update>, String> {
    // The Microsoft Store updates its package, and the package makes no network request.
    if bridge::packaged() {
        return Err("the Microsoft Store updates this version".into());
    }
    let agent = if cfg!(debug_assertions) {
        "KeenShot/dev".to_owned()
    } else {
        format!("KeenShot/{}", app.package_info().version)
    };
    fetch_release(&agent, ask)
}

fn fetch_release(
    agent: &str,
    mut request: impl FnMut(&str, &str, u32) -> Result<(String, String), String>,
) -> Result<Option<Update>, String> {
    // Ten seconds at most, so that the fallback comes soon.
    let answer = request(SITE, agent, 10);
    match readable(&answer) {
        Some(json) => return Ok(release(&json)),
        None => eprintln!(
            "update check: keenshot.app {}, asking GitHub",
            answer.map_or_else(|error| error, |(status, _)| format!("answered {status}"))
        ),
    }
    let (status, body) = request(LATEST, "KeenShot", 20)?;
    match status.as_str() {
        "200" => Ok(release(&serde_json::from_str(&body).map_err(crate::text)?)),
        "404" => Ok(None),
        other => Err(format!("HTTP {other}")),
    }
}

/// The site's answer when it is a 200 holding a release. Anything else sends the check to GitHub: an error, a
/// timeout, a 502, a page instead of JSON, and a 404 too, which the site's static pages give when the route is
/// missing (only GitHub can say that no release is published).
fn readable(answer: &Result<(String, String), String>) -> Option<serde_json::Value> {
    let Ok((status, body)) = answer else {
        return None;
    };
    let json: serde_json::Value = serde_json::from_str(body)
        .ok()
        .filter(|_| status == "200")?;
    json["tag_name"].is_string().then_some(json)
}

/// Asks `url` for at most `seconds`, as `agent`: the HTTP status (`000` when nothing answered) and the body.
fn ask(url: &str, agent: &str, seconds: u32) -> Result<(String, String), String> {
    let root = std::env::var_os("SystemRoot").ok_or("no SystemRoot")?;
    // CREATE_NO_WINDOW: no console flashes on the screen.
    let output = Command::new(PathBuf::from(root).join(r"System32\curl.exe"))
        .args([
            // First, or it is ignored: no `.curlrc` of the user's changes the request.
            "-q",
            "--silent",
            // HTTPS only, and no redirect is followed (no `--location`).
            "--proto",
            "=https",
            // A larger answer stops the transfer (mid-way from curl 8.4; earlier ones only read the announced size).
            "--max-filesize",
            &MOST.to_string(),
            "--max-time",
            &seconds.to_string(),
            "--write-out",
            "\n%{http_code}",
            "--user-agent",
            agent,
        ])
        .args(["--header", "Accept: application/vnd.github+json", url])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|error| format!("curl: {error}"))?;
    if output.stdout.len() > MOST + 4 {
        return Err("the answer is too large for a release".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, status) = text.rsplit_once('\n').ok_or("no answer")?;
    Ok((status.to_owned(), body.to_owned()))
}

/// The update a GitHub release describes: its tag without the `v`, the first three items of its notes, and its
/// installer, the asset ending in `-setup.exe`. The English items start with `- `; the French ones start with `* `
/// inside a `<!-- fr … -->` comment, which the release page does not show (`pnpm release-notes` on the website).
fn release(release: &serde_json::Value) -> Option<Update> {
    let version = release["tag_name"]
        .as_str()?
        .trim_start_matches(['v', 'V'])
        .to_owned();
    // The version goes into window routes: digits and dots only.
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let body = release["body"].as_str().unwrap_or_default();
    let (english, french) = body.split_once("<!-- fr").unwrap_or((body, ""));
    let french = french.split_once("-->").map_or(french, |(block, _)| block);
    let items = |text: &str, bullet: &str| -> Vec<String> {
        text.lines()
            .filter_map(|line| line.trim().strip_prefix(bullet))
            .map(|note| note.replace('`', ""))
            .take(3)
            .collect()
    };
    let (notes, french) = (items(english, "- "), items(french, "* "));
    let assets = release["assets"].as_array().into_iter().flatten();
    let installer = assets
        .filter(|asset| {
            asset["name"]
                .as_str()
                .is_some_and(|name| name.ends_with("-setup.exe"))
        })
        .find_map(|asset| asset["browser_download_url"].as_str().map(str::to_owned))
        // Only an installer of this project's releases goes to File Explorer, whatever the answer says: checked as the
        // browser will read it, `..` and `%2e%2e` segments resolved.
        .and_then(|url| tauri::Url::parse(&url).ok())
        .map(String::from)
        .filter(|url| url.starts_with(DOWNLOADS) && crate::shell::plain_url(url));
    Some(Update {
        version,
        notes,
        french,
        installer,
    })
}

/// Whether the release `tag` (`v1.2.0`) is a later version than `current` (`1.1.3`). Each must be three
/// numbers: `v0.2.1.0` is no version at all, so never a later one.
fn newer(tag: &str, current: &str) -> bool {
    let parts = |version: &str| -> Option<[u64; 3]> {
        let version = version.trim_start_matches(['v', 'V']);
        let version = version.split(['-', '+']).next()?;
        let mut parts = version.split('.').map(|part| part.parse::<u64>().ok());
        let three = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(three)
    };
    matches!((parts(tag), parts(current)), (Some(tag), Some(current)) if tag > current)
}

#[cfg(test)]
mod tests {
    use super::{fetch_release, newer, release};

    #[test]
    fn asks_github_unless_the_site_gives_a_release() {
        let answer = |status: &str, body: &str| -> Result<(String, String), String> {
            Ok((status.to_owned(), body.to_owned()))
        };
        let site = r#"{"tag_name":"v0.4.0","body":"- One.","assets":[]}"#;
        let check = |response: Result<(String, String), String>, fallback: bool| {
            let mut urls = Vec::new();
            let update = fetch_release("KeenShot/dev", |url, _, _| {
                urls.push(url.to_owned());
                match url {
                    "https://keenshot.app/api/latest" => response.clone(),
                    "https://api.github.com/repos/Kazsuto/keenshot/releases/latest" => {
                        answer("200", r#"{"tag_name":"v0.5.0"}"#)
                    }
                    _ => panic!("unexpected URL {url}"),
                }
            })
            .unwrap()
            .unwrap();
            if fallback {
                assert_eq!(urls, [super::SITE, super::LATEST]);
                assert_eq!(update.version, "0.5.0");
            } else {
                assert_eq!(urls, [super::SITE]);
                assert_eq!(update.version, "0.4.0");
            }
        };
        check(answer("200", site), false);
        for (status, body) in [
            // The static 404 page when the route is missing, and a 404 even in JSON: only GitHub says "no release".
            (
                "404",
                "<!doctype html><html><title>Not found</title></html>",
            ),
            ("404", site),
            ("502", ""),
            ("500", site),
            ("200", "<!doctype html><html></html>"),
            ("200", ""),
            ("200", "{}"),
            ("200", r#"{"message":"Not Found"}"#),
            ("200", "[]"),
            // Nothing answered: unreachable host, timeout.
            ("000", ""),
        ] {
            check(answer(status, body), true);
        }
        check(Err("curl: not found".into()), true);
    }

    #[test]
    fn compares_versions_by_number() {
        assert!(newer("v0.2.0", "0.1.0"));
        assert!(newer("1.10.0", "1.9.3"));
        assert!(newer("v1.0.0", "0.9.9"));
        assert!(!newer("v0.1.0", "0.1.0"));
        assert!(!newer("v0.1.0-beta", "0.1.0"));
        assert!(!newer("0.0.9", "0.1.0"));
        // Four numbers, or fewer than three, make no version.
        assert!(!newer("v0.2.1.0", "0.2.1"));
        assert!(!newer("v0.3", "0.2.1"));
        assert!(!newer("v1..0", "0.2.1"));
    }

    #[test]
    fn reads_a_release() {
        let json = serde_json::json!({
            "tag_name": "v0.2.0",
            "body": "## Added\n\n- Text capture (OCR).\n- Copy the `path`.\n\n## Improved\n\n- One.\n- Two.",
            "assets": [
                { "name": "notes.txt", "browser_download_url": "https://example.com/notes.txt" },
                { "name": "KeenShot_0.2.0_x64-setup.exe", "browser_download_url": "https://github.com/Kazsuto/keenshot/releases/download/v0.2.0/KeenShot_0.2.0_x64-setup.exe" },
            ],
        });
        let update = release(&json).unwrap();
        assert_eq!(update.version, "0.2.0");
        for tag in ["v0.3.0&page=x", "v1.0.0-beta", "v", ""] {
            assert!(
                release(&serde_json::json!({ "tag_name": tag })).is_none(),
                "{tag}"
            );
        }
        assert_eq!(
            update.notes,
            ["Text capture (OCR).", "Copy the path.", "One."]
        );
        assert!(
            update.french.is_empty(),
            "a release without a French block, as 0.2.0"
        );
        assert_eq!(update.installer.as_deref(), Some("https://github.com/Kazsuto/keenshot/releases/download/v0.2.0/KeenShot_0.2.0_x64-setup.exe"));
        // An installer anywhere else, or that File Explorer would read as switches, is not offered: the page is.
        for url in [
            r"\\host\share\KeenShot-setup.exe",
            "https://example.com/KeenShot-setup.exe",
            "https://github.com/Kazsuto/keenshot/releases/download/v1/a,/root,C:\\-setup.exe",
            "https://github.com/Kazsuto/keenshot/releases/download/../../../x/y/releases/download/v1/a-setup.exe",
            "https://github.com/Kazsuto/keenshot/releases/download/%2e%2e/%2E%2E/%2e%2e/x/y/releases/download/v1/a-setup.exe",
        ] {
            let json = serde_json::json!({ "tag_name": "v0.2.0", "assets": [{ "name": "a-setup.exe", "browser_download_url": url }] });
            assert_eq!(release(&json).unwrap().installer, None, "{url}");
        }
        assert!(
            release(&serde_json::json!({})).is_none(),
            "no tag, no update"
        );
    }

    /// The body `pnpm release-notes` writes on the website, with the CRLF GitHub may return.
    #[test]
    fn reads_the_french_notes() {
        let body = "## Added\r\n\r\n- Text capture.\r\n- Copy the path.\r\n- Record the screen.\r\n\r\n## Improved\r\n\r\n- One.\r\n\r\n## Install\r\n\r\nDownload it.\r\n\r\n<!-- fr\r\n* Capture de texte.\r\n* Copier le chemin.\r\n* Enregistrer l\u{2019}écran.\r\n* Un.\r\n-->\r\n";
        let update = release(&serde_json::json!({ "tag_name": "v0.3.0", "body": body })).unwrap();
        assert_eq!(
            update.notes,
            ["Text capture.", "Copy the path.", "Record the screen."]
        );
        assert_eq!(
            update.french,
            [
                "Capture de texte.",
                "Copier le chemin.",
                "Enregistrer l\u{2019}écran."
            ]
        );

        let short =
            "## Fixed\n\n- One fix.\n- Another.\n\n<!-- fr\n* Une correction.\n* Une autre.\n-->\n";
        let update = release(&serde_json::json!({ "tag_name": "v0.3.1", "body": short })).unwrap();
        assert_eq!(
            update.notes,
            ["One fix.", "Another."],
            "no French item among the English ones"
        );
        assert_eq!(update.french, ["Une correction.", "Une autre."]);
    }
}
