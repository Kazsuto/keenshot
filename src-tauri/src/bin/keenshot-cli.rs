//! `keenshot-cli`: KeenShot for scripts and AI agents, in a terminal. A console program that does not load Tauri:
//! it asks the running KeenShot over the user's channel (`bridge`), starting it if needed, and prints one JSON line,
//! then exits with the code of `USAGE.md`.

use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use bridge::{Code, Failure, Response};
use serde::Serialize;
use serde_json::{json, Value};
use windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT};

const USAGE: &str = "usage: keenshot-cli status | path [--add | --remove]";

/// How long a KeenShot started for a request has to open its channel.
const START: Duration = Duration::from_secs(15);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let response = match args.as_slice() {
        ["status"] => ask("status", json!({})),
        ["path"] => path(None),
        ["path", "--add"] => path(Some(true)),
        ["path", "--remove"] => path(Some(false)),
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
