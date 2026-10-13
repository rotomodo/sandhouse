//! `/boards/<id>`: a board. For now its name, owner and members, Ask to join
//! for everyone else, and for the owner, the requests waiting on them. For
//! members its name opens a list of their other boards, the phone's stand-in
//! for the rail (see `ui::shell`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::{
        board::{Board, JoinRequest},
        user::PublicUser,
    },
    ui::{
        Route,
        components::{
            Avatar, BoardTile, Footer, JoinButton, TopBar, ago,
            icon::{self, Icon},
        },
        error_text,
        pages::FeedQuery,
        shell::use_my_boards,
    },
};

#[component]
pub fn BoardPage(id: Uuid) -> Element {
    // Rendered on the server, so a shared link arrives filled in.
    let board = use_server_future(use_reactive!(|id| async move {
        api::boards::get_board(id).await.map_err(|err| (err.status == StatusCode::NOT_FOUND, error_text(&err)))
    }))?;

    let body = match &*board.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err((true, _))) => rsx! {
            document::Title { "No such board · SandHouse" }
            div { class: "feed-empty",
                p { "There's no board here. It may have been deleted." }
                Link { to: Route::Feed { query: FeedQuery::default() }, "Back to the feed" }
            }
        },
        Some(Err((_, err))) => rsx! { p { class: "feed-note feed-error", "Couldn't load this board: {err}" } },
        Some(Ok(board)) => rsx! { BoardView { key: "{board.id}", board: board.clone() } },
    };

    rsx! {
        TopBar { query: FeedQuery::default() }
        main { class: "board-page", {body} }
        Footer {}
    }
}

#[component]
fn BoardView(board: Board) -> Element {
    // Members and requests change as the owner answers requests.
    let mut members = use_signal(|| board.members.clone());
    let mut requests = use_signal(|| board.requests.clone());
    let owner = board.owner.display_name().to_owned();
    let count = members.read().len();
    let my_boards = use_my_boards();

    // Opening it made it the board to come back to (see `get_board`).
    let (id, member) = (board.id, board.membership.is_member());
    use_effect(move || {
        if member {
            my_boards.visited(id);
        }
    });

    let answered = move |(request, accepted): (JoinRequest, bool)| {
        requests.write().retain(|r| r.user.id != request.user.id);
        if accepted {
            members.write().push(request.user);
        }
        // The rail's count of who's waiting.
        my_boards.refresh();
    };

    rsx! {
        document::Title { "{board.name} · SandHouse" }
        section { class: "card board-head",
            BoardTile { id: board.id, name: board.name.clone(), size: 52 }
            div { class: "board-title",
                if member {
                    BoardSwitcher { id: board.id, name: board.name.clone() }
                } else {
                    h1 { "{board.name}" }
                }
                p { class: "board-sub",
                    "Started by "
                    Link { to: Route::Profile { handle: board.owner.handle() }, "{owner}" }
                    " · "
                    if count == 1 { "1 member" } else { "{count} members" }
                }
            }
            // Members are already here; the button is for everyone else.
            if !board.membership.is_member() {
                div { class: "board-head-actions",
                    JoinButton { board_id: board.id, membership: board.membership, pending_count: 0 }
                }
            }
        }

        if !requests.read().is_empty() {
            section { class: "card board-section",
                h2 { "Asking to join" }
                ul { class: "board-people",
                    for request in requests() {
                        li { key: "{request.user.id}",
                            RequestRow { board_id: board.id, request, onanswer: answered }
                        }
                    }
                }
            }
        }

        section { class: "card board-section",
            h2 { "Members" }
            ul { class: "board-people",
                for member in members() {
                    li { key: "{member.id}",
                        MemberRow { is_owner: member.id == board.owner.id, user: member }
                    }
                }
            }
        }

        if board.membership.is_member() {
            p { class: "board-soon", "Tasks, updates and chat for the board are on their way." }
        }
    }
}

#[component]
fn MemberRow(user: PublicUser, is_owner: bool) -> Element {
    let name = user.display_name().to_owned();
    rsx! {
        Link { class: "board-person", to: Route::Profile { handle: user.handle() },
            Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 32 }
            span { class: "board-person-name", "{name}" }
            if is_owner {
                span { class: "board-role", "Owner" }
            }
        }
    }
}

#[component]
fn RequestRow(board_id: Uuid, request: JoinRequest, onanswer: EventHandler<(JoinRequest, bool)>) -> Element {
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let name = request.user.display_name().to_owned();
    let member = request.user.id;
    let answered = request.clone();

    let answer = move |accept: bool| {
        let request = answered.clone();
        busy.set(true);
        spawn(async move {
            let result = match accept {
                true => api::boards::accept_member(board_id, member).await,
                false => api::boards::decline_member(board_id, member).await,
            };
            match result {
                Ok(()) => onanswer.call((request, accept)),
                Err(err) => {
                    error.set(Some(error_text(&err)));
                    busy.set(false);
                }
            }
        });
    };
    let mut accept = answer.clone();
    let mut decline = answer;

    rsx! {
        div { class: "board-person",
            Link { class: "board-person-link", to: Route::Profile { handle: request.user.handle() },
                Avatar { user_id: request.user.id, url: request.user.avatar_url.clone(), size: 32 }
                span { class: "board-person-name", "{name}" }
            }
            span { class: "board-when", "{ago(request.requested_at)}" }
            button { class: "button button-primary button-small", r#type: "button", disabled: busy(),
                onclick: move |_| accept(true), "Let in"
            }
            button { class: "button button-ghost button-small", r#type: "button", disabled: busy(),
                title: "They won't be told.",
                onclick: move |_| decline(false), "Decline"
            }
        }
        if let Some(err) = error() {
            p { class: "form-error", role: "alert", "{err}" }
        }
    }
}

/// The board's name, which opens a menu of your boards: a `details`, so it
/// works before the wasm has loaded.
#[component]
fn BoardSwitcher(id: Uuid, name: String) -> Element {
    let my_boards = use_my_boards();
    let boards = my_boards.boards.read().as_ref().map(|mine| mine.boards.clone()).unwrap_or_default();

    rsx! {
        details { class: "board-switch",
            summary { "aria-label": "{name}: switch board",
                h1 { "{name}" }
                Icon { paths: icon::CHEVRON_DOWN }
            }
            div { class: "board-switch-menu",
                p { class: "board-switch-label", "Your boards" }
                for board in boards {
                    Link {
                        key: "{board.id}",
                        class: if board.id == id { "board-switch-item board-switch-item-on" } else { "board-switch-item" },
                        to: Route::BoardPage { id: board.id },
                        BoardTile { id: board.id, name: board.name.clone(), size: 24 }
                        span { class: "board-switch-name", "{board.name}" }
                        if board.pending_count > 0 {
                            span { class: "dm-count", "{board.pending_count}" }
                        }
                    }
                }
                div { class: "board-switch-sep" }
                Link { class: "board-switch-item", to: Route::Boards {},
                    Icon { paths: icon::GRID, size: 18 }
                    span { class: "board-switch-name", "All boards" }
                }
                Link { class: "board-switch-item", to: Route::NewBoard {},
                    Icon { paths: icon::PLUS, size: 18 }
                    span { class: "board-switch-name", "Start a board" }
                }
            }
        }
    }
}
