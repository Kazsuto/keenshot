//! Link commands, `keenshot://<command>?<name>=<value>&...`, which a script or another tool opens: Windows
//! starts KeenShot with the link (`shell::register_links`), and a second launch hands it to the running one.
//! Each command starts one capability; a switch of the preferences turns them all off. A command that is
//! off, unknown or invalid does nothing and says so. Nothing goes back to the caller. `AUTOMATION.md` lists them.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf, Prefix};
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Url};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;

use crate::capture::{Rect, WHOLE};
use crate::editor;
use crate::modes::{self, Then};
use crate::surfaces::{self, Start};
use crate::{pins, settings, shell, thumbs};

/// The pages of the preferences, as `PAGES` in `Preferences.tsx` names them.
const PAGES: [&str; 10] = [
    "general",
    "shortcuts",
    "after",
    "thumb",
    "captures",
    "recording",
    "editor",
    "files",
    "agents",
    "about",
];

/// A screen, numbered from 1 (the main one), and an area on it (x, y, width, height in physical pixels
/// from its top-left corner). Without a number, the screen under the pointer.
#[derive(Debug, PartialEq, Default)]
struct Place {
    screen: Option<u32>,
    area: Option<(u32, u32, u32, u32)>,
}

#[derive(Debug, PartialEq)]
enum Command {
    Bar(Place),
    Area(Place, Then),
    Previous(Then),
    Fullscreen {
        screen: Option<u32>,
        cursor: Option<bool>,
        then: Then,
    },
    Window(Then),
    Timer {
        place: Place,
        seconds: Option<u8>,
        cursor: Option<bool>,
        then: Then,
    },
    Record(Place),
    /// `start`: at once, on the area given or the whole screen, without the selection; `auto`: scrolling by itself.
    Scrolling {
        place: Place,
        start: bool,
        auto: bool,
        then: Then,
    },
    Pin(Option<PathBuf>),
    Edit(Option<PathBuf>),
    Clipboard,
    Thumbnail(PathBuf),
    History,
    Reopen,
    Icons(Option<bool>),
    Preferences(Option<String>),
}

#[derive(Debug, PartialEq)]
pub(crate) enum Problem {
    Unknown,
    Invalid(String),
}

/// The link among the arguments of a launch, if any.
pub fn find(args: &[String]) -> Option<&String> {
    args.iter().skip(1).find(|arg| {
        arg.get(..9)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("keenshot:"))
    })
}

