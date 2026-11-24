//! `/boards/<id>`: a board's overview. Its name, owner and members, Post on
//! Discover and Share (public boards only; see `share_hint`; in the header
//! bar for members, on the card for everyone else), Ask to join for
//! everyone else. Who's on it (`members::Members`, collapsed: the first
//! few, anyone asking to join, Invite, and a link to the members page)
//! sits in a column on the right where there's room, and under the rest
//! where there isn't. Members also get the next few meetings
//! (`meetings::ComingUp`, if the board's settings turn meetings on) and
//! cards for the board's chat and each of its project spaces, ending with a + to add one (`space_dialog.rs`). A guest
//! (on a board they started without signing in) also gets
//! `components::GuestNote`, saying how to keep it.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader,
    meetings::ComingUp,
    members::Members,
    space::{SpaceIcon, space_route},
    use_board,
};
use crate::{
    Route, address,
    components::{
        BackButton, BoardTile, DESCRIPTION_CHARS, GuestNote, JoinButton, PageMeta, ShareButton,
        icon::{self, Icon},
    },
    history::use_trail,
    pages::NewPostButton,
    shell::use_me,
};
use models::{
    board::{Board, JoinPolicy, Permission, Visibility},
    channel::ChannelKind,
    wiki,
};

/// What a member sees first: the board's head, then requests (for the
/// owner) and members, and where to go from here.
#[component]
pub fn BoardPage(id: Uuid) -> Element {
    let ctx = use_board();
    let board = ctx.board.read().clone();
    let guest = use_me().is_none() && board.membership.is_member();
    rsx! {
        // Like a space's: where it is, and what to do with the board.
        PaneHeader {
            actions: rsx! {
                BoardActions { board: board.clone(), guest }
            },
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                Icon { paths: icon::HOME, size: 16 }
                span { class: "wk-crumb-label", "Overview" }
            }
        }
        div { class: "bw-scroll",
            div { class: "board-page", BoardView { key: "{id}", board, in_head: true } }
        }
    }
}

/// The overview itself. Non-members get only this (from `BoardLayout`),
/// with Ask to join. `in_head`: the page's header bar has the board's
/// actions (`BoardActions`), so the card leaves them out.
#[component]
pub(super) fn BoardView(board: Board, #[props(default)] in_head: bool) -> Element {
    let owner = board.owner.display_name().to_owned();
    // On it without being signed in: a guest, on a board they started.
    let guest = use_me().is_none() && board.membership.is_member();
    let count = board.members.len();
    // A way back to where you came from (a post, the feed), but not for
    // moving around inside the board, nor when the board is where you
    // started.
    let trail = use_trail();
    let came_in =
        matches!(&*trail.prev.read(), Some(prev) if prev.board_id() != Some(board.id) && *prev != Route::Home {});
    // A guest's board has only them on it.
    let show_members = !board.hidden() && !guest;

    let joining = !board.membership.is_member();
    let acting = !in_head && (posting(&board) || share_hint(&board, guest).is_some());

    // Private boards show outsiders only a name, and aren't for results.
    let description = match board.description.trim() {
        "" => format!("{}, a board on SandHouse started by {owner}.", board.name),
        text => wiki::excerpt(text, DESCRIPTION_CHARS),
    };

    rsx! {
        // Inside the board, non-members see this whatever they opened, so
        // it's always the overview's address.
        PageMeta {
            title: "{board.name} · SandHouse",
            description,
            path: address(&Route::BoardPage { id: board.id }),
            image: board.look.image_url.clone(),
            noindex: board.visibility == Visibility::Private,
        }
        if came_in {
            BackButton { fallback: Route::discover() }
        }
        div { class: "board-overview",
            div { class: "board-overview-main",
                section { class: "card board-head",
                    BoardTile { id: board.id, name: board.name.clone(), size: 52, image: board.look.image_url.clone(), color: board.look.color }
                    div { class: "board-title",
                        h1 { "{board.name}" }
                        p { class: "board-sub",
                            if guest {
                                "Started by you"
                            } else {
                                "Started by "
                                Link { to: Route::Profile { handle: board.owner.handle() }, "{owner}" }
                                " · "
                                if count == 1 { "1 member" } else { "{count} members" }
                            }
                        }
                        if !board.description.is_empty() {
                            p { class: "board-description", "{board.description}" }
                        }
                    }
                    if acting || joining {
                        div { class: "board-head-actions",
                            if acting {
                                BoardActions { board: board.clone(), guest }
                            }
                            // Members are already here; the button is for everyone else.
                            if joining {
                                JoinButton {
                                    board_id: board.id,
                                    membership: board.membership,
                                    pending_count: 0,
                                    join_policy: board.join_policy.effective(board.visibility),
                                }
                            }
                        }
                    }
                }

                if guest {
                    GuestNote {}
                }

                if board.hidden() {
                    section { class: "card board-section board-private",
                        span { class: "board-private-icon", Icon { paths: icon::LOCK, size: 20 } }
                        div {
                            h2 { "This board is private" }
                            p { "Only its members can see who's on it and what's inside. If someone invites you, you'll find it in your inbox." }
                        }
                    }
                }

                if board.membership.is_member() {
                    if board.show_meetings {
                        ComingUp { id: board.id }
                    }
                    QuickLinks { id: board.id }
                }
            }
            if show_members {
                aside { class: "board-overview-side",
                    Members { key: "{board.id}", board: board.clone(), collapsed: true }
                }
            }
        }
    }
}

