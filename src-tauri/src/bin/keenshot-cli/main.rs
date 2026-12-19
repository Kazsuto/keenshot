//! `keenshot-cli`: KeenShot for scripts and AI agents, in a terminal. A console program that does not load Tauri:
//! it asks the running KeenShot over the user's channel (`bridge`), starting it if needed, and prints one JSON line,
//! then exits with the code of `AUTOMATION.md`. `keenshot-cli mcp` is the MCP server an agent starts (`mcp.rs`).

mod mcp;

use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use bridge::{Code, Failure, Response};
use serde::Serialize;
use serde_json::{json, Map, Value};
use windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT};

const USAGE: &str = "usage: keenshot-cli capture screen [--screen N] | capture window (--id HWND | --title TEXT) | capture area --x X --y Y --width W --height H [--screen N] | capture interactive | latest | screens | windows | text (--file PATH | --capture ID) [--x X --y Y --width W --height H] | search [--query TEXT] [--app NAME] [--offset N] | feedback list [--state open|done|all] [--feedback ID] | feedback wait [--timeout SECONDS] | feedback reply --feedback ID --rev R --note N (--done TEXT | --open TEXT) [--after CAPTURE [--after-area X,Y,W,H]] | record start --max SECONDS [--screen N] [--x X --y Y --width W --height H | --id HWND | --title TEXT] [--gif] [--system-sound] | record (pause | resume | stop | abandon | status) | status | path [--add | --remove | --restore] | agents (--disconnect | --reconnect) | mcp";

/// The options of each command and their kind; the instance checks their values.
const SCREEN: &[(&str, Kind)] = &[("screen", Kind::Number)];
const WINDOW: &[(&str, Kind)] = &[("id", Kind::Number), ("title", Kind::Text)];
const AREA: &[(&str, Kind)] = &[
    ("x", Kind::Number),
    ("y", Kind::Number),
    ("width", Kind::Number),
    ("height", Kind::Number),
    ("screen", Kind::Number),
];
const TEXT: &[(&str, Kind)] = &[
    ("file", Kind::Path),
    ("capture", Kind::Number),
    ("x", Kind::Number),
    ("y", Kind::Number),
    ("width", Kind::Number),
    ("height", Kind::Number),
];
const SEARCH: &[(&str, Kind)] = &[
    ("query", Kind::Text),
    ("app", Kind::Text),
    ("offset", Kind::Number),
];
const LIST: &[(&str, Kind)] = &[("state", Kind::Text), ("feedback", Kind::Number)];
const WAIT: &[(&str, Kind)] = &[("timeout", Kind::Number)];
const REPLY: &[(&str, Kind)] = &[
    ("feedback", Kind::Number),
    ("rev", Kind::Number),
    ("note", Kind::Number),
    ("done", Kind::Text),
    ("open", Kind::Text),
    ("after", Kind::Number),
    ("after-area", Kind::Text),
];

const RECORD: &[(&str, Kind)] = &[
    ("max", Kind::Number),
    ("screen", Kind::Number),
    ("x", Kind::Number),
    ("y", Kind::Number),
    ("width", Kind::Number),
    ("height", Kind::Number),
    ("id", Kind::Number),
    ("title", Kind::Text),
    ("gif", Kind::Flag),
    ("system-sound", Kind::Flag),
];

#[derive(Clone, Copy)]
enum Kind {
    Number,
    Text,
    /// A file, made whole from the current folder.
    Path,
    /// An option without a value, true when given.
    Flag,
}

