//! The agents' channel, served by the instance: a named pipe that only the user's own account may open, one thread
//! per connection. `bridge` holds its name, its protocol and the client `keenshot-cli` uses.

use std::fs::File;
use std::io::{self, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use bridge::{Code, Request, Response, MAX_LINE, PROTOCOL};
use serde_json::{json, Value};
use tauri::AppHandle;
use windows::core::{Owned, HSTRING};
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PeekNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

use crate::agent::Failure;
use crate::{agent, feedback, settings};

/// Says whether the caller of a request hung up: a long answer (a wait) checks it and gives up for nobody.
pub type Gone<'a> = &'a dyn Fn() -> bool;

/// How a request is answered: from the request, and whether its caller is still there.
type Answer = dyn Fn(Request, Gone) -> Response + Send + Sync;

/// What a caller is told while the user has not allowed agents.
const DISABLED: &str =
    "AI agents are off in KeenShot: turn on Preferences > AI agents > Allow AI agents, \
                        or the switch in the menu of KeenShot's tray icon";

/// A security descriptor whose owner is the user and whose only entry gives the user alone full access. The
/// default one would let every account read the channel.
struct Descriptor(Owned<HLOCAL>);

// SAFETY: plain memory that Windows only reads once it is made; the thread that serves the channel owns it.
unsafe impl Send for Descriptor {}

impl Descriptor {
    fn for_user(sid: &str) -> io::Result<Self> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let text = HSTRING::from(format!("O:{sid}D:P(A;;GA;;;{sid})"));
        // SAFETY: `text` lives through the call; `descriptor` receives a `LocalFree` allocation, owned below.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &text,
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?
        };
        // SAFETY: made by the call above, owned by nothing else.
        Ok(Descriptor(unsafe { Owned::new(HLOCAL(descriptor.0)) }))
    }

    /// A new instance of the channel `name`; `first` fails when another process already serves that name.
    fn create(&self, name: &HSTRING, first: bool) -> io::Result<File> {
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0 .0,
            bInheritHandle: false.into(),
        };
        let open = if first {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX
        };
        // SAFETY: `name` and `attributes` (whose descriptor `self` keeps alive) live through the call.
        let handle = unsafe {
            CreateNamedPipeW(
                name,
                open,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                65536,
                65536,
                0,
                Some(&attributes),
            )
        };
        if handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a valid handle just made, which the `File` alone owns and closes.
        Ok(unsafe { File::from_raw_handle(handle.0) })
    }
}

/// Serves the channel `name` on a thread of its own, each connection on another, with `answer` for each request.
/// Fails at once when the channel cannot be made, or when another process serves it already.
fn serve(
    name: &str,
    answer: impl Fn(Request, Gone) -> Response + Send + Sync + 'static,
) -> io::Result<()> {
    let descriptor = Descriptor::for_user(&bridge::user_sid()?)?;
    let name = HSTRING::from(name);
    let mut pipe = descriptor.create(&name, true)?;
    let answer: Arc<Answer> = Arc::new(answer);
    thread::Builder::new()
        .name("agents channel".into())
        .spawn(move || loop {
            // SAFETY: `pipe` is a server end of the channel, open until it is replaced below.
            let connected = unsafe { ConnectNamedPipe(HANDLE(pipe.as_raw_handle()), None) }
                .or_else(
                    |error| match error.code() == ERROR_PIPE_CONNECTED.to_hresult() {
                        true => Ok(()),
                        false => Err(error),
                    },
                );
            // The next instance before this one is served: a second caller never finds the channel busy.
            let next = loop {
                match descriptor.create(&name, false) {
                    Ok(next) => break next,
                    Err(error) => {
                        eprintln!("agents channel: {error}");
                        thread::sleep(Duration::from_secs(1));
                    }
                }
            };
            let caller = std::mem::replace(&mut pipe, next);
            match connected {
                Ok(()) => {
                    let answer = answer.clone();
                    thread::spawn(move || talk(caller, &*answer));
                }
                Err(error) => eprintln!("agents channel: {error}"),
            }
        })?;
    Ok(())
}

/// Answers a caller's requests, line by line, until it hangs up or sends a line too long.
fn talk(pipe: File, answer: &Answer) {
    // ERROR_BROKEN_PIPE once the caller closed its end; a request it already sent next is no reason to stop.
    // SAFETY: `pipe` is open while `talk` runs, and no buffer is passed: the call only reports the state of the pipe.
    let gone = || unsafe {
        PeekNamedPipe(HANDLE(pipe.as_raw_handle()), None, 0, None, None, None).is_err()
    };
    let mut reader = BufReader::new(&pipe);
    loop {
        let (response, more) = match bridge::read_line(&mut reader, MAX_LINE) {
            Ok(Some(line)) => (reply(&line, &|request| answer(request, &gone)), true),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                (Response::err(0, Code::Invalid, error.to_string()), false)
            }
            _ => break,
        };
        let Ok(mut line) = serde_json::to_vec(&response) else {
            break;
        };
        line.push(b'\n');
        if (&pipe).write_all(&line).is_err() || !more {
            break;
        }
    }
    // What was written reaches the caller before the channel closes.
    let _ = pipe.sync_all();
}

