//! `/invite/<code>`: where an invite link or invite email leads
//! (`models::invite`). It shows the board and who asked, then Join, or for
//! someone signed out, Sign in or Create an account, which come back here
//! once done (`backend::routes::invites`). Those links are plain ones, so
//! they work before the wasm has loaded.

use dioxus::prelude::*;

use crate::{
    Route,
    cache::use_reloaded,
    components::{BoardTile, ErrorLine, Loading, LoadingBoundary, PageMeta, not_found, use_mutation},
    shell::{use_enter_board, use_me},
};
use models::invite::InvitePreview;

#[component]
pub fn InvitePage(code: String) -> Element {
    rsx! {
        PageMeta {
            title: "You're invited · SandHouse",
            path: Route::InvitePage { code: code.clone() }.to_string(),
            noindex: true,
        }
        main { class: "auth invite-page",
            LoadingBoundary { Loader { code } }
        }
    }
}

#[component]
fn Loader(code: String) -> Element {
    let Some(loaded) =
        use_reloaded(use_reactive!(|code| async move { api::invites::invite_preview(code).await.map_err(not_found) }))?
    else {
        return rsx! { Loading {} };
    };
    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Ok(invite)) => rsx! { Invite { code: code.clone(), invite: invite.clone() } },
        Some(Err((gone, err))) => rsx! {
            h1 { class: "auth-title", "This invite doesn't work" }
            if *gone {
                p { class: "auth-lead", "It has expired or was already used. Ask whoever sent it for a new one." }
            } else {
                p { class: "form-error", role: "alert", "Couldn't open the invite: {err}" }
            }
            p { class: "auth-switch", Link { to: Route::discover(), "Find boards on Discover" } }
        },
    }
}

#[component]
fn Invite(code: String, invite: InvitePreview) -> Element {
    let signed_in = use_me().is_some();
    let joining = use_mutation();
    let enter = use_enter_board();
    let board = invite.board;
    let members =
        if invite.member_count == 1 { "1 member".to_owned() } else { format!("{} members", invite.member_count) };

    let join = {
        let code = code.clone();
        move |_| joining.run_as("join", api::invites::join_by_invite(code.clone()), move |id| enter.enter(id))
    };

    rsx! {
        document::Title { "Join {invite.name} · SandHouse" }
        div { class: "invite-board",
            BoardTile { id: board, name: invite.name.clone(), size: 64, image: invite.image_url.clone(), color: invite.color }
            if let Some(by) = &invite.invited_by {
                p { class: "auth-lead",
                    Link { to: Route::Profile { handle: by.handle() }, "{by.display_name()}" }
                    " invited you to join"
                }
            } else {
                p { class: "auth-lead", "You're invited to join" }
            }
            h1 { class: "auth-title", "{invite.name}" }
            p { class: "invite-members", "{members}" }
            if !invite.description.is_empty() {
                p { class: "invite-description", "{invite.description}" }
            }
        }
        if invite.membership.is_member() {
            Link { class: "button button-primary auth-submit", to: Route::BoardPage { id: board }, "Open the board" }
            p { class: "auth-switch", "You're on it already." }
        } else if signed_in {
            button { class: "button button-primary auth-submit", r#type: "button", disabled: joining.busy(), onclick: join,
                if joining.busy() { "Joining…" } else { "Join the board" }
            }
            ErrorLine { error: joining.error() }
        } else {
            a { class: "button button-primary auth-submit", href: "/api/invites/{code}/sign-in", "Sign in to join" }
            p { class: "auth-switch",
                "New to SandHouse? "
                a { href: "/api/invites/{code}/sign-up", "Create an account" }
            }
        }
    }
}
