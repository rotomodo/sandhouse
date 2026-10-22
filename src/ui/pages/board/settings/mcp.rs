//! The MCP tab: whether AI assistants and other tools (MCP clients) may
//! work in the board for its members, which roles may use it and how, and
//! how to connect one (docs/guides/mcp.md). Off until turned on here; who
//! may do what through it is the roles' `mcp.read` and `mcp.write`, set in
//! the Roles tab.

use dioxus::prelude::*;

use super::{Notice, use_settings};
use crate::{
    api,
    models::board::{Permission, Permissions},
    ui::{
        Route,
        components::icon::{self, Icon},
        error_text,
        pages::board::use_board,
    },
};

#[component]
pub(super) fn Mcp() -> Element {
    rsx! {
        Switch {}
        WhoCan {}
        Connect {}
    }
}

/// Turning it on and off.
#[component]
fn Switch() -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let board = ctx.id();
    let mut enabled = use_signal(|| shared.settings.peek().mcp_enabled);
    let mut error = use_signal(|| None::<String>);
    let mut saved = use_signal(|| None::<String>);

    let toggle = move |event: FormEvent| {
        let on = event.checked();
        enabled.set(on);
        error.set(None);
        saved.set(None);
        spawn(async move {
            match api::boards::set_mcp_enabled(board, on).await {
                Ok(()) => {
                    shared.reload();
                    saved.set(Some(if on { "MCP is on for this board." } else { "MCP is off: no tool can reach this board." }.into()));
                }
                Err(err) => {
                    enabled.set(!on);
                    error.set(Some(format!("Couldn't change that: {}", error_text(&err))));
                }
            }
        });
    };

    rsx! {
        section { class: "card settings-section",
            h2 { "MCP" }
            p { class: "settings-hint",
                "MCP (the Model Context Protocol) lets an AI assistant, like Claude, or another tool work in this board for a member: "
                "read and write pages and wiki entries, add and update work items, make flash card decks and add spaces. "
                "Each member connects their own, with a token from their account, and it can only do what their role allows."
            }
            label { class: "settings-check",
                input { r#type: "checkbox", checked: enabled(), onchange: toggle }
                span {
                    strong { "Let members use MCP in this board" }
                    " Off by default. Turning it off cuts every tool off at once; their tokens keep working on other boards."
                }
            }
            Notice { saved, error }
        }
    }
}

/// What MCP lets someone in a role do, in words.
fn mcp_level(permissions: Permissions) -> (&'static str, &'static str) {
    match (permissions.has(Permission::McpRead), permissions.has(Permission::McpWrite)) {
        (true, true) => ("Read and write", "bs-mcp-write"),
        (true, false) => ("Read only", "bs-mcp-read"),
        _ => ("No access", "bs-mcp-none"),
    }
}

/// Each role, and what MCP lets it do.
#[component]
fn WhoCan() -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let settings = shared.settings.read();
    let mut rows: Vec<(String, Permissions, i64)> = settings
        .builtin_roles
        .iter()
        .map(|role| (role.role.label().to_owned(), role.permissions, role.member_count))
        .collect();
    rows.extend(settings.custom_roles.iter().map(|role| (role.name.clone(), role.permissions, role.member_count)));

    rsx! {
        section { class: "card settings-section",
            h2 { "Who can use it" }
            p { class: "settings-hint",
                "Through MCP, a member can do what their role allows and no more: writing still needs \"{Permission::Edit.label()}\", trashing needs \"{Permission::Delete.label()}\", and so on. "
                "On top of that, a role needs \"{Permission::McpRead.label()}\" to use MCP at all and \"{Permission::McpWrite.label()}\" to change anything. "
                "Collaborators and up have both to start with; viewers have neither."
            }
            ul { class: "bs-mcp-roles",
                for (name, permissions, members) in rows {
                    {
                        let (level, class) = mcp_level(permissions);
                        rsx! {
                            li { key: "{name}", class: "bs-mcp-role",
                                span { class: "bs-mcp-role-name",
                                    strong { "{name}" }
                                    span { class: "settings-hint", if members == 1 { " 1 member" } else { " {members} members" } }
                                }
                                span { class: "bs-mcp-level {class}", "{level}" }
                            }
                        }
                    }
                }
            }
            Link {
                class: "button button-ghost button-small",
                to: Route::BoardSettingsPage { id: ctx.id(), tab: "roles".into() },
                Icon { paths: icon::SHIELD, size: 14 }
                "Change in Roles and permissions"
            }
        }
    }
}

/// How a member connects a tool.
#[component]
fn Connect() -> Element {
    let url = use_resource(|| async { api::tokens::mcp_url().await.unwrap_or_else(|_| "/mcp".into()) });
    let url = url.read().clone().unwrap_or_else(|| "…/mcp".into());
    rsx! {
        section { class: "card settings-section",
            h2 { "Connecting a tool" }
            ol { class: "bs-mcp-steps",
                li {
                    "Each member makes a token under "
                    Link { to: Route::AccessTokens {}, "Account → Access tokens" }
                    ", read only or read and write, for all their boards or just some."
                }
                li {
                    "They add the server to their tool with the token. For Claude Code:"
                    pre { class: "token-code",
                        code { "claude mcp add --transport http sandhouse {url} --header \"Authorization: Bearer <token>\"" }
                    }
                }
                li { "The tool starts with list_boards, which says what it can do on each board." }
            }
            Link { class: "button button-ghost button-small", to: Route::AccessTokens {},
                Icon { paths: icon::KEY, size: 14 }
                "Your access tokens"
            }
        }
    }
}
