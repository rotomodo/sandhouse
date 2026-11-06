//! Apps connected through OAuth: MCP clients like Claude that sent you here
//! to sign in and say what they may do, instead of you pasting a personal
//! access token (`models::token`). The server side is `backend::oauth`; see
//! docs/guides/mcp.md.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::token::{TokenAccess, TokenBoard};

/// What the consent page shows about a sign-in in progress.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConsentRequest {
    pub id: Uuid,
    /// What the app calls itself. Anyone can register an app under any
    /// name, so the page shows `redirect_host` beside it.
    pub client_name: String,
    /// Where it sends you back: a host name, or the scheme of an app on your
    /// computer (`cursor:`).
    pub redirect_host: String,
    /// It redirects to this computer (`localhost`, `127.0.0.1`): an app
    /// running here, which could be any program.
    pub redirect_is_local: bool,
    /// Whether it asked for write access; the page starts there.
    pub wants_write: bool,
}

/// An app you've connected, as your account page lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConnectedApp {
    /// The grant's id: what disconnecting it takes.
    pub id: Uuid,
    pub client_name: String,
    pub access: TokenAccess,
    /// `None` for all your boards.
    pub boards: Option<Vec<TokenBoard>>,
    pub connected_at: DateTime<Utc>,
    /// When it last used one of its tokens, if ever.
    pub last_used_at: Option<DateTime<Utc>>,
}

/// The scopes a client can ask for. What it gets is what you pick on the
/// consent page, whatever it asked.
pub const SCOPE_READ: &str = "mcp:read";
pub const SCOPE_WRITE: &str = "mcp:write";

/// The scope string a grant's tokens carry.
pub fn scope_for(access: TokenAccess) -> &'static str {
    match access {
        TokenAccess::Read => SCOPE_READ,
        TokenAccess::Write => "mcp:read mcp:write",
    }
}
