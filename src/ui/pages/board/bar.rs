//! What a board puts in the top bar for its members (`BoardBar`), in place
//! of search and Post: the faces of who else has it open, and a link to
//! share it.

use dioxus::prelude::*;

use crate::{
    api,
    ui::{
        Route,
        components::{
            Avatar, BoardBar,
            icon::{self, Icon},
        },
        sleep,
    },
};

use super::use_board;

/// Faces shown before the rest fold into "+N".
const MAX_FACES: usize = 4;

/// How long "Copied" shows, in milliseconds.
const COPIED_MS: u32 = 2_000;

#[component]
pub(super) fn BoardTopBar() -> Element {
    rsx! {
        BoardBar {
            ActivePeople {}
            InviteLink {}
        }
    }
}

/// Everyone else with the board open lately, overlapping, each linking to
/// their profile. Nothing when you're on your own: your face is already at
/// the end of the bar. Kept current by the side panel's poll
/// (`BoardCtx::fetch_nav`).
#[component]
fn ActivePeople() -> Element {
    let ctx = use_board();
    let me = use_server_future(api::current_user)?;
    let me = me.read().as_ref().and_then(|me| me.as_ref().ok()).and_then(Option::as_ref).map(|me| me.id);

    let others: Vec<_> = ctx.nav.read().active.iter().filter(|user| Some(user.id) != me).cloned().collect();
    if others.is_empty() {
        return rsx! {};
    }
    let label = match others.len() {
        1 => format!("{} is here", others[0].display_name()),
        n => format!("{n} others are here"),
    };
    let extra = others.len().saturating_sub(MAX_FACES);

    rsx! {
        div { class: "board-active", role: "group", "aria-label": "{label}",
            for user in others.into_iter().take(MAX_FACES) {
                Link {
                    key: "{user.id}",
                    class: "board-active-face",
                    to: Route::Profile { handle: user.handle() },
                    title: "{user.display_name()}",
                    "aria-label": "{user.display_name()}",
                    Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 28 }
                }
            }
            if extra > 0 {
                span { class: "board-active-more", title: "{label}", "+{extra}" }
            }
        }
    }
}

/// Where the copy button stands.
#[derive(Clone, Copy, PartialEq)]
enum CopyState {
    Idle,
    Copied,
    Failed,
}

/// Copies the board's link, to send to someone you'd like on it: it opens
/// on the board's overview, where they can ask to join.
#[component]
fn InviteLink() -> Element {
    let ctx = use_board();
    let mut state = use_signal(|| CopyState::Idle);
    let path = Route::BoardPage { id: ctx.id() }.to_string();

    let copy = move |_| {
        let path = path.clone();
        spawn(async move {
            let copied = document::eval(&format!(
                "await navigator.clipboard.writeText(location.origin + {path:?}); return true;"
            ))
            .join::<bool>()
            .await
            .is_ok();
            state.set(if copied { CopyState::Copied } else { CopyState::Failed });
            sleep(COPIED_MS).await;
            state.set(CopyState::Idle);
        });
    };

    let (label, paths) = match state() {
        CopyState::Idle => ("Copy an invite link to this board", icon::LINK),
        CopyState::Copied => ("Link copied", icon::CHECK),
        CopyState::Failed => ("Couldn't copy the link; copy it from the address bar instead", icon::LINK),
    };

    rsx! {
        button {
            class: if state() == CopyState::Copied { "nav-icon nav-icon-done" } else { "nav-icon" },
            r#type: "button",
            title: label,
            "aria-label": label,
            onclick: copy,
            Icon { paths }
        }
    }
}
