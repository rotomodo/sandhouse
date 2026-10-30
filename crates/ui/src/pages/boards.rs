//! `/boards`: every board you're on. Where the Boards button goes before
//! you've opened one, and the board page's "All boards". Signed out, it's
//! the boards this browser started (`components::GuestNote`), or a way to
//! start one.

use dioxus::prelude::*;

use models::board::{BoardSummary, Membership};
use crate::{
    Route,
    components::{BoardTile, Footer, GuestNote, NewBoardLink, TopBar},
    shell::{use_me, use_my_boards},
};

#[component]
pub fn Boards() -> Element {
    let state = use_my_boards();
    let signed_out = use_me().is_none();
    // The shell loaded the list with the page; boards made or joined since
    // (in this tab or another) show up on a fresh look.
    use_effect(move || state.refresh());

    // The empty state has its own, bigger button.
    let has_boards = state
        .boards
        .read()
        .as_ref()
        .is_some_and(|mine| !mine.boards.is_empty());
    let body = match &*state.boards.read() {
        // Signed out, with no boards started here yet.
        None => rsx! {
            div { class: "card boards-empty",
                h2 { "Start a board" }
                p {
                    "A board is a place to collaborate: take notes, assign tasks, and more. You can start one "
                    "without an account, and sign in later to keep it."
                }
                div { class: "boards-empty-actions",
                    NewBoardLink { class: "button button-primary", "Start a board" }
                    Link { class: "button button-ghost", to: Route::sign_in(), "Sign in" }
                }
            }
        },
        Some(mine) if mine.boards.is_empty() => rsx! {
            div { class: "card boards-empty",
                h2 { "No boards yet" }
                p {
                    "A board is a place to collaborate: take notes, assign tasks, and more. Start one for "
                    "something you're making, or ask to join someone else's."
                }
                div { class: "boards-empty-actions",
                    NewBoardLink { class: "button button-primary", "Start a board" }
                    Link { class: "button button-ghost", to: Route::discover(), "Find a board to join" }
                }
            }
        },
        Some(mine) => rsx! {
            ul { class: "boards-grid",
                for board in mine.boards.clone() {
                    li { key: "{board.id}", BoardCard { board } }
                }
            }
        },
    };

    rsx! {
        document::Title { "Your boards · SandHouse" }
        TopBar {}
        main { class: "boards-page",
            div { class: "boards-head",
                h1 { "Your boards" }
                if has_boards {
                    NewBoardLink { class: "button button-ghost button-small", "Start a board" }
                }
            }
            if signed_out && has_boards {
                GuestNote {}
            }
            {body}
        }
        Footer {}
    }
}

#[component]
fn BoardCard(board: BoardSummary) -> Element {
    let role = if board.membership == Membership::Owner {
        "Owner"
    } else {
        "Member"
    };
    rsx! {
        Link { class: "card board-card", to: Route::BoardPage { id: board.id },
            BoardTile { id: board.id, name: board.name.clone(), size: 44, image: board.image_url.clone(), color: board.color }
            div { class: "board-card-text",
                h2 { "{board.name}" }
                p { class: "board-card-sub",
                    "{role} · "
                    if board.member_count == 1 { "1 member" } else { "{board.member_count} members" }
                }
            }
            if board.pending_count > 0 {
                span { class: "board-card-pending",
                    if board.pending_count == 1 { "1 asking to join" } else { "{board.pending_count} asking to join" }
                }
            }
        }
    }
}