/// The response to one request line.
fn reply(line: &[u8], answer: &dyn Fn(Request) -> Response) -> Response {
    match serde_json::from_slice::<Request>(line) {
        Ok(request) if request.v != PROTOCOL => Response::err(
            request.id,
            Code::Failed,
            "KeenShot was updated: restart the agent or the command",
        ),
        Ok(request) => answer(request),
        Err(error) => {
            let id = serde_json::from_slice::<serde_json::Value>(line)
                .ok()
                .and_then(|value| value.get("id")?.as_u64())
                .unwrap_or(0);
            Response::err(id, Code::Invalid, format!("not a request: {error}"))
        }
    }
}

/// Why the channel could not be opened at launch, if it could not.
static FAILED: Mutex<Option<String>> = Mutex::new(None);

/// Opens the user's channel for agents and `keenshot-cli`. Not fatal: KeenShot works without it, but says so
/// (`failure`): another program may hold the name, and `keenshot-cli` then refuses to talk to it.
pub fn start(app: &AppHandle) {
    let served = {
        let app = app.clone();
        bridge::pipe_name()
            .and_then(|name| serve(&name, move |request, gone| answer(&app, request, gone)))
    };
    if let Err(error) = served {
        eprintln!("agents channel: {error}");
        *FAILED.lock().unwrap() = Some(error.to_string());
        tell(app);
    }
}

/// Why the channel is not open, if it is not.
pub fn failure() -> Option<String> {
    FAILED.lock().unwrap().clone()
}

/// Says the channel is not open, while agents are allowed: off, nothing needs it.
pub fn tell(app: &AppHandle) {
    if failure().is_some() && settings::get(app).agents {
        let app = app.clone();
        // A window is never built from an event handler or the setup: Windows may deadlock.
        thread::spawn(move || crate::surfaces::toast(&app, "channelFailed"));
    }
}

/// Runs a request while agents are allowed (`allowed`), and gives nothing of it once they no longer are: an image or
/// a text made meanwhile stays here. `run` is told its caller is gone as soon as agents are turned off, and `revoke`
/// then ends what it began after the switch had already ended the rest.
fn while_allowed(
    allowed: impl Fn() -> bool,
    gone: Gone,
    run: impl FnOnce(Gone) -> Result<Value, Failure>,
    revoke: impl FnOnce(),
) -> Result<Value, Failure> {
    let refused = || Err((Code::Disabled, DISABLED.to_string()));
    if !allowed() {
        return refused();
    }
    let done = run(&|| gone() || !allowed());
    if allowed() || matches!(done, Err((Code::Disabled, _))) {
        return done;
    }
    revoke();
    refused()
}

/// The instance's answer to a request. The channel is open even while agents are off, to say how to turn them on.
fn answer(app: &AppHandle, request: Request, gone: Gone) -> Response {
    let id = request.id;
    let done = while_allowed(
        || settings::get(app).agents,
        gone,
        |gone| perform(app, request, gone),
        || agent::revoke(app),
    );
    match done {
        Ok(result) => Response::ok(id, result),
        Err((code, message)) => Response::err(id, code, message),
    }
}

