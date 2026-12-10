//! The AI agents of the preferences' page (`bridge::AGENTS`): found on this PC or not, connected or not, and
//! connected or disconnected through their own commands. The command registered is `keenshot-cli.exe mcp`, from
//! KeenShot's folder.

use std::ffi::OsString;
use std::path::PathBuf;

use bridge::{agent_program, agent_run, Ran, AGENTS};
use serde::Serialize;

/// The server's command: `keenshot-cli.exe mcp`.
fn server() -> Result<[OsString; 2], String> {
    bridge::mcp_server().map_err(crate::text)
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    id: &'static str,
    found: bool,
    /// Whether its command can say if KeenShot is among its servers.
    checkable: bool,
    /// Whether KeenShot is among its servers; `None` when the agent cannot say, or was not asked.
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
    /// Why the agents' channel is not open, if it is not (`pipe::failure`).
    channel: Option<String>,
}

/// Each agent KeenShot knows: found on this PC or not, and with `check`, connected or not. Checking runs each
/// agent's own program: only on the user's request, never because the page opened.
#[tauri::command(async)]
pub fn agent_clients(check: bool) -> Result<Clients, String> {
    let server = server()?;
    let clients = AGENTS
        .iter()
        .map(|agent| {
            let program = agent_program(agent.id);
            let connected = match (&program, agent.get) {
                (Some(program), Some(get)) if check => {
                    agent_run(program, get, &[]).ok().map(|ran| ran.ok)
                }
                _ => None,
            };
            Client {
                id: agent.id,
                found: program.is_some(),
                checkable: agent.get.is_some(),
                connected,
                add: shown(agent.id, agent.add, &server),
                remove: agent.remove.map(|remove| shown(agent.id, remove, &[])),
            }
        })
        .collect();
    Ok(Clients {
        cli: PathBuf::from(&server[0]),
        clients,
        channel: crate::pipe::failure(),
    })
}

/// Connects agent `id` to KeenShot, or disconnects it, with its own command.
#[tauri::command(async)]
pub fn agent_connect(id: String, on: bool) -> Result<Ran, String> {
    let agent = AGENTS
        .iter()
        .find(|agent| agent.id == id)
        .ok_or("unknown agent")?;
    let program = agent_program(agent.id).ok_or("agent not found")?;
    match on {
        true => agent_run(&program, agent.add, &server()?),
        false => agent_run(&program, agent.remove.ok_or("no command removes it")?, &[]),
    }
    .map_err(crate::text)
}