/// How long a KeenShot started for a request has to open its channel.
const START: Duration = Duration::from_secs(15);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let capture = |target: &str, rest: &[&str], known| {
        options(rest, known).map(|mut args| {
            args.insert("target".into(), json!(target));
            ("capture", Value::Object(args))
        })
    };
    let asked = match args.as_slice() {
        ["capture", "screen", rest @ ..] => Some(capture("screen", rest, SCREEN)),
        ["capture", "window", rest @ ..] => Some(capture("window", rest, WINDOW)),
        ["capture", "area", rest @ ..] => Some(capture("area", rest, AREA)),
        ["capture", "interactive"] => Some(Ok(("capture", json!({ "target": "interactive" })))),
        ["latest"] => Some(Ok(("latest", json!({})))),
        ["text", rest @ ..] => Some(options(rest, TEXT).map(|args| ("text", Value::Object(args)))),
        ["search", rest @ ..] => {
            Some(options(rest, SEARCH).map(|args| ("search", Value::Object(args))))
        }
        ["feedback", "list", rest @ ..] => {
            Some(options(rest, LIST).map(|args| ("feedback_list", Value::Object(args))))
        }
        ["feedback", "wait", rest @ ..] => Some(options(rest, WAIT).map(|mut args| {
            if let Some(seconds) = args.remove("timeout") {
                args.insert("timeout_seconds".into(), seconds);
            }
            ("feedback_wait", Value::Object(args))
        })),
        ["feedback", "reply", rest @ ..] => Some(options(rest, REPLY).and_then(reply)),
        ["record", "start", rest @ ..] => Some(options(rest, RECORD).map(|mut args| {
            for (option, name) in [
                ("max", "max_seconds"),
                ("id", "window"),
                ("system-sound", "system_sound"),
            ] {
                if let Some(value) = args.remove(option) {
                    args.insert(name.into(), value);
                }
            }
            ("record_start", Value::Object(args))
        })),
        ["record", "status"] => Some(Ok(("record_get", json!({})))),
        ["record", action @ ("pause" | "resume" | "stop" | "abandon")] => {
            Some(Ok(("record_control", json!({ "action": action }))))
        }
        _ => None,
    };
    let response = match (asked, args.as_slice()) {
        (Some(Ok((op, args))), _) => ask(op, args),
        (Some(Err(message)), _) => Response::err(0, Code::Invalid, format!("{message}; {USAGE}")),
        (None, ["status"]) => ask("status", json!({})),
        (None, ["screens"]) => ask("screens", json!({})),
        (None, ["windows"]) => ask("windows", json!({})),
        (None, ["mcp"]) => return mcp::serve(),
        (None, ["path"]) => path(None),
        (None, ["path", "--add"]) => path(Some(true)),
        (None, ["path", "--remove"]) => path(Some(false)),
        (None, ["path", "--restore"]) => path_restore(),
        (None, ["agents", "--disconnect"]) => agents_disconnect(),
        (None, ["agents", "--reconnect"]) => agents_reconnect(),
        _ => Response::err(0, Code::Invalid, USAGE),
    };
    let code = response.error.as_ref().map_or(0, |error| error.code.exit());
    // One line, without the request's id, which means nothing to the caller.
    let output = Output {
        ok: response.ok,
        result: response.result,
        error: response.error,
    };
    println!("{}", serde_json::to_string(&output).unwrap_or_default());
    ExitCode::from(code)
}

/// What the command prints, `ok` first.
#[derive(Serialize)]
struct Output {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Failure>,
}

/// `feedback reply`'s options as the instance takes them: `--done TEXT` or `--open TEXT` give the status and the reply,
/// `--after` the capture taken after the fix, `--after-area` where the fix shows in it.
fn reply(mut args: Map<String, Value>) -> Result<(&'static str, Value), String> {
    let (status, reply) = match (args.remove("done"), args.remove("open")) {
        (Some(reply), None) => ("done", reply),
        (None, Some(reply)) => ("open", reply),
        _ => return Err("give --done TEXT or --open TEXT".into()),
    };
    args.insert("status".into(), json!(status));
    args.insert("reply".into(), reply);
    if let Some(capture) = args.remove("after") {
        args.insert("after_capture".into(), capture);
    }
    if let Some(area) = args.remove("after-area") {
        let parts: Vec<u32> = area
            .as_str()
            .unwrap_or_default()
            .split(',')
            .map(|part| part.trim().parse())
            .collect::<Result<_, _>>()
            .map_err(|_| "--after-area takes X,Y,W,H, four whole numbers")?;
        let [x, y, width, height] = parts[..] else {
            return Err("--after-area takes X,Y,W,H, four whole numbers".into());
        };
        args.insert(
            "after_area".into(),
            json!({ "x": x, "y": y, "width": width, "height": height }),
        );
    }
    Ok(("feedback_reply", Value::Object(args)))
}

