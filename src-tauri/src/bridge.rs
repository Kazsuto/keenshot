//! What `keenshot.exe` and `keenshot-cli.exe` share, without Tauri: the agents' channel (its name, its protocol,
//! its client), the user's PATH, and the AI agents KeenShot connects itself to. A `[lib]` target of the package, so both binaries compile it once.
//!
//! The channel is a named pipe of the user's own (`\\.\pipe\keenshot-agents-<SID>`): one JSON request per line,
//! one JSON response per line.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use windows::core::{Owned, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, HLOCAL, LPARAM, WPARAM,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetSecurityInfo, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_EXPAND_SZ,
    REG_VALUE_TYPE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};

/// The version of the requests and responses. An agent's `keenshot-cli` left running across an update of KeenShot
/// sends the old one, and is told to restart.
pub const PROTOCOL: u32 = 1;

/// The longest request line the instance reads: a longer one is refused and its connection closed.
pub const MAX_LINE: usize = 1 << 20;

#[derive(Serialize, Deserialize, Debug)]
pub struct Request {
    /// `PROTOCOL` of the sender.
    pub v: u32,
    pub id: u64,
    pub op: String,
    #[serde(default)]
    pub args: Value,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Response {
    pub id: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
}

/// Why a request failed. The message is in English and stable: a script or an agent reads it, not the interface.
#[derive(Serialize, Deserialize, Debug)]
pub struct Failure {
    pub code: Code,
    pub message: String,
}

/// The error codes of `AUTOMATION.md`, each with its exit code for `keenshot-cli`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Failed,
    Invalid,
    Disabled,
    Busy,
    NotFound,
    Cancelled,
    Timeout,
}

impl Code {
    pub fn exit(self) -> u8 {
        match self {
            Code::Failed => 1,
            Code::Invalid => 2,
            Code::Disabled => 3,
            Code::Busy => 4,
            Code::NotFound => 5,
            Code::Cancelled => 6,
            Code::Timeout => 7,
        }
    }
}

impl Response {
    pub fn ok(id: u64, result: Value) -> Self {
        Response {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, code: Code, message: impl Into<String>) -> Self {
        Response {
            id,
            ok: false,
            result: None,
            error: Some(Failure {
                code,
                message: message.into(),
            }),
        }
    }
}

/// One line of `reader`, its `\n` included; `None` at the end. A line longer than `max` is an `InvalidData` error.
pub fn read_line(reader: impl BufRead, max: usize) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    reader
        .take(max.saturating_add(1) as u64)
        .read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.len() > max && line.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "request longer than 1 MB",
        ));
    }
    Ok(Some(line))
}

/// `bytes` in standard base64, padded: how an image travels to an agent's model in an MCP result.
pub fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let bits = chunk.iter().enumerate().fold(0u32, |bits, (index, &byte)| {
            bits | u32::from(byte) << (16 - 8 * index)
        });
        for index in 0..4 {
            text.push(match index <= chunk.len() {
                true => DIGITS[(bits >> (18 - 6 * index) & 63) as usize] as char,
                false => '=',
            });
        }
    }
    text
}

/// Memory Windows allocated for a result, freed with `LocalFree`.
fn local(pointer: *mut core::ffi::c_void) -> Owned<HLOCAL> {
    // SAFETY: `pointer` was returned by an API that documents `LocalFree` as its release, and nothing else owns it.
    unsafe { Owned::new(HLOCAL(pointer)) }
}

/// A SID as text (`S-1-5-21-…`).
fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: `sid` points to a valid SID that outlives the call; `text` receives a `LocalFree` allocation.
    unsafe { ConvertSidToStringSidW(sid, &mut text)? };
    let _owned = local(text.0.cast());
    // SAFETY: on success `text` is a NUL-terminated string, alive until `_owned` drops.
    unsafe { text.to_string() }.map_err(io::Error::other)
}