fn perform(app: &AppHandle, request: Request, gone: Gone) -> Result<Value, Failure> {
    match request.op.as_str() {
        "status" => Ok(json!({
            "version": app.package_info().version.to_string(),
            "protocol": PROTOCOL,
            "busy": agent::busy(app),
        })),
        "capture" => agent::capture(app, request.args, gone),
        "cancel" => Ok(agent::cancel(app, &request.args)),
        "image" => agent::image(app, request.args),
        "latest" => agent::latest(app),
        "screens" => agent::screens(app),
        "search" => agent::search(app, request.args),
        "text" => agent::text(app, request.args),
        "windows" => Ok(agent::windows()),
        "feedback_list" => feedback::list(app, request.args),
        "feedback_reply" => feedback::reply(app, request.args),
        "feedback_wait" => feedback::wait(app, request.args, gone),
        "feedback_cancel" => feedback::cancel(app, request.args),
        "record_start" => agent::record_start(app, request.args),
        "record_control" => agent::record_control(app, request.args, gone),
        "record_get" => Ok(agent::record_get(&request.args)),
        op => Err((Code::Invalid, format!("unknown operation: {op}"))),
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufRead;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use windows::core::PWSTR;
    use windows::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT,
    };
    use windows::Win32::Security::{DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION};

    use super::*;

    /// The security of an open handle's object, in SDDL.
    fn sddl(file: &File) -> String {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        // SAFETY: `file` is open; `descriptor` receives a `LocalFree` allocation, owned below.
        unsafe {
            GetSecurityInfo(
                HANDLE(file.as_raw_handle()),
                SE_KERNEL_OBJECT,
                what,
                None,
                None,
                None,
                None,
                Some(&mut descriptor),
            )
        }
        .ok()
        .unwrap();
        // SAFETY: made by the call above.
        let _descriptor = unsafe { Owned::new(HLOCAL(descriptor.0)) };
        let mut text = PWSTR::null();
        // SAFETY: `descriptor` is valid; `text` receives a `LocalFree` allocation, owned below.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                what,
                &mut text,
                None,
            )
        }
        .unwrap();
        // SAFETY: made by the call above.
        let _text = unsafe { Owned::new(HLOCAL(text.0.cast())) };
        // SAFETY: a NUL-terminated string, alive until `_text` drops.
        unsafe { text.to_string() }.unwrap()
    }

    /// A raw caller, which may send what `bridge` never would. Like `bridge::connect`, it waits while the next
    /// instance of the channel is being made (ERROR_PIPE_BUSY).
    fn raw(name: &str) -> File {
        loop {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(name)
            {
                Err(error) if error.raw_os_error() == Some(231) => {
                    thread::sleep(Duration::from_millis(5))
                }
                opened => return opened.unwrap(),
            }
        }
    }

    fn response(file: &File) -> Response {
        let mut line = String::new();
        BufReader::new(file).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn agents_turned_off_get_nothing_of_what_was_under_way() {
        let allowed = AtomicBool::new(true);
        let revoked = AtomicUsize::new(0);
        let ask = |gone: Gone, run: &dyn Fn(Gone) -> Result<Value, Failure>| {
            while_allowed(
                || allowed.load(Ordering::SeqCst),
                gone,
                run,
                || {
                    revoked.fetch_add(1, Ordering::SeqCst);
                },
            )
        };
        let code = |done: Result<Value, Failure>| done.map_err(|(code, _)| code);
        assert_eq!(
            code(ask(&|| false, &|_| Ok(json!("read")))),
            Ok(json!("read"))
        );

        // Turned off while an image is made: the image stays here, and what the request began ends.
        let late = |_: Gone| {
            allowed.store(false, Ordering::SeqCst);
            Ok(json!("image"))
        };
        assert_eq!(code(ask(&|| false, &late)), Err(Code::Disabled));
        assert_eq!(revoked.load(Ordering::SeqCst), 1);

        // Off: refused before anything is done.
        assert_eq!(
            code(ask(&|| false, &|_| panic!(
                "a request ran while agents are off"
            ))),
            Err(Code::Disabled)
        );

        // A wait that begins once the switch has ended the others learns it too.
        allowed.store(true, Ordering::SeqCst);
        let wait = |gone: Gone| {
            assert!(!gone());
            allowed.store(false, Ordering::SeqCst);
            assert!(gone(), "the wait would go on for an agent turned off");
            Err((Code::Cancelled, "the caller left".into()))
        };
        assert_eq!(code(ask(&|| false, &wait)), Err(Code::Disabled));
    }

    #[test]
    fn the_channel_answers_its_user_alone() {
        let name = format!(r"\\.\pipe\keenshot-test-{}", std::process::id());
        serve(&name, |request, _| {
            Response::ok(request.id, json!(request.op))
        })
        .unwrap();
        assert!(
            serve(&name, |request, _| Response::ok(request.id, json!(null))).is_err(),
            "a second server of the same name is refused"
        );

        // Two callers at once, neither told the channel is busy.
        let mut first = bridge::connect(&name).unwrap();
        let mut second = bridge::connect(&name).unwrap();
        let answered = first.call(1, "status", json!({})).unwrap();
        assert_eq!((answered.id, answered.result), (1, Some(json!("status"))));
        assert_eq!(second.call(2, "other", json!({})).unwrap().id, 2);
        assert_eq!(first.call(3, "again", json!({})).unwrap().id, 3);
        // The program serving it, for `keenshot-cli` to check: this test's own.
        let canonical = |path: std::path::PathBuf| std::fs::canonicalize(path).unwrap();
        assert_eq!(
            canonical(first.server().unwrap()),
            canonical(std::env::current_exe().unwrap())
        );

        // Only the user, who owns it.
        let sid = bridge::user_sid().unwrap();
        let rule = sddl(&raw(&name));
        let only = |who: &str| format!("O:{who}D:P(A;;FA;;;{who})");
        // Windows writes the built-in Administrator account (its SID ends in 500), which CI machines run as, `LA`.
        assert!(
            rule == only(&sid) || sid.ends_with("-500") && rule == only("LA"),
            "{rule} for {sid}"
        );

        let caller = raw(&name);
        (&caller).write_all(b"not json\n").unwrap();
        let refused = response(&caller);
        assert_eq!(refused.error.unwrap().code, Code::Invalid);
        (&caller)
            .write_all(b"{\"v\":0,\"id\":7,\"op\":\"status\"}\n")
            .unwrap();
        let old = response(&caller);
        assert_eq!((old.id, old.error.unwrap().code), (7, Code::Failed));

        // A line over 1 MB: refused, then the connection closes.
        let caller = raw(&name);
        (&caller).write_all(&vec![b'a'; MAX_LINE + 1]).unwrap();
        let mut reader = BufReader::new(&caller);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let refused: Response = serde_json::from_str(&line).unwrap();
        assert_eq!(refused.error.unwrap().code, Code::Invalid);
        line.clear();
        assert_eq!(reader.read_line(&mut line).unwrap_or(0), 0, "closed");
    }
}
