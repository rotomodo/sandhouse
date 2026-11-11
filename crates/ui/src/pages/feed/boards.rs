//! Discover's Boards view (`?view=boards`): public boards you're not on,
//! nearest you first (`api::people::find_boards`). Each card opens the
//! board's overview, and has the way in (`JoinButton`).

use dioxus::prelude::*;

use super::FeedQuery;
use crate::{
    Route,
    components::{BoardTile, JoinButton, LoadError, Loading, LoadingBoundary},
    error_text,
};
use models::discovery::{FindBoards, ListedBoard};

/// The boards found. Only the list waits for them: the bar and heading
/// above are up already.
#[component]
pub(super) fn BoardsList(query: FeedQuery) -> Element {
    rsx! { LoadingBoundary { FoundBoards { query } } }
}

#[component]
fn FoundBoards(query: FeedQuery) -> Element {
    let loaded = {
        let query = query.clone();
        use_server_future(move || {
            let query = query.clone();
            async move {
                let text = Some(query.text.trim().to_owned()).filter(|text| !text.is_empty());
                api::people::find_boards(text).await.map_err(|err| error_text(&err))
            }
        })?
    };

    let FindBoards { boards, .. } = match &*loaded.read() {
        None => return rsx! { Loading {} },
        Some(Err(err)) => return rsx! { LoadError { what: "load boards", err } },
        Some(Ok(found)) => found.clone(),
    };

    if boards.is_empty() {
        let searched = query.is_filtered();
        return rsx! {
            div { class: "feed-empty",
                p { if searched { "No boards match that yet." } else { "No public boards yet." } }
                if searched {
                    Link { to: Route::Feed { query: FeedQuery { view: query.view, ..Default::default() } }, "Clear search" }
                } else {
                    Link { to: Route::NewBoard {}, "Start one" }
                }
            }
        };
    }
    rsx! {
        ul { class: "people-grid",
            for listed in boards {
                BoardCard { key: "{listed.board.id}", listed }
            }
        }
    }
}

/// A board to join: its tile, name, owner and members, what it's about,
/// and the way in.
#[component]
fn BoardCard(listed: ListedBoard) -> Element {
    let ListedBoard { board, description, owner, open_posts } = listed;
    let members = match board.member_count {
        1 => "1 member".to_owned(),
        n => format!("{n} members"),
    };
    rsx! {
        li { class: "person-card discover-board",
            Link { class: "person-who", to: Route::BoardPage { id: board.id },
                BoardTile { id: board.id, name: board.name.clone(), size: 44, image: board.image_url.clone(), color: board.color }
                span { class: "person-names",
                    span { class: "person-name", "{board.name}" }
                    span { class: "person-meta", "by {owner.display_name()} · {members}" }
                }
            }
            if !description.is_empty() {
                p { class: "person-bio", "{description}" }
            }
            div { class: "discover-board-foot",
                if open_posts > 0 {
                    span { class: "person-meta",
                        if open_posts == 1 { "1 open post" } else { "{open_posts} open posts" }
                    }
                }
                div { class: "discover-board-join",
                    JoinButton {
                        board_id: board.id,
                        membership: board.membership,
                        pending_count: board.pending_count,
                        join_policy: board.join_policy,
                    }
                }
            }
        }
    }
}
