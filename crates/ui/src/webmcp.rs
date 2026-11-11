//! WebMCP: the website offers its MCP tools to an agent in the browser
//! (`webmcp.js`), for whoever's signed in, while they are. The calls go
//! through `/api/webmcp` (`backend::mcp::browser`), which checks the board's
//! MCP switch and the role's MCP permissions on the server, as `/mcp` does
//! for a token. Not in the apps: their web views have no agent.

use dioxus::prelude::*;

/// Registers the tools on mount and takes them away on unmount. Keyed by
/// the user, so another account gets its own.
#[component]
pub(crate) fn WebMcp() -> Element {
    #[cfg(not(feature = "native"))]
    {
        use_effect(|| {
            document::eval(include_str!("webmcp.js"));
        });
        use_drop(|| {
            document::eval("window.__sandhouseWebMcp?.abort(); delete window.__sandhouseWebMcp;");
        });
    }
    rsx! {}
}
