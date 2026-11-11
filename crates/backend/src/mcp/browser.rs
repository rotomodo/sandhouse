//! The MCP tools for agents in the browser (WebMCP): the website registers
//! each tool with the browser (`ui::webmcp`), and an agent's call comes
//! here as a JSON-RPC `tools/call`, with the session cookie in place of a
//! token.
//!
//! It's the same server and the same checks as `/mcp`, so the board's MCP
//! switch and the role's `mcp.read` / `mcp.write` hold exactly as they do
//! for a token: the session counts as a read-and-write token for all the
//! user's boards, and the board and role decide the rest
//! (`Actor::reach_through_mcp`, `Actor::allow`). Hiding a tool in the page
//! would be no check at all; refusing it here is.
//!
//! Only our own pages may call it: the request must say it comes from our
//! origin (`Origin`, and `Sec-Fetch-Site` where the browser sends it) and
//! be JSON, which a page elsewhere can't send without a CORS preflight we
//! never answer.

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};

use super::{respond, same_origin};
use crate::{auth::session::MaybeBoardUser, db::api_tokens::Bearer, state::AppState};
use models::token::TokenAccess;

/// Where the website's WebMCP tools send their calls.
pub(super) const PATH: &str = "/api/webmcp";

pub(super) async fn handle(
    State(state): State<AppState>,
    MaybeBoardUser(user): MaybeBoardUser,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !from_our_pages(&headers, &state.public_url) {
        return (StatusCode::FORBIDDEN, "only SandHouse's own pages can call this").into_response();
    }
    let Some(user) = user else {
        return (StatusCode::UNAUTHORIZED, "sign in to SandHouse").into_response();
    };
    let bearer = Bearer {
        token_id: None,
        user_id: user.id,
        access: TokenAccess::Write,
        boards: None,
        // As in the app: a guest is alone on their own boards.
        verified: user.email_verified || user.is_guest,
    };
    respond(&state, &bearer, &body).await
}

/// Whether the request came from a page of ours, as JSON.
fn from_our_pages(headers: &HeaderMap, public_url: &str) -> bool {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let origin = header(header::ORIGIN.as_str()).is_some_and(|origin| same_origin(origin, public_url));
    let site = header("sec-fetch-site").is_none_or(|site| site == "same-origin");
    let json = header(header::CONTENT_TYPE.as_str()).is_some_and(|kind| kind.starts_with("application/json"));
    origin && site && json
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(*name, HeaderValue::from_static(value));
        }
        headers
    }

    const SITE: &str = "https://sandhouse.app";

    #[test]
    fn only_json_from_our_own_pages_gets_in() {
        let ours = [("origin", SITE), ("content-type", "application/json"), ("sec-fetch-site", "same-origin")];
        assert!(from_our_pages(&headers(&ours), SITE));
        // Older browsers don't send Sec-Fetch-Site.
        assert!(from_our_pages(&headers(&ours[..2]), SITE));
        // No origin: not a page (MCP clients use /mcp, with a token).
        assert!(!from_our_pages(&headers(&ours[1..]), SITE));
        assert!(!from_our_pages(
            &headers(&[("origin", "https://evil.example"), ("content-type", "application/json")]),
            SITE
        ));
        // A form elsewhere can post text/plain without asking first.
        assert!(!from_our_pages(&headers(&[("origin", SITE), ("content-type", "text/plain")]), SITE));
        assert!(!from_our_pages(
            &headers(&[("origin", SITE), ("content-type", "application/json"), ("sec-fetch-site", "cross-site")]),
            SITE
        ));
    }
}