/// The SID of the user this process runs as.
pub fn user_sid() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle of this process is always valid; `token` receives a handle owned below.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)? };
    // SAFETY: `token` was just opened and is owned here alone.
    let token = unsafe { Owned::new(token) };
    let mut size = 0;
    // SAFETY: a size query: no buffer, `size` receives the length needed. It fails with "insufficient buffer".
    let _ = unsafe { GetTokenInformation(*token, TokenUser, None, 0, &mut size) };
    // u64 words: TOKEN_USER holds a pointer and must be aligned for it.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY: `buffer` is `size` bytes or more, writable, and aligned for TOKEN_USER.
    unsafe {
        GetTokenInformation(
            *token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size,
            &mut size,
        )?
    };
    // SAFETY: the call filled `buffer` with a TOKEN_USER whose SID points inside `buffer`, alive here.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    sid_text(user.User.Sid)
}

/// The name of the user's channel.
pub fn pipe_name() -> io::Result<String> {
    Ok(format!(r"\\.\pipe\keenshot-agents-{}", user_sid()?))
}

/// The SID that owns a handle's object, as text.
fn owner(handle: HANDLE) -> io::Result<String> {
    let mut sid = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `handle` is open for the call; `sid` points into `descriptor`, a `LocalFree` allocation owned below.
    let error = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut sid),
            None,
            None,
            None,
            Some(&mut descriptor),
        )
    };
    error.ok()?;
    let _owned = local(descriptor.0);
    sid_text(sid)
}

/// An open channel to the user's KeenShot.
pub struct Channel(BufReader<File>);

/// Opens `name`, a channel that must belong to this user: another account could have taken the name first.
/// `NotFound` when no KeenShot serves it.
pub fn connect(name: &str) -> io::Result<Channel> {
    let file = loop {
        // Identification only: the instance may learn who calls, never act as them.
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(name);
        match opened {
            // ERROR_PIPE_BUSY: every instance is taken for a moment; wait for the next one.
            Err(error) if error.raw_os_error() == Some(231) => {
                // SAFETY: `name` lives through the call.
                if !unsafe { WaitNamedPipeW(&HSTRING::from(name), 2000) }.as_bool() {
                    return Err(error);
                }
            }
            opened => break opened?,
        }
    };
    if owner(HANDLE(file.as_raw_handle()))? != user_sid()? {
        return Err(io::Error::other("the KeenShot channel is not yours"));
    }
    Ok(Channel(BufReader::new(file)))
}

impl Channel {
    /// The program that serves the channel, by the path Windows started it from.
    pub fn server(&self) -> io::Result<PathBuf> {
        let mut id = 0;
        // SAFETY: the pipe stays open while `self` lives; `id` receives the server's process id.
        unsafe { GetNamedPipeServerProcessId(HANDLE(self.0.get_ref().as_raw_handle()), &mut id)? };
        // SAFETY: opens a handle that `Owned` alone closes.
        let process =
            unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id)?) };
        let mut path = vec![0u16; 32768];
        let mut length = path.len() as u32;
        // SAFETY: `path` holds `length` units, writable; the call writes back how many it filled.
        unsafe {
            QueryFullProcessImageNameW(
                *process,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            )?
        };
        Ok(PathBuf::from(String::from_utf16_lossy(
            &path[..(length as usize).min(path.len())],
        )))
    }

    /// Sends a request and reads its response.
    pub fn call(&mut self, id: u64, op: &str, args: Value) -> io::Result<Response> {
        let request = Request {
            v: PROTOCOL,
            id,
            op: op.into(),
            args,
        };
        let mut line = serde_json::to_vec(&request)?;
        line.push(b'\n');
        self.0.get_mut().write_all(&line)?;
        // Responses come from the user's own KeenShot, which may send an image: no limit.
        let line = read_line(&mut self.0, usize::MAX)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::UnexpectedEof, "KeenShot closed the channel")
        })?;
        Ok(serde_json::from_slice(&line)?)
    }
}

const ENVIRONMENT: PCWSTR = windows::core::w!("Environment");
const PATH: PCWSTR = windows::core::w!("Path");

/// The user's `Path` as stored (variables unexpanded) and its type; empty when there is none.
fn user_path() -> io::Result<(String, REG_VALUE_TYPE)> {
    let mut kind = REG_EXPAND_SZ;
    let mut size = 0u32;
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    // SAFETY: a size query: no buffer, `size` receives the length in bytes.
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            ENVIRONMENT,
            PATH,
            flags,
            Some(&mut kind),
            None,
            Some(&mut size),
        )
    };
    if error == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND {
        return Ok((String::new(), REG_EXPAND_SZ));
    }
    error.ok()?;
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    // SAFETY: `buffer` holds `size` bytes, writable.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            ENVIRONMENT,
            PATH,
            flags,
            Some(&mut kind),
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()?;
    let text = &buffer[..(size as usize / 2).min(buffer.len())];
    let text = text.split(|&unit| unit == 0).next().unwrap_or_default();
    Ok((String::from_utf16_lossy(text), kind))
}