/// `--name value` pairs into the request's arguments: only the options of `known`, a number where one is expected,
/// a file made whole from the current folder.
fn options(rest: &[&str], known: &[(&str, Kind)]) -> Result<Map<String, Value>, String> {
    let mut args = Map::new();
    let mut rest = rest.iter();
    while let Some(option) = rest.next() {
        let name = option.strip_prefix("--").unwrap_or_default();
        let Some(&(name, kind)) = known.iter().find(|(known, _)| *known == name) else {
            return Err(format!("unknown option {option}"));
        };
        let mut value = || rest.next().ok_or(format!("--{name} needs a value"));
        let value = match kind {
            Kind::Flag => json!(true),
            Kind::Number => json!(value()?
                .parse::<i64>()
                .map_err(|_| format!("--{name} must be a whole number"))?),
            Kind::Text => json!(value()?),
            Kind::Path => {
                json!(std::path::absolute(value()?).map_err(|_| format!("--{name} is not a path"))?)
            }
        };
        if args.insert(name.into(), value).is_some() {
            return Err(format!("--{name} is given twice"));
        }
    }
    Ok(args)
}

/// The folder of this program, where `keenshot.exe` is installed too.
fn folder() -> Result<PathBuf, String> {
    bridge::install_folder().map_err(|error| error.to_string())
}

/// The user's channel, once sure the `keenshot.exe` of this folder serves it: another program of the user's that
/// took the name first would read every request and answer what it likes.
fn connect(name: &str) -> std::io::Result<bridge::Channel> {
    let channel = bridge::connect(name)?;
    let server = channel.server()?;
    let ours = bridge::install_folder()?.join("keenshot.exe");
    // Canonical: the same file whatever the case, short names or `..` of either path.
    let canonical = |path: &PathBuf| std::fs::canonicalize(path).ok();
    if canonical(&server).is_none() || canonical(&server) != canonical(&ours) {
        return Err(std::io::Error::other(format!(
            "the KeenShot channel is served by {}, not by the KeenShot installed with keenshot-cli ({}): \
             quit that program, then start KeenShot again",
            server.display(),
            ours.display()
        )));
    }
    Ok(channel)
}

/// Asks the running KeenShot; starts it first when none runs.
fn ask(op: &str, args: Value) -> Response {
    let failed = |message: String| Response::err(0, Code::Failed, message);
    let name = match bridge::pipe_name() {
        Ok(name) => name,
        Err(error) => return failed(error.to_string()),
    };
    let mut channel = match connect(&name) {
        Ok(channel) => channel,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match start().and_then(|()| wait(&name)) {
                Ok(channel) => channel,
                Err(message) => return failed(message),
            }
        }
        Err(error) => return failed(error.to_string()),
    };
    channel
        .call(1, op, args)
        .unwrap_or_else(|error| failed(error.to_string()))
}

