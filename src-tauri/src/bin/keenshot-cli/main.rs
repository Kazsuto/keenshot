//! `keenshot-cli`: KeenShot for scripts and AI agents, in a terminal. A console program that does not load Tauri:
//! it asks the running KeenShot over the user's channel (`bridge`), starting it if needed, and prints one JSON line,
//! then exits with the code of `USAGE.md`. `keenshot-cli mcp` is the MCP server an agent starts (`mcp.rs`).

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

const USAGE: &str = "usage: keenshot-cli capture screen [--screen N] | capture window (--id HWND | --title TEXT) | capture area --x X --y Y --width W --height H [--screen N] | capture interactive | latest | screens | windows | text (--file PATH | --capture ID) [--x X --y Y --width W --height H] | feedback list [--state open|done|all] [--feedback ID] | feedback wait [--timeout SECONDS] | feedback reply --feedback ID --rev R --note N (--done TEXT | --open TEXT) [--after CAPTURE] | record start --max SECONDS [--screen N] [--x X --y Y --width W --height H | --id HWND | --title TEXT] [--gif] [--system-sound] | record (pause | resume | stop | abandon | status) | status | path [--add | --remove] | mcp";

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
const LIST: &[(&str, Kind)] = &[("state", Kind::Text), ("feedback", Kind::Number)];
const WAIT: &[(&str, Kind)] = &[("timeout", Kind::Number)];
const REPLY: &[(&str, Kind)] = &[
    ("feedback", Kind::Number),
    ("rev", Kind::Number),
    ("note", Kind::Number),
    ("done", Kind::Text),
    ("open", Kind::Text),
    ("after", Kind::Number),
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
/// `--after` the capture taken after the fix.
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
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    exe.parent()
        .map(PathBuf::from)
        .ok_or_else(|| "no folder".into())
}

/// Asks the running KeenShot; starts it first when none runs.
fn ask(op: &str, args: Value) -> Response {
    let failed = |message: String| Response::err(0, Code::Failed, message);
    let name = match bridge::pipe_name() {
        Ok(name) => name,
        Err(error) => return failed(error.to_string()),
    };
    let mut channel = match bridge::connect(&name) {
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
        match bridge::connect(name) {
            Ok(channel) => return Ok(channel),
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error.to_string())
            }
            Err(_) if since.elapsed() > START => return Err("KeenShot did not start".into()),
            Err(_) => thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Whether this folder is in the user's `Path`, after adding it (`Some(true)`) or taking it out (`Some(false)`).
/// Local: it needs no KeenShot running, and the uninstaller calls it.
fn path(on: Option<bool>) -> Response {
    let result = folder().and_then(|folder| {
        let listed = match on {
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