/// Whether a `Path` segment names `folder`, whatever its case or a final `\`.
fn same(segment: &str, folder: &str) -> bool {
    let plain = |text: &str| text.trim().trim_end_matches('\\').to_lowercase();
    plain(segment) == plain(folder)
}

/// `path` with `folder` added at its end, or taken out of it, every other byte left as it was.
fn changed(path: &str, folder: &str, on: bool) -> String {
    let rest = path
        .split(';')
        .filter(|segment| !same(segment, folder))
        .collect::<Vec<_>>()
        .join(";");
    if !on {
        return rest;
    }
    match rest.as_str() {
        "" => folder.into(),
        // A final `;` stays final, so taking the folder out again gives the value back as it was.
        text if text.ends_with(';') => format!("{text}{folder};"),
        text => format!("{text};{folder}"),
    }
}

/// Whether the user's `Path` lists `folder`.
pub fn path_has(folder: &Path) -> io::Result<bool> {
    let folder = folder.to_string_lossy();
    Ok(user_path()?
        .0
        .split(';')
        .any(|segment| same(segment, &folder)))
}

/// Adds `folder` to the user's `Path`, or takes it out, and tells running programs; new terminals see it. Returns
/// whether it is now listed.
pub fn path_set(folder: &Path, on: bool) -> io::Result<bool> {
    let (path, kind) = user_path()?;
    let next = changed(&path, &folder.to_string_lossy(), on);
    if next == path {
        return Ok(on);
    }
    let error = if next.is_empty() {
        // SAFETY: constant names; deletes one value of the user's environment.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, ENVIRONMENT, PATH) }
    } else {
        let data: Vec<u16> = next.encode_utf16().chain([0]).collect();
        // SAFETY: `data` is NUL-terminated and its length in bytes is given.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                ENVIRONMENT,
                PATH,
                kind.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        }
    };
    error.ok()?;
    let area = HSTRING::from("Environment");
    // SAFETY: `area` lives through the call; an application that hangs is skipped after 5 s.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(area.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            5000,
            None,
        )
    };
    Ok(on)
}

/// An AI agent KeenShot connects itself to, by its program's name, through its own official commands (`mcp add`,
/// `mcp get`, `mcp remove`): KeenShot never writes an agent's configuration file. The server's command,
/// `keenshot-cli.exe mcp` from KeenShot's folder, follows `add`.
pub struct Agent {
    pub id: &'static str,
    pub add: &'static [&'static str],
    /// Absent for an agent whose command cannot remove a server or say whether one is there.
    pub remove: Option<&'static [&'static str]>,
    pub get: Option<&'static [&'static str]>,
}

pub const AGENTS: [Agent; 3] = [
    Agent {
        id: "claude",
        add: &["mcp", "add", "--scope", "user", "keenshot", "--"],
        remove: Some(&["mcp", "remove", "--scope", "user", "keenshot"]),
        get: Some(&["mcp", "get", "keenshot"]),
    },
    Agent {
        id: "codex",
        add: &["mcp", "add", "keenshot", "--"],
        remove: Some(&["mcp", "remove", "keenshot"]),
        get: Some(&["mcp", "get", "keenshot"]),
    },
    Agent {
        id: "opencode",
        add: &["mcp", "add", "--global", "keenshot", "--"],
        remove: None,
        get: None,
    },
];

/// The folder of the running program: `keenshot.exe` and `keenshot-cli.exe` are installed together.
pub fn install_folder() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    exe.parent()
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("no folder"))
}

/// What `path_get`, `path_set` and `keenshot-cli path` answer in the Store package, where Windows puts the alias in
/// the `Path` itself and the package's folder changes with each update.
pub const PATH_PACKAGED: &str =
    "not in the Store version: its keenshot-cli alias is already in the PATH";