thread_local! {
    static RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this thread runs a link. Any web page can open one, so a window it opens must not take the
/// keyboard: keys typed for the application in use would reach it (`surfaces::surface`, `open_plain`).
pub fn running() -> bool {
    RUNNING.with(std::cell::Cell::get)
}

/// Runs a link on a thread of its own: windows cannot be built from an event handler. A link that started
/// KeenShot waits for its pages to load first.
// ponytail: a fixed wait, like KEENSHOT_DEV_OPEN's; wait for the overlays' `overlay_ready` if 2 s falls short.
pub fn open(app: &AppHandle, link: &str, at_launch: bool) {
    let (app, link) = (app.clone(), link.to_string());
    thread::spawn(move || {
        RUNNING.with(|running| running.set(true));
        if at_launch {
            thread::sleep(Duration::from_secs(2));
        }
        crate::commands::trace(format_args!("link {link}"));
        if !settings::get(&app).links {
            surfaces::toast(&app, "linksOff");
            return;
        }
        let ran = parse(&link).and_then(|command| run(&app, command));
        match ran {
            Ok(()) => {}
            Err(Problem::Unknown) => {
                eprintln!("link {link}: unknown command");
                surfaces::toast(&app, "linkUnknown");
            }
            Err(Problem::Invalid(why)) => {
                eprintln!("link {link}: {why}");
                surfaces::toast(&app, "linkInvalid");
            }
        }
    });
}

fn invalid(why: impl Into<String>) -> Problem {
    Problem::Invalid(why.into())
}

/// Reads a link into a command, its parameters checked; one this command does not take makes it invalid.
fn parse(link: &str) -> Result<Command, Problem> {
    let url = Url::parse(link).map_err(|error| invalid(error.to_string()))?;
    if url.scheme() != "keenshot" {
        return Err(Problem::Unknown);
    }
    // `keenshot://area` names it as the host, `keenshot:area` as the path; a browser may add a slash.
    let name = match url.host_str().filter(|host| !host.is_empty()) {
        Some(host) if url.path().trim_matches('/').is_empty() => host.to_ascii_lowercase(),
        Some(_) => return Err(Problem::Unknown),
        None => url.path().trim_matches('/').to_ascii_lowercase(),
    };
    let mut params = BTreeMap::new();
    for (key, value) in url.query_pairs() {
        if params.insert(key.to_string(), value.to_string()).is_some() {
            return Err(invalid(format!("{key} given twice")));
        }
    }
    let takes = |allowed: &[&str]| match params.keys().find(|key| !allowed.contains(&key.as_str()))
    {
        Some(key) => Err(invalid(format!("{name} takes no {key}"))),
        None => Ok(()),
    };
    const PLACE: [&str; 5] = ["screen", "x", "y", "width", "height"];
    let command = match name.as_str() {
        "bar" => {
            takes(&PLACE)?;
            Command::Bar(place(&params)?)
        }
        "area" => {
            takes(&[&PLACE[..], &["action"]].concat())?;
            Command::Area(place(&params)?, action(&params)?)
        }
        "previous" => {
            takes(&["action"])?;
            Command::Previous(action(&params)?)
        }
        "fullscreen" => {
            takes(&["screen", "cursor", "action"])?;
            Command::Fullscreen {
                screen: number(&params, "screen", 1, 16)?,
                cursor: switch(&params, "cursor")?,
                then: action(&params)?,
            }
        }
        "window" => {
            takes(&["action"])?;
            Command::Window(action(&params)?)
        }
        "timer" => {
            takes(&[&PLACE[..], &["seconds", "cursor", "action"]].concat())?;
            Command::Timer {
                place: place(&params)?,
                seconds: number(&params, "seconds", 1, 99)?.map(|seconds| seconds as u8),
                cursor: switch(&params, "cursor")?,
                then: action(&params)?,
            }
        }
        "record" => {
            takes(&PLACE)?;
            Command::Record(place(&params)?)
        }
        "scrolling" => {
            takes(&[&PLACE[..], &["start", "autoscroll", "action"]].concat())?;
            let auto = switch(&params, "autoscroll")?.unwrap_or(false);
            // Scrolling by itself starts at once.
            let start = switch(&params, "start")?.unwrap_or(false) || auto;
            Command::Scrolling {
                place: place(&params)?,
                start,
                auto,
                then: action(&params)?,
            }
        }
        "pin" => {
            takes(&["file"])?;
            Command::Pin(file(&params, shell::is_image)?)
        }
        "edit" => {
            takes(&["file"])?;
            Command::Edit(file(&params, |path| {
                shell::is_image(path) || crate::retouch::is_video(path) || editor::is_project(path)
            })?)
        }
        "clipboard" => {
            takes(&[])?;
            Command::Clipboard
        }
        "thumbnail" => {
            takes(&["file"])?;
            let file = file(&params, |path| {
                shell::is_image(path) || crate::retouch::is_video(path)
            })?;
            Command::Thumbnail(file.ok_or_else(|| invalid("thumbnail needs a file"))?)
        }
        "history" => {
            takes(&[])?;
            Command::History
        }
        "reopen" => {
            takes(&[])?;
            Command::Reopen
        }
        "icons" => {
            takes(&["show"])?;
            Command::Icons(switch(&params, "show")?)
        }
        "preferences" => {
            takes(&["page"])?;
            let page = params.get("page").map(|page| page.to_ascii_lowercase());
            if page.as_deref().is_some_and(|page| !PAGES.contains(&page)) {
                return Err(invalid("no such page"));
            }
            Command::Preferences(page)
        }
        _ => return Err(Problem::Unknown),
    };
    Ok(command)
}

fn number(
    params: &BTreeMap<String, String>,
    name: &str,
    low: u32,
    high: u32,
) -> Result<Option<u32>, Problem> {
    let Some(text) = params.get(name) else {
        return Ok(None);
    };
    match text.parse::<u32>() {
        Ok(value) if (low..=high).contains(&value) => Ok(Some(value)),
        _ => Err(invalid(format!(
            "{name} must be a whole number from {low} to {high}"
        ))),
    }
}

fn switch(params: &BTreeMap<String, String>, name: &str) -> Result<Option<bool>, Problem> {
    match params
        .get(name)
        .map(|text| text.to_ascii_lowercase())
        .as_deref()
    {
        None => Ok(None),
        Some("1" | "true" | "yes" | "on") => Ok(Some(true)),
        Some("0" | "false" | "no" | "off") => Ok(Some(false)),
        Some(_) => Err(invalid(format!("{name} must be true or false"))),
    }
}

/// The four sides of the area together, or none: half an area is invalid.
fn place(params: &BTreeMap<String, String>) -> Result<Place, Problem> {
    let screen = number(params, "screen", 1, 16)?;
    let x = number(params, "x", 0, u32::MAX)?;
    let y = number(params, "y", 0, u32::MAX)?;
    let width = number(params, "width", 1, u32::MAX)?;
    let height = number(params, "height", 1, u32::MAX)?;
    let area = match (x, y, width, height) {
        (Some(x), Some(y), Some(width), Some(height)) => Some((x, y, width, height)),
        (None, None, None, None) => None,
        _ => return Err(invalid("an area needs x, y, width and height")),
    };
    Ok(Place { screen, area })
}

fn action(params: &BTreeMap<String, String>) -> Result<Then, Problem> {
    match params
        .get("action")
        .map(|text| text.to_ascii_lowercase())
        .as_deref()
    {
        None => Ok(Then::Settings),
        Some("copy") => Ok(Then::Copy),
        Some("save") => Ok(Then::Save),
        Some("annotate") => Ok(Then::Annotate),
        Some("pin") => Ok(Then::Pin),
        Some("text") => Ok(Then::Text),
        Some(_) => Err(invalid("action must be copy, save, annotate, pin or text")),
    }
}

/// A file that exists, on a drive of this PC, of a kind the command opens (`kind`, from its extension: the editor
/// reads its file whole). Without one, the command asks for it. A link may come from any web
/// page, so a network path (`\\host\share`, WebDAV, a device) is refused before anything touches it: even
/// checking that it exists would reach the host.
fn file(
    params: &BTreeMap<String, String>,
    kind: impl Fn(&Path) -> bool,
) -> Result<Option<PathBuf>, Problem> {
    let Some(path) = params.get("file") else {
        return Ok(None);
    };
    local_file(PathBuf::from(path), kind).map(Some)
}

/// Whether `path` is a whole path on a drive of this PC: not a network share (`\\host\share`, WebDAV), a device,
/// a relative path, or a drive letter mapped to a share. Decided on the text and on the device Windows names for
/// the drive letter, so nothing reaches a host: even checking that a file exists on a share would, and Windows may
/// send the user's identity with it.
// ponytail: a link (junction, symlink) on a local drive to a share still reaches it; resolve it first if that matters.
pub(crate) fn on_this_pc(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    if !path.is_absolute() {
        return false;
    }
    let drive: Vec<u16> = format!("{}:", letter as char)
        .encode_utf16()
        .chain([0])
        .collect();
    let mut target = [0u16; 1024];
    // SAFETY: `drive` is NUL-terminated and outlives the call, which writes into `target` at most its length.
    let length =
        unsafe { QueryDosDeviceW(windows::core::PCWSTR(drive.as_ptr()), Some(&mut target)) }
            as usize;
    // An unknown letter names no device: nothing to reach, and the file will not be found.
    let target = String::from_utf16_lossy(&target[..length.min(target.len())]).to_ascii_lowercase();
    // `\Device\HarddiskVolume3` is local; `\Device\LanmanRedirector\;Z:…\host\share`, `\Device\WebDavRedirector`,
    // `\Device\Mup`, `\Device\RdpDr` and `\??\UNC\host\share` lead to another computer.
    let device = target.split('\\').nth(2).unwrap_or_default();
    !["mup", "rdr", "redirector", "unc"]
        .iter()
        .any(|remote| device.contains(remote))
}

/// `path`, when it is a whole path on a drive of this PC to an existing file of a kind `kind` accepts.
pub(crate) fn local_file(path: PathBuf, kind: impl Fn(&Path) -> bool) -> Result<PathBuf, Problem> {
    if !on_this_pc(&path) {
        return Err(invalid(format!(
            "{} is not a whole path on a drive of this PC",
            path.display()
        )));
    }
    if !kind(&path) {
        return Err(invalid(format!(
            "{} is not a file this command opens",
            path.display()
        )));
    }
    match path.is_file() {
        true => Ok(path),
        false => Err(invalid(format!("no file {}", path.display()))),
    }
}

/// A screen the way the core captures it: the overlay that covers it, its monitor (`HMONITOR`), scale and size.
pub(crate) struct Screen {
    pub(crate) overlay: String,
    pub(crate) monitor: isize,
    pub(crate) scale: f64,
    pub(crate) size: (u32, u32),
}

/// Screen `number` (1 is the main one, then the others in Windows' order), or the one under the pointer.
pub(crate) fn screen(app: &AppHandle, number: Option<u32>) -> Result<Screen, Problem> {
    let failed = |error: tauri::Error| invalid(error.to_string());
    let monitors = app.available_monitors().map_err(failed)?;
    // The overlays were made in this order: `overlay-<index>`.
    let index = match number {
        Some(number) => {
            // The main screen is the one at the origin of the desktop.
            let mut order: Vec<usize> = (0..monitors.len()).collect();
            order.sort_by_key(|&index| {
                *monitors[index].position() != tauri::PhysicalPosition::new(0, 0)
            });
            *order
                .get(number as usize - 1)
                .ok_or_else(|| invalid(format!("no screen {number}")))?
        }
        None => {
            let cursor = app.cursor_position().map_err(failed)?;
            let under = app
                .monitor_from_point(cursor.x, cursor.y)
                .map_err(failed)?
                .ok_or_else(|| invalid("no screen"))?;
            monitors
                .iter()
                .position(|monitor| monitor.position() == under.position())
                .ok_or_else(|| invalid("no screen"))?
        }
    };
    let monitor = &monitors[index];
    let corner = POINT {
        x: monitor.position().x,
        y: monitor.position().y,
    };
    Ok(Screen {
        overlay: format!("overlay-{index}"),
        // SAFETY: takes a POINT by value and returns a handle, never null with MONITOR_DEFAULTTONEAREST.
        monitor: unsafe { MonitorFromPoint(corner, MONITOR_DEFAULTTONEAREST) }.0 as isize,
        scale: monitor.scale_factor(),
        size: (monitor.size().width, monitor.size().height),
    })
}

/// The area as the core captures it (left, top, right, bottom), all of the screen without one. An area
/// that leaves the screen is invalid.
pub(crate) fn rect(screen: &Screen, area: Option<(u32, u32, u32, u32)>) -> Result<Rect, Problem> {
    let Some((x, y, width, height)) = area else {
        return Ok(WHOLE);
    };
    let (right, bottom) = (x.checked_add(width), y.checked_add(height));
    match (right, bottom) {
        (Some(right), Some(bottom)) if right <= screen.size.0 && bottom <= screen.size.1 => {
            Ok((x, y, right, bottom))
        }
        _ => Err(invalid(format!(
            "the area leaves the screen of {} x {}",
            screen.size.0, screen.size.1
        ))),
    }
}

fn run(app: &AppHandle, command: Command) -> Result<(), Problem> {
    crate::commands::trace(format_args!("link {command:?}"));
    let failed = |error: String| -> Result<(), Problem> {
        eprintln!("link: {error}");
        Ok(())
    };
    let window = |error: tauri::Error| failed(error.to_string());
    let settings = settings::get(app);
    // The overlays of a selection: on the screen named, with the area given checked against it.
    let select = |start: Start, place: Place, then: Then| {
        let on = screen(app, place.screen)?;
        rect(&on, place.area)?;
        surfaces::show_overlays_on(app, start, Some(&on.overlay), place.area, then)
            .map(drop)
            .or_else(window)
    };
    // An open selection owns the screens: no countdown or scrolling capture starts over it. The other captures
    // refuse it where they start (`show_overlays_on`, `open_windows`, `modes::shoot`).
    if surfaces::selecting()
        && matches!(
            command,
            Command::Timer { .. } | Command::Scrolling { start: true, .. }
        )
    {
        return failed("a selection is open".into());
    }
    match command {
        Command::Bar(place) => select(Start::Bar, place, Then::Settings),
        Command::Record(place) => select(Start::Record, place, Then::Settings),
        Command::Scrolling {
            place,
            start: true,
            auto,
            then,
        } => {
            let on = screen(app, place.screen)?;
            let rect = match rect(&on, place.area)? {
                WHOLE => (0, 0, on.size.0, on.size.1),
                rect => rect,
            };
            let request = crate::scroll::Request {
                monitor: on.monitor,
                rect,
                scale: on.scale,
                then,
                auto,
            };
            // Without a selection to read it, the window in front names the capture, once it is sure to start: the
            // name is read when the capture is delivered, so a refused start leaves the one in progress its own.
            let source = shell::foreground();
            crate::scroll::start(app, request, Some(on.overlay))
                .map(|()| surfaces::set_source(source))
                .or_else(failed)
        }
        Command::Scrolling { place, then, .. } => select(Start::Scroll, place, then),
        Command::Area(
            Place {
                screen: number,
                area: Some(area),
            },
            then,
        ) => {
            let on = screen(app, number)?;
            let rect = rect(&on, Some(area))?;
            modes::shoot(app, (on.monitor, on.scale), rect, false, false, then).or_else(failed)
        }
        Command::Area(place, then) => select(Start::Area, place, then),
        Command::Previous(then) => modes::previous(app, false, then).or_else(failed),
        Command::Fullscreen {
            screen: number,
            cursor,
            then,
        } => {
            let on = screen(app, number)?;
            modes::shoot(
                app,
                (on.monitor, on.scale),
                WHOLE,
                cursor.unwrap_or(settings.cursor),
                false,
                then,
            )
            .or_else(failed)
        }
        Command::Window(then) => surfaces::open_windows(app, then).or_else(window),
        Command::Timer {
            place,
            seconds,
            cursor,
            then,
        } => {
            // A screen named or an area is checked before the countdown; otherwise the screen under the
            // pointer at its end, as the timer does.
            let fixed = match place.screen.is_some() || place.area.is_some() {
                true => Some(screen(app, place.screen)?),
                false => None,
            };
            let rect = match &fixed {
                Some(on) => rect(on, place.area)?,
                None => WHOLE,
            };
            if !modes::count_down(app, seconds.unwrap_or(settings.timer)) {
                return Ok(());
            }
            let on = match fixed {
                Some(on) => on,
                None => screen(app, None)?,
            };
            modes::shoot(
                app,
                (on.monitor, on.scale),
                rect,
                cursor.unwrap_or(settings.cursor),
                false,
                then,
            )
            .or_else(failed)
        }
        Command::Pin(Some(path)) => {
            pins::open(app, editor::Image::File(path), Default::default()).or_else(failed)
        }
        Command::Pin(None) => pins::open_file_dialog(app).or_else(failed),
        Command::Edit(Some(path)) => editor::open_path(app, path).or_else(failed),
        Command::Edit(None) => editor::open_file_dialog(app).or_else(failed),
        Command::Clipboard => editor::open_clipboard(app).or_else(failed),
        Command::Thumbnail(path) => thumbs::add_file(app, &path).map_err(Problem::Invalid),
        Command::History => surfaces::open_history(app).or_else(window),
        Command::Reopen => thumbs::act(app, thumbs::Action::Reopen, None).or_else(failed),
        Command::Icons(show) => {
            shell::show_icons(show.unwrap_or(!shell::icons_shown()));
            crate::commands::trace(format_args!("icons shown={}", shell::icons_shown()));
            Ok(())
        }
        Command::Preferences(page) => {
            surfaces::open_preferences_on(app, page.as_deref()).or_else(window)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_paths_are_told_apart_without_reaching_them() {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{
            DefineDosDeviceW, DDD_EXACT_MATCH_ON_REMOVE, DDD_RAW_TARGET_PATH, DDD_REMOVE_DEFINITION,
        };
        for path in [
            r"\\host\share\a.png",
            "//host/share/a.png",
            r"\\host@SSL\DavWWWRoot\a.png",
            r"\\?\UNC\host\share\a.png",
            r"\\.\pipe\a",
            "a.png",
            "C:a.png",
        ] {
            assert!(!on_this_pc(Path::new(path)), "{path}");
        }
        assert!(on_this_pc(&std::env::current_exe().unwrap()));
        // A drive letter mapped to a share as `net use` makes it, defined for this test only.
        let free = |letter: &char| {
            let mut target = [0u16; 8];
            // SAFETY: a NUL-terminated name that outlives the call, and a buffer of the length given.
            unsafe { QueryDosDeviceW(&HSTRING::from(format!("{letter}:")), Some(&mut target)) == 0 }
        };
        let letter = ('G'..='Y').rev().find(free).expect("a free drive letter");
        let (drive, target) = (
            HSTRING::from(format!("{letter}:")),
            HSTRING::from(format!(r"\Device\LanmanRedirector\;{letter}:0\host\share")),
        );
        // SAFETY: NUL-terminated strings that outlive the calls.
        unsafe { DefineDosDeviceW(DDD_RAW_TARGET_PATH, &drive, &target) }.unwrap();
        let mapped = on_this_pc(Path::new(&format!(r"{letter}:\a.png")));
        // SAFETY: as above; removes exactly the definition made here.
        unsafe {
            DefineDosDeviceW(
                DDD_RAW_TARGET_PATH | DDD_REMOVE_DEFINITION | DDD_EXACT_MATCH_ON_REMOVE,
                &drive,
                &target,
            )
        }
        .unwrap();
        assert!(!mapped, "{letter}: mapped to a share");
    }

    #[test]
    fn links_read_into_commands_or_say_why_not() {
        let area = Place {
            screen: Some(2),
            area: Some((10, 20, 300, 200)),
        };
        assert_eq!(
            parse("keenshot://area?x=10&y=20&width=300&height=200&screen=2&action=PIN"),
            Ok(Command::Area(area, Then::Pin))
        );
        assert_eq!(
            parse("KEENSHOT:Area/"),
            Ok(Command::Area(Place::default(), Then::Settings))
        );
        assert_eq!(
            parse("keenshot://area?action=text"),
            Ok(Command::Area(Place::default(), Then::Text))
        );
        assert_eq!(
            parse("keenshot://timer?seconds=3&cursor=false"),
            Ok(Command::Timer {
                place: Place::default(),
                seconds: Some(3),
                cursor: Some(false),
                then: Then::Settings
            })
        );
        assert_eq!(
            parse("keenshot://preferences?page=files"),
            Ok(Command::Preferences(Some("files".into())))
        );
        assert_eq!(
            parse("keenshot://icons?show=0"),
            Ok(Command::Icons(Some(false)))
        );
        assert_eq!(
            parse("keenshot://scrolling?autoscroll=true&action=copy"),
            Ok(Command::Scrolling {
                place: Place::default(),
                start: true,
                auto: true,
                then: Then::Copy
            })
        );
        assert_eq!(parse("keenshot://scan"), Err(Problem::Unknown));
        assert_eq!(parse("keenshot://area/more"), Err(Problem::Unknown));
        let refused = [
            "keenshot://area?x=10&y=20",                 // half an area
            "keenshot://area?x=-1&y=0&width=5&height=5", // a negative side
            "keenshot://area?x=0&y=0&width=0&height=5",  // an empty area
            "keenshot://area?action=upload",
            "keenshot://area?x=1&x=2&y=0&width=5&height=5",
            "keenshot://timer?seconds=100",
            "keenshot://fullscreen?cursor=maybe",
            "keenshot://window?screen=1", // a parameter the command does not take
            "keenshot://scrolling?start=soon",
            "keenshot://preferences?page=cloud",
            "keenshot://thumbnail",
            "keenshot://edit?file=C:/no/such/file.png",
        ];
        for link in refused {
            assert!(matches!(parse(link), Err(Problem::Invalid(_))), "{link}");
        }
        // Network, device and relative paths are refused for what they are, before anything looks for them.
        let elsewhere = [
            r"keenshot://edit?file=\\host\share\a.png",
            "keenshot://pin?file=//host/share/a.png",
            r"keenshot://thumbnail?file=\\host@SSL\DavWWWRoot\a.png",
            r"keenshot://edit?file=\\?\UNC\host\share\a.png",
            r"keenshot://edit?file=\\.\pipe\a",
            "keenshot://edit?file=a.png",
            "keenshot://edit?file=C:a.png",
        ];
        for link in elsewhere {
            assert!(
                matches!(parse(link), Err(Problem::Invalid(why)) if why.contains("drive of this PC")),
                "{link}"
            );
        }
        // A file of a kind the command does not open is refused: the editor would read any file whole.
        let program = std::env::current_exe().unwrap();
        assert!(
            matches!(parse(&format!("keenshot://edit?file={}", program.display())), Err(Problem::Invalid(why)) if why.contains("not a file"))
        );
        let image = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("qr.png");
        assert_eq!(
            parse(&format!("keenshot://edit?file={}", image.display())),
            Ok(Command::Edit(Some(image.clone())))
        );
        assert_eq!(
            parse(&format!("keenshot://pin?file={}", image.display())),
            Ok(Command::Pin(Some(image)))
        );
    }
}
