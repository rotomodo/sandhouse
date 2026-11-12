use dioxus::prelude::*;
use uuid::Uuid;

use models::board::{JoinPolicy, Membership};
use crate::{
    Route,
    components::{ErrorLine, use_mutation},
    error_text,
    shell::use_enter_board,
};

/// Ask to join a board (or, where anyone can, join it), or take the
/// request back; an invite-only board just says so. Joining straight in
/// (an open board, or one you'd been invited to) takes you to its page.
/// Members get a link to the board instead; owners, a link with how many
/// are waiting. Signed out, a click goes to sign in.
#[component]
pub fn JoinButton(
    board_id: Uuid,
    membership: Membership,
    pending_count: i64,
    /// How people get on it, private boards counting as invite only.
    #[props(default)]
    join_policy: JoinPolicy,
) -> Element {
    // What the last click left it at; until then, what was loaded.
    let mut changed = use_signal(|| None::<Membership>);
    let action = use_mutation();
    let status = changed().unwrap_or(membership);
    let enter = use_enter_board();

    let act = move |join: bool| {
        let call = async move {
            match join {
                true => api::boards::join_board(board_id).await,
                false => api::boards::leave_board(board_id).await,
            }
        };
        let done = move |status: Membership| {
            changed.set(Some(status));
            if status == Membership::Member {
                enter.enter(board_id);
            }
        };
        action.run_with(call, done, |err| {
            // Signed out: sign in, rather than an error.
            if err.status == StatusCode::UNAUTHORIZED {
                navigator().push(Route::sign_in());
                return None;
            }
            Some(error_text(&err))
        });
    };
    let busy = action.busy();

    let board = Route::BoardPage { id: board_id };
    rsx! {
        match status {
            Membership::None if join_policy == JoinPolicy::Invite => rsx! {
                span { class: "join-invite-only", title: "Only people invited can join this board.", "Invite only" }
            },
            Membership::None => rsx! {
                button { class: "button button-primary button-small", r#type: "button", disabled: busy,
                    onclick: move |_| act(true),
                    if join_policy == JoinPolicy::Open { "Join" } else { "Ask to join" }
                }
            },
            Membership::Requested => rsx! {
                button { class: "button button-ghost button-small", r#type: "button", disabled: busy,
                    title: "You asked to join. Click to take it back.",
                    onclick: move |_| act(false), "✓ Requested"
                }
            },
            Membership::Member => rsx! {
                Link { class: "button button-ghost button-small", to: board, "Open board" }
            },
            Membership::Owner if pending_count > 0 => rsx! {
                Link { class: "button button-primary button-small", to: board,
                    if pending_count == 1 { "1 request to join" } else { "{pending_count} requests to join" }
                }
            },
            Membership::Owner => rsx! {
                Link { class: "button button-ghost button-small", to: board, "Open board" }
            },
        }
        ErrorLine { error: action.error(), class: "form-error join-error", inline: true }
    }
}