/// Post on Discover (for those whose role may, on a public board) and
/// Share: in the overview's header bar for members, on its card for
/// everyone else.
#[component]
fn BoardActions(board: Board, guest: bool) -> Element {
    rsx! {
        if posting(&board) {
            NewPostButton {
                board: board.id,
                class: "button button-ghost button-small wk-head-button",
                title: "Write a post about the board on Discover, so people can find it and ask to join",
                Icon { paths: icon::POSTS, size: 14 }
                span { class: "wk-head-label", "Post on Discover" }
            }
        }
        if let Some(hint) = share_hint(&board, guest) {
            ShareButton { route: Route::BoardPage { id: board.id }, title: board.name.clone(), hint }
        }
    }
}

/// Whether Post on Discover shows: telling Discover about the board, for
/// those whose role may, on a board Discover can show.
fn posting(board: &Board) -> bool {
    board.can(Permission::Post) && board.visibility == Visibility::Public
}

/// What the Share button says it does, or `None` where there's nothing to
/// share: a private board's link shows outsiders only that it's private,
/// and nobody gets on one without an invite (the members card's Invite), so it
/// has no Share; nor has a guest's board, which isn't anyone else's to
/// see until they sign in. A public board's link is for anyone, member or
/// not: what it lets them do is up to the board's join setting.
fn share_hint(board: &Board, guest: bool) -> Option<String> {
    if guest || board.visibility == Visibility::Private {
        return None;
    }
    Some(
        match board.join_policy.effective(board.visibility) {
            JoinPolicy::Open => "Share the board: anyone with the link can join",
            JoinPolicy::Request => "Share the board: people with the link can ask to join",
            JoinPolicy::Invite => {
                "Share the board: people with the link see this overview, but only those invited can join"
            }
        }
        .to_owned(),
    )
}

/// Where to go from the overview: the chat and each project space, as
/// cards, then a + for a new space for those who can add one.
#[component]
fn QuickLinks(id: Uuid) -> Element {
    let ctx = use_board();
    let (general, spaces) = {
        let nav = ctx.nav.read();
        (
            nav.channels.iter().find(|channel| channel.kind == ChannelKind::Text && channel.members.is_none()).cloned(),
            nav.spaces.clone(),
        )
    };
    rsx! {
        div { class: "board-quick",
            if let Some(channel) = general {
                Link { class: "card board-quick-card", to: Route::TextChannel { id, channel: channel.id },
                    span { class: "board-quick-icon", Icon { paths: icon::HASH } }
                    span { class: "board-quick-text",
                        strong { "Chat" }
                        span { "#{channel.name} and other text channels." }
                    }
                }
            }
            for space in spaces {
                Link { key: "{space.id}", class: "card board-quick-card", to: space_route(&space),
                    span { class: "board-quick-icon", SpaceIcon { kind: space.kind, emoji: space.emoji.clone(), size: 20 } }
                    span { class: "board-quick-text",
                        strong { "{space.title}" }
                        span {
                            if space.private { "Private · " }
                            if space.members.is_some() { "Chosen members · " }
                            "{space.kind.label()} · {space.summary()}"
                        }
                    }
                }
            }
            // Any member can add a private space.
            button {
                class: "board-quick-new",
                r#type: "button",
                title: "New project space",
                "aria-label": "New project space",
                onclick: move |_| ctx.dialog.open(None),
                span { class: "board-quick-plus", Icon { paths: icon::PLUS, size: 22 } }
                span { class: "board-quick-new-label", "New project space" }
            }
        }
    }
}
