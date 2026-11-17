//! Assistants on this computer (Claude Code, Claude Desktop, Cursor)
//! working in your boards through the desktop app, with nothing to set up
//! but a click (docs/guides/mcp.md#assistants-on-this-computer).
//!
//! - **Connecting** (Account → Access tokens, on this computer) adds
//!   SandHouse to the assistant's MCP servers as this program run with
//!   `--mcp <assistant>` (`clients`), makes an access token for it
//!   (`api::tokens::create_token`: listed and revoked with the rest), and
//!   keeps the token in the credential store beside the session.
//! - **The assistant** starts `SandHouse --mcp <assistant>`, which passes
//!   its messages to the server's `/mcp` with that token (`relay`). The
//!   tools, and every check (the board's MCP switch, the role's MCP
//!   permissions), are the server's, as for any MCP client: nothing here
//!   decides what an assistant may do.
//! - **Signing out** forgets every assistant's token here (`forget_all`).

pub mod clients;
mod relay;

use std::path::PathBuf;

use dioxus::logger::tracing;
use dioxus::{fullstack::http::StatusCode, prelude::*};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use models::token::{ApiToken, NewToken, TokenAccess};

use super::credentials;
pub use clients::Setup;

/// An assistant the app can connect.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Assistant {
    ClaudeCode,
    ClaudeDesktop,
    Cursor,
}

impl Assistant {
    pub const ALL: [Assistant; 3] = [Assistant::ClaudeCode, Assistant::ClaudeDesktop, Assistant::Cursor];

    /// What follows `--mcp`, and names its token in the credential store.
    pub fn slug(self) -> &'static str {
        match self {
            Assistant::ClaudeCode => "claude-code",
            Assistant::ClaudeDesktop => "claude-desktop",
            Assistant::Cursor => "cursor",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Assistant::ClaudeCode => "Claude Code",
            Assistant::ClaudeDesktop => "Claude Desktop",
            Assistant::Cursor => "Cursor",
        }
    }

    fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|assistant| assistant.slug() == slug)
    }

    fn account(self) -> String {
        format!("mcp.{}", self.slug())
    }
}

/// An assistant's token, as kept in the credential store.
#[derive(Serialize, Deserialize)]
pub struct Connection {
    pub token_id: Uuid,
    secret: String,
}

/// The token kept for `assistant`, if it's connected here.
pub fn connection(assistant: Assistant) -> Option<Connection> {
    credentials::load(&assistant.account()).and_then(|saved| serde_json::from_str(&saved).ok())
}

fn forget(assistant: Assistant) {
    if let Err(err) = credentials::delete(&assistant.account()) {
        tracing::warn!("forgetting {}'s token: {err}", assistant.name());
    }
}

/// Signing out: no assistant works here as whoever was signed in.
pub fn forget_all() {
    for assistant in Assistant::ALL {
        forget(assistant);
    }
}

/// What `main` runs instead of the window, when started as an assistant's
/// MCP server (`--mcp <assistant>`): its exit code.
pub fn run_from_args() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--mcp" {
            return Some(relay::serve(args.next().as_deref().and_then(Assistant::from_slug)));
        }
    }
    None
}

/// This program, as an assistant should start it: where it was installed
/// (an AppImage's own file, not where it's mounted while running).
fn program() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(path) = std::env::var_os("APPIMAGE") {
        return Some(path.into());
    }
    std::env::current_exe().ok()
}

/// What this computer is called, to name its tokens.
fn device_name() -> Option<String> {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok());
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string("/etc/hostname").ok().or_else(|| std::env::var("HOSTNAME").ok());
    name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty())
}

fn failed(message: impl Into<String>) -> HttpError {
    HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, message.into())
}

/// Connects `assistant`: adds SandHouse to its MCP servers, makes its token
/// and keeps it, and revokes the one it had before. The new token, for the
/// page's list, and what's left to do.
pub async fn connect(assistant: Assistant, access: TokenAccess) -> Result<(ApiToken, Setup), HttpError> {
    let program = program().ok_or_else(|| failed("Couldn't tell where this app is installed."))?;
    let setup = tokio::task::spawn_blocking(move || clients::add(assistant, &program))
        .await
        .map_err(|err| failed(err.to_string()))?
        .map_err(failed)?;
    let name = match device_name() {
        Some(device) => format!("{} on {device}", assistant.name()),
        None => format!("{} on this computer", assistant.name()),
    };
    let input = NewToken {
        name: name.chars().take(NewToken::MAX_NAME).collect::<String>().trim().to_owned(),
        access,
        boards: None,
        expires_in_days: None,
    };
    let made = api::tokens::create_token(input).await?;
    let before = connection(assistant);
    let kept = serde_json::to_string(&Connection { token_id: made.token.id, secret: made.secret })
        .map_err(|err| err.to_string())
        .and_then(|json| credentials::save(&assistant.account(), &json).map_err(|err| err.to_string()));
    if let Err(err) = kept {
        let _ = api::tokens::revoke_token(made.token.id).await;
        return Err(failed(format!("Couldn't keep its token in the system's keychain: {err}")));
    }
    if let Some(before) = before {
        // Gone already (revoked on the account page) is fine.
        let _ = api::tokens::revoke_token(before.token_id).await;
    }
    Ok((made.token, setup))
}

/// Disconnects `assistant`: takes SandHouse out of its MCP servers, and
/// revokes and forgets its token. The token revoked, if there was one.
pub async fn disconnect(assistant: Assistant) -> Result<Option<Uuid>, HttpError> {
    tokio::task::spawn_blocking(move || clients::remove(assistant))
        .await
        .map_err(|err| failed(err.to_string()))?
        .map_err(failed)?;
    let Some(connection) = connection(assistant) else { return Ok(None) };
    let _ = api::tokens::revoke_token(connection.token_id).await;
    forget(assistant);
    Ok(Some(connection.token_id))
}