/// KeenShot runs from its Microsoft Store package (MSIX), not from the `.exe` installer: it has a package identity.
pub fn packaged() -> bool {
    let mut length = 0u32;
    // SAFETY: `length` is a valid u32 and no buffer is passed: the call only says whether there is a name, and how long.
    let result = unsafe { GetCurrentPackageFullName(&mut length, None) };
    matches!(result, ERROR_SUCCESS | ERROR_INSUFFICIENT_BUFFER)
}

/// The server's command an agent registers: `keenshot-cli.exe mcp`, from KeenShot's folder, or `keenshot-cli mcp`
/// for the Store package: the alias Windows makes for it under `%LOCALAPPDATA%`, which is in the `Path`. Unlike
/// the package's own folder, which holds the version and changes with each Store update, the alias stays.
pub fn mcp_server() -> io::Result<[OsString; 2]> {
    let cli: OsString = match packaged() {
        true => {
            let local = std::env::var_os("LOCALAPPDATA")
                .ok_or_else(|| io::Error::other("no LOCALAPPDATA"))?;
            let alias = Path::new(&local).join(r"Microsoft\WindowsApps\keenshot-cli.exe");
            // Windows' settings can turn an alias off: an agent would then be given a file that is not there. A
            // code the preferences show as a sentence (`ALIAS_OFF` in `Preferences.tsx`).
            if !alias.is_file() {
                return Err(io::Error::other("alias off"));
            }
            // By its name, not its path: the alias is a link, not a program file, and Claude Code fails to start
            // one whose path holds a space, as under a Windows account named with one.
            "keenshot-cli".into()
        }
        false => install_folder()?.join("keenshot-cli.exe").into(),
    };
    Ok([cli, "mcp".into()])
}

/// Agent `id`'s program in the `Path`: an `.exe`, or the `.cmd` a package manager installs (never its `.ps1` or the
/// shell script beside it).
// ponytail: the `Path` this process was started with: KeenShot finds an agent installed since once restarted.
pub fn agent_program(id: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|folder| {
        ["exe", "cmd"]
            .iter()
            .map(|extension| folder.join(format!("{id}.{extension}")))
            .find(|file| file.is_file())
    })
}

/// What an agent's command did: whether it succeeded, and what it printed.
#[derive(Serialize)]
pub struct Ran {
    pub ok: bool,
    pub output: String,
}

/// Runs an agent's program without a console window, `server` after `args`, and gives its output.
pub fn agent_run(program: &Path, args: &[&str], server: &[OsString]) -> io::Result<Ran> {
    // A console program started by a windowed one would open a console of its own.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = Command::new(program)
        .args(args)
        .args(server)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    let text = [output.stdout, output.stderr]
        .iter()
        .map(|bytes| String::from_utf8_lossy(bytes).trim().to_string())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(
            "
",
        );
    Ok(Ran {
        ok: output.status.success(),
        output: text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_comes_back_as_it_was() {
        let folder = r"C:\Users\A B\AppData\Local\KeenShot";
        for path in [
            "",
            r"C:\x",
            r"C:\x;",
            r"C:\x;%USERPROFILE%\y",
            r"C:\x;;D:\z",
        ] {
            let added = changed(path, folder, true);
            assert!(added.split(';').any(|segment| same(segment, folder)));
            assert_eq!(changed(&added, folder, false), path, "from {path:?}");
            assert_eq!(changed(&added, folder, true), added, "added once");
        }
        assert_eq!(
            changed(r"C:\x;c:\users\a b\appdata\local\keenshot\", folder, false),
            r"C:\x"
        );
    }

    #[test]
    fn base64_is_the_standard_one() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foobar", "Zm9vYmFy"),
            (&[0xff, 0xfe, 0x00], "//4A"),
        ] {
            assert_eq!(base64(bytes), text);
        }
    }

    #[test]
    fn a_line_is_read_up_to_its_limit() {
        let mut short = &b"{\"a\":1}\nnext"[..];
        assert_eq!(read_line(&mut short, 8).unwrap().unwrap(), b"{\"a\":1}\n");
        assert_eq!(read_line(&mut short, 8).unwrap().unwrap(), b"next");
        assert!(read_line(&mut short, 8).unwrap().is_none());
        let mut long = &b"123456789\n"[..];
        assert!(read_line(&mut long, 8).is_err());
    }
}