/// Starts `keenshot.exe` from this folder, apart from this console: it keeps running once the command ends, and
/// holds none of the caller's pipes, which an agent or a shell reading the output waits on until every copy of
/// their write end is closed.
fn start() -> Result<(), String> {
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    // Windows hands every inheritable handle to a new process, not only its standard ones: ours came from the
    // caller as inheritable.
    for handle in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        // SAFETY: a standard handle of this process, or null when it has none, which the call refuses harmlessly.
        let _ =
            unsafe { SetHandleInformation(HANDLE(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    }
    Command::new(folder()?.join("keenshot.exe"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(|_| ())
        .map_err(|_| "KeenShot did not start".into())
}

/// The channel of a KeenShot just started, once it is open.
fn wait(name: &str) -> Result<bridge::Channel, String> {
    let since = Instant::now();
    loop {
        match connect(name) {
            Ok(channel) => return Ok(channel),
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error.to_string())
            }
            Err(_) if since.elapsed() > START => return Err("KeenShot did not start".into()),
            Err(_) => thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// What the uninstaller took out (`name`), noted for the installer that may follow: a hand update uninstalls the
/// older version first, without saying it is an update.
fn note(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

/// The agents taken out of KeenShot.
const AGENTS_NOTE: &str = "keenshot-agents-reconnect.json";
/// KeenShot's folder taken out of the `Path`.
const PATH_NOTE: &str = "keenshot-path-restore";

/// A note older than this is from an uninstall, not from an update: what it names is not put back.
const NOTE_KEPT: Duration = Duration::from_secs(600);

/// Note `name`'s content while it is recent enough, `None` otherwise; the note is deleted either way.
fn take_note(name: &str) -> Option<Vec<u8>> {
    let note = note(name);
    let fresh = std::fs::metadata(&note)
        .and_then(|meta| meta.modified())
        .is_ok_and(|written| written.elapsed().is_ok_and(|age| age < NOTE_KEPT));
    let bytes = std::fs::read(&note).ok().filter(|_| fresh);
    let _ = std::fs::remove_file(&note);
    bytes
}

/// For the uninstaller: takes KeenShot out of every agent whose own command can remove it, and notes which ones.
/// OpenCode has no such command; its entry stays (`AUTOMATION.md`). Local: it needs no KeenShot running.
fn agents_disconnect() -> Response {
    let removed: Vec<&str> = bridge::AGENTS
        .iter()
        .filter_map(|agent| {
            let (program, remove) = (bridge::agent_program(agent.id)?, agent.remove?);
            let ran = bridge::agent_run(&program, remove, &[]).ok()?;
            ran.ok.then_some(agent.id)
        })
        .collect();
    if !removed.is_empty() {
        if let Err(error) = std::fs::write(note(AGENTS_NOTE), json!(removed).to_string()) {
            return Response::err(0, Code::Failed, error.to_string());
        }
    }
    Response::ok(0, json!({ "disconnected": removed }))
}

/// For the installer: connects again, to this folder's `keenshot-cli.exe`, the agents the uninstaller just took
/// KeenShot out of, then drops the note.
fn agents_reconnect() -> Response {
    let ids: Vec<String> = take_note(AGENTS_NOTE)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let server = match bridge::mcp_server() {
        Ok(server) => server,
        Err(error) => return Response::err(0, Code::Failed, error.to_string()),
    };
    let added: Vec<&str> = bridge::AGENTS
        .iter()
        .filter(|agent| ids.iter().any(|id| id == agent.id))
        .filter_map(|agent| {
            let program = bridge::agent_program(agent.id)?;
            let ran = bridge::agent_run(&program, agent.add, &server).ok()?;
            ran.ok.then_some(agent.id)
        })
        .collect();
    Response::ok(0, json!({ "reconnected": added }))
}

/// For the installer: adds this folder to the user's `Path` again when the uninstaller just took it out.
fn path_restore() -> Response {
    match take_note(PATH_NOTE) {
        Some(_) => path(Some(true)),
        None => path(None),
    }
}

/// Whether this folder is in the user's `Path`, after adding it (`Some(true)`) or taking it out (`Some(false)`).
/// Local: it needs no KeenShot running, and the uninstaller calls it.
fn path(on: Option<bool>) -> Response {
    if bridge::packaged() {
        return Response::err(0, Code::Failed, bridge::PATH_PACKAGED);
    }
    let result = folder().and_then(|folder| {
        let listed = match on {
            // Taken out, it is noted for the installation that may follow (`path --restore`).
            Some(false) if bridge::path_has(&folder).unwrap_or(false) => {
                bridge::path_set(&folder, false).inspect(|_| {
                    let _ = std::fs::write(note(PATH_NOTE), "");
                })
            }
            Some(on) => bridge::path_set(&folder, on),
            None => bridge::path_has(&folder),
        };
        listed
            .map(|listed| json!({ "folder": folder, "listed": listed }))
            .map_err(|error| error.to_string())
    });
    match result {
        Ok(result) => Response::ok(0, result),
        Err(message) => Response::err(0, Code::Failed, message),
    }
}
