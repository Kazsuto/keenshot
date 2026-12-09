//! The AI agents KeenShot connects itself to, each through its own official command (`mcp add`, `mcp get`,
//! `mcp remove`): KeenShot never writes an agent's configuration file. The command registered is
//! `keenshot-cli.exe mcp`, from KeenShot's folder.

use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde::Serialize;

/// A console program started by a windowed one would open a console of its own.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// An agent, by its program's name, and its arguments around the server's command.
struct Agent {
    id: &'static str,
    /// Followed by the server's command.
    add: &'static [&'static str],
    /// Absent for an agent whose command cannot remove a server or say whether one is there.
    remove: Option<&'static [&'static str]>,
    get: Option<&'static [&'static str]>,
}

const AGENTS: [Agent; 3] = [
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

/// The server's command: `keenshot-cli.exe mcp`.
fn server() -> Result<[OsString; 2], String> {
    let cli = crate::commands::install_folder()?.join("keenshot-cli.exe");
    Ok([cli.into_os_string(), "mcp".into()])
}

/// A command as a user would type it, quoting what holds a space.
fn shown(program: &str, args: &[&str], server: &[OsString]) -> String {
    let quote = |part: String| match part.contains(' ') {
        true => format!("\"{part}\""),
        false => part,
    };
    std::iter::once(program.to_string())
        .chain(args.iter().map(|arg| arg.to_string()))
        .chain(server.iter().map(|arg| arg.to_string_lossy().into_owned()))
        .map(quote)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The agent's program in the `Path`: an `.exe`, or the `.cmd` a package manager installs (never its `.ps1` or the
/// shell script beside it).
// ponytail: KeenShot's own `Path`, read at its start: an agent installed since is found after KeenShot restarts.
fn find(id: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|folder| {
        ["exe", "cmd"]
            .iter()
            .map(|extension| folder.join(format!("{id}.{extension}")))
            .find(|file| file.is_file())
    })
}

/// Runs an agent's program without a console, and gives its output.
fn run(program: &PathBuf, args: &[&str], server: &[OsString]) -> Result<Ran, String> {
    let output = Command::new(program)
        .args(args)
        .args(server)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(crate::text)?;
    let text = [output.stdout, output.stderr]
        .iter()
        .map(|bytes| String::from_utf8_lossy(bytes).trim().to_string())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Ran {
        ok: output.status.success(),
        output: text,
    })
}

#[derive(Serialize)]
pub struct Ran {
    ok: bool,
    output: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    id: &'static str,
    found: bool,
    /// Whether KeenShot is among its servers; `None` when the agent cannot say.
    connected: Option<bool>,
    /// The commands that connect and disconnect it, to show or to copy.
    add: String,
    remove: Option<String>,
}

#[derive(Serialize)]
pub struct Clients {
    /// `keenshot-cli.exe`, for any other MCP client's configuration.
    cli: PathBuf,
    clients: Vec<Client>,
}

/// Each agent KeenShot knows: found on this PC or not, connected or not.
#[tauri::command(async)]
pub fn agent_clients() -> Result<Clients, String> {
    let server = server()?;
    let clients = AGENTS
        .iter()
        .map(|agent| {
            let program = find(agent.id);
            let connected = match (&program, agent.get) {
                (Some(program), Some(get)) => run(program, get, &[]).ok().map(|ran| ran.ok),
                _ => None,
            };
            Client {
                id: agent.id,
                found: program.is_some(),
                connected,
                add: shown(agent.id, agent.add, &server),
                remove: agent.remove.map(|remove| shown(agent.id, remove, &[])),
            }
        })
        .collect();
    Ok(Clients {
        cli: PathBuf::from(&server[0]),
        clients,
    })
}

/// Connects agent `id` to KeenShot, or disconnects it, with its own command.
#[tauri::command(async)]
pub fn agent_connect(id: String, on: bool) -> Result<Ran, String> {
    let agent = AGENTS
        .iter()
        .find(|agent| agent.id == id)
        .ok_or("unknown agent")?;
    let program = find(agent.id).ok_or("agent not found")?;
    match on {
        true => run(&program, agent.add, &server()?),
        false => run(&program, agent.remove.ok_or("no command removes it")?, &[]),
    }
}
