//! `/boards/<id>/…`: inside a board. Plane's project sidebar crossed with a
//! Discord server's channel list, down the left beside the rail (see
//! `ui::shell`), and whatever's open filling the rest:
//!
//! - `/boards/<id>`: the overview (`overview.rs`): members, requests, and
//!   cards to the rest.
//! - `/boards/<id>/c/<channel>`: a text channel (`channel.rs`).
//! - `/boards/<id>/v/<channel>`: a voice channel (`voice.rs`), presence
//!   only for now.
//! - `/boards/<id>/items[?layout=kanban]`: work items as a list or a
//!   kanban (`work_items.rs`); `/items/<number>` is one (`work_item.rs`).
//! - `/boards/<id>/pages`: the board's pages (`wiki.rs`); `/pages/<id>` is
//!   one, to read and edit (`wiki_page.rs`), and `/pages/trash` the ones
//!   in the trash (`wiki_trash.rs`).
//!
//! The board and its side panel's contents (`BoardNav`) are loaded once by
//! the layout and shared (`BoardCtx`), so moving between channels, items and
//! pages doesn't reload them; who's in voice and who's active (the faces
//! in the top bar, `bar.rs`) are refetched every so often, since there's
//! no push yet. Non-members only ever get the overview, with
//! Ask to join.
//!
//! On phones there's no room for both: the overview shows the side panel
//! above it, and everything else fills the screen with a way back
//! (`PaneHeader`).

use dioxus::prelude::*;
use uuid::Uuid;

mod bar;
mod channel;
mod overview;
mod voice;
mod wiki;
mod page_actions;
mod wiki_page;
mod wiki_trash;
mod work_item;
mod work_items;

pub use channel::TextChannel;
pub use overview::BoardPage;
pub use voice::VoiceChannel;
pub use wiki::Wiki;
pub use wiki_page::WikiPage;
pub use wiki_trash::WikiTrash;
pub use work_item::WorkItemPage;
pub use work_items::WorkItems;

use bar::BoardTopBar;
use page_actions::{PageActions, RenameField};
use overview::BoardView;

use crate::{
    api,
    models::{
        board::{Board, BoardNav, Membership},
        channel::{Channel, ChannelKind},
        page::PageSummary,
    },
    ui::{
        Route,
        components::{
            Avatar, BoardTile, Footer, TopBar,
            icon::{self, Icon},
        },
        error_text,
        pages::FeedQuery,
        shell::use_my_boards,
        sleep,
        voice::use_voice,
    },
};

/// How often the side panel checks who's in voice (and for new channels
/// and pages), and the top bar who's active, in milliseconds. Well inside
/// `ACTIVE_TIMEOUT_SECS`, since fetching is what keeps you active.
const NAV_POLL_MS: u32 = 10_000;

/// The open board and its side panel's contents, for everything inside it.
/// Only exists for members.
#[derive(Clone, Copy)]
pub(crate) struct BoardCtx {
    pub board: Signal<Board>,
    pub nav: Signal<BoardNav>,
}

impl BoardCtx {
    pub fn id(self) -> Uuid {
        self.board.read().id
    }

    pub fn is_owner(self) -> bool {
        self.board.read().membership == Membership::Owner
    }

    /// Refetches the side panel's contents, after something that changes
    /// them: a channel or page added, renamed or removed.
    pub fn refresh_nav(self) {
        spawn(self.fetch_nav());
    }

    /// `refresh_nav`, for callers that wait on it.
    pub async fn fetch_nav(self) {
        let mut nav = self.nav;
        let id = self.board.peek().id;
        if let Ok(fresh) = api::boards::board_nav(id).await
            && *nav.peek() != fresh
        {
            nav.set(fresh);
        }
    }

    /// One of the board's channels, as the side panel has it.
    pub fn channel(self, id: Uuid) -> Option<Channel> {
        self.nav.read().channels.iter().find(|channel| channel.id == id).cloned()
    }
}

pub(crate) fn use_board() -> BoardCtx {
    use_context()
}

/// Adds an untitled page (under `parent`, if given) and opens it, for the
/// side panel's and the pages list's "New page".
pub(crate) async fn new_page(ctx: BoardCtx, parent: Option<Uuid>) -> Result<(), String> {
    let board = ctx.id();
    let page = api::pages::create_page(board, parent, String::new()).await.map_err(|err| error_text(&err))?;
    ctx.fetch_nav().await;
    navigator().push(Route::WikiPage { id: board, page });
    Ok(())
}

#[component]
pub fn BoardLayout(id: Uuid) -> Element {
    // Rendered on the server, so a shared link arrives filled in.
    let loaded = use_server_future(use_reactive!(|id| async move {
        let board = api::boards::get_board(id)
            .await
            .map_err(|err| (err.status == StatusCode::NOT_FOUND, error_text(&err)))?;
        let nav = match board.membership.is_member() {
            true => Some(api::boards::board_nav(id).await.map_err(|err| (false, error_text(&err)))?),
            false => None,
        };
        Ok::<_, (bool, String)>((board, nav))
    }))?;

    // Members get the board's own top bar (`BoardFrame`); everyone else the
    // usual one.
    match &*loaded.read() {
        None => rsx! {
            TopBar { query: FeedQuery::default() }
            p { class: "feed-note", "Loading…" }
        },
        Some(Err((true, _))) => rsx! {
            TopBar { query: FeedQuery::default() }
            document::Title { "No such board · SandHouse" }
            main { class: "board-page",
                div { class: "feed-empty",
                    p { "There's no board here. It may have been deleted." }
                    Link { to: Route::Feed { query: FeedQuery::default() }, "Back to the feed" }
                }
            }
        },
        Some(Err((_, err))) => rsx! {
            TopBar { query: FeedQuery::default() }
            p { class: "feed-note feed-error", "Couldn't load this board: {err}" }
        },
        // Keyed, so moving to another board starts fresh.
        Some(Ok((board, Some(nav)))) => rsx! {
            BoardFrame { key: "{board.id}", board: board.clone(), nav: nav.clone() }
        },
        Some(Ok((board, None))) => rsx! {
            TopBar { query: FeedQuery::default() }
            main { class: "board-page", BoardView { key: "{board.id}", board: board.clone() } }
            Footer {}
        },
    }
}

/// A member's view: the side panel and what's open.
#[component]
fn BoardFrame(board: Board, nav: BoardNav) -> Element {
    let board = use_signal(|| board);
    let nav = use_signal(|| nav);
    let ctx = use_context_provider(|| BoardCtx { board, nav });
    let my_boards = use_my_boards();
    let voice = use_voice();

    // Opening it made it the board to come back to (see `get_board`).
    let id = board.peek().id;
    use_effect(move || my_boards.visited(id));

    // Who's in voice: straight after you join or leave, and every so often
    // for everyone else.
    use_effect(move || {
        let _ = voice.changed.read();
        ctx.refresh_nav();
    });
    use_future(move || async move {
        loop {
            sleep(NAV_POLL_MS).await;
            ctx.fetch_nav().await;
        }
    });

    let route = use_route::<Route>();
    let view = if matches!(route, Route::BoardPage { .. }) { "overview" } else { "pane" };

    rsx! {
        BoardTopBar {}
        div { class: "bw", "data-view": view,
            BoardSidebar {}
            main { class: "bw-main",
                // Panes load their own data; while one does, only the pane
                // waits, not the whole app (the root boundary blanks it all).
                SuspenseBoundary {
                    fallback: |_| rsx! {
                        div { class: "bw-scroll", p { class: "feed-note", "Loading…" } }
                    },
                    Outlet::<Route> {}
                }
            }
        }
    }
}

/// The bar along the top of what's open, Plane style: where you are on the
/// left (`children`, usually a few `span`s and links), actions on the right.
/// On phones it starts with a way back to the overview, where the side panel
/// is.
#[component]
pub(crate) fn PaneHeader(children: Element, actions: Option<Element>) -> Element {
    let ctx = use_board();
    let id = ctx.id();
    rsx! {
        header { class: "bw-head",
            Link { class: "bw-back", to: Route::BoardPage { id }, title: "Back to the board", "aria-label": "Back to the board",
                span { class: "bw-back-icon", Icon { paths: icon::CHEVRON_RIGHT, size: 18 } }
            }
            div { class: "bw-crumbs", {children} }
            if let Some(actions) = actions {
                div { class: "bw-actions", {actions} }
            }
        }
    }
}

#[component]
fn BoardSidebar() -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let (id, name) = {
        let board = ctx.board.read();
        (board.id, board.name.clone())
    };
    let on_items = matches!(route, Route::WorkItems { .. } | Route::WorkItemPage { .. });

    rsx! {
        aside { class: "bw-side", "aria-label": "{name}",
            div { class: "bw-side-head",
                BoardTile { id, name: name.clone(), size: 28 }
                BoardSwitcher { id, name: name.clone() }
            }
            div { class: "bw-side-scroll",
                nav { class: "bw-nav",
                    SideLink { to: Route::BoardPage { id }, icon: icon::HOME, label: "Overview",
                        active: matches!(route, Route::BoardPage { .. }),
                    }
                    SideLink { to: Route::WorkItems { id, layout: String::new() }, icon: icon::WORK_ITEMS, label: "Work items",
                        active: on_items,
                    }
                    SideLink { to: Route::Wiki { id }, icon: icon::PAGE, label: "Pages",
                        active: matches!(route, Route::Wiki { .. }),
                    }
                }
                ChannelSection { kind: ChannelKind::Text }
                ChannelSection { kind: ChannelKind::Voice }
                PageTree {}
            }
            VoiceBar {}
        }
    }
}

#[component]
fn SideLink(to: Route, icon: &'static [&'static str], label: &'static str, active: bool) -> Element {
    rsx! {
        Link {
            class: if active { "bw-link bw-link-on" } else { "bw-link" },
            to,
            "aria-current": if active { "page" },
            Icon { paths: icon, size: 16 }
            span { class: "bw-link-label", "{label}" }
        }
    }
}

/// Text or voice channels, with a + for the owner to add one. Voice
/// channels list who's in them underneath, Discord style.
#[component]
fn ChannelSection(kind: ChannelKind) -> Element {
    let ctx = use_board();
    let voice = use_voice();
    let route = use_route::<Route>();
    let mut adding = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let id = ctx.id();
    let owner = ctx.is_owner();
    let (title, placeholder, add_label) = match kind {
        ChannelKind::Text => ("Text channels", "new-channel", "Add a text channel"),
        ChannelKind::Voice => ("Voice channels", "Channel name", "Add a voice channel"),
    };
    let (channels, in_voice) = {
        let nav = ctx.nav.read();
        let channels: Vec<Channel> = nav.channels.iter().filter(|channel| channel.kind == kind).cloned().collect();
        (channels, nav.voice.clone())
    };
    let open = match route {
        Route::TextChannel { channel, .. } | Route::VoiceChannel { channel, .. } => Some(channel),
        _ => None,
    };

    let add = move |event: FormEvent| {
        event.prevent_default();
        let name = Channel::normalize_name(kind, &draft.read());
        if let Err(err) = Channel::validate_name(&name) {
            error.set(Some(err));
            return;
        }
        busy.set(true);
        spawn(async move {
            match api::channels::create_channel(id, kind, name).await {
                Ok(channel) => {
                    let mut nav = ctx.nav;
                    nav.write().channels.push(channel.clone());
                    draft.set(String::new());
                    adding.set(false);
                    error.set(None);
                    navigator().push(channel_route(&channel));
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
            busy.set(false);
        });
    };

    rsx! {
        section { class: "bw-section",
            div { class: "bw-section-head",
                h2 { "{title}" }
                if owner {
                    button {
                        class: "bw-section-add",
                        r#type: "button",
                        title: add_label,
                        "aria-label": add_label,
                        "aria-expanded": adding(),
                        onclick: move |_| {
                            adding.toggle();
                            error.set(None);
                        },
                        Icon { paths: icon::PLUS, size: 14 }
                    }
                }
            }
            if adding() {
                form { class: "bw-add", onsubmit: add,
                    input {
                        r#type: "text",
                        value: "{draft}",
                        placeholder,
                        maxlength: Channel::MAX_NAME as i64,
                        // Shown after the page loaded, so `autofocus`
                        // wouldn't fire.
                        onmounted: move |event| async move {
                            let _ = event.set_focus(true).await;
                        },
                        disabled: busy(),
                        "aria-label": add_label,
                        oninput: move |event| draft.set(event.value()),
                        onkeydown: move |event| {
                            if event.key() == Key::Escape {
                                adding.set(false);
                            }
                        },
                    }
                    if let Some(err) = error() {
                        p { class: "bw-add-error", role: "alert", "{err}" }
                    }
                }
            }
            ul { class: "bw-list",
                for channel in channels {
                    li { key: "{channel.id}",
                        Link {
                            class: if open == Some(channel.id) { "bw-link bw-link-on" } else { "bw-link" },
                            to: channel_route(&channel),
                            "aria-current": if open == Some(channel.id) { "page" },
                            Icon { paths: if kind == ChannelKind::Text { icon::HASH } else { icon::SPEAKER }, size: 16 }
                            span { class: "bw-link-label", "{channel.name}" }
                            if kind == ChannelKind::Voice && voice.is_in(channel.id) {
                                span { class: "bw-live", title: "You're in this channel", "aria-label": "You're in this channel" }
                            }
                        }
                        if kind == ChannelKind::Voice {
                            ul { class: "bw-voice-people",
                                for member in in_voice.iter().filter(|member| member.channel_id == channel.id) {
                                    li { key: "{member.user.id}", class: "bw-voice-person",
                                        Avatar { user_id: member.user.id, url: member.user.avatar_url.clone(), size: 20 }
                                        span { class: "bw-voice-name", "{member.user.display_name()}" }
                                        if member.muted {
                                            span { class: "bw-voice-muted", title: "Muted", "aria-label": "Muted",
                                                Icon { paths: icon::MIC_OFF, size: 14 }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn channel_route(channel: &Channel) -> Route {
    match channel.kind {
        ChannelKind::Text => Route::TextChannel { id: channel.board_id, channel: channel.id },
        ChannelKind::Voice => Route::VoiceChannel { id: channel.board_id, channel: channel.id },
    }
}

/// The board's pages as a tree, Notion style, with a + for a new one at the
/// top, a + and ⋯ on each (`PageActions`), and the trash at the bottom.
#[component]
fn PageTree() -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let mut error = use_signal(|| None::<String>);
    let top: Vec<PageSummary> = ctx.nav.read().pages.iter().filter(|page| page.parent_id.is_none()).cloned().collect();

    let add = move |_| {
        spawn(async move {
            if let Err(err) = new_page(ctx, None).await {
                error.set(Some(err));
            }
        });
    };

    rsx! {
        section { class: "bw-section",
            div { class: "bw-section-head",
                h2 { "Pages" }
                button { class: "bw-section-add", r#type: "button", title: "New page", "aria-label": "New page", onclick: add,
                    Icon { paths: icon::PLUS, size: 14 }
                }
            }
            if let Some(err) = error() {
                p { class: "bw-add-error", role: "alert", "{err}" }
            }
            if top.is_empty() {
                p { class: "bw-empty", "No pages yet." }
            }
            ul { class: "bw-list bw-tree",
                for page in top {
                    PageTreeItem { key: "{page.id}", page, depth: 0, error }
                }
            }
            div { class: "bw-tree-row bw-tree-trash",
                span { class: "bw-tree-toggle" }
                SideLink { to: Route::WikiTrash { id: ctx.id() }, icon: icon::TRASH, label: "Trash",
                    active: matches!(route, Route::WikiTrash { .. }),
                }
            }
        }
    }
}

#[component]
fn PageTreeItem(page: PageSummary, depth: u32, error: Signal<Option<String>>) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let open_page = match route {
        Route::WikiPage { page, .. } => Some(page),
        _ => None,
    };
    let (children, holds_open) = {
        let nav = ctx.nav.read();
        let children: Vec<PageSummary> = nav.pages.iter().filter(|child| child.parent_id == Some(page.id)).cloned().collect();
        // Opened from elsewhere (a link, a new subpage): show the way down
        // to it.
        let holds_open = open_page.is_some_and(|open| open != page.id && is_ancestor(&nav.pages, page.id, open));
        (children, holds_open)
    };
    // Open on the way down to the open page until toggled by hand.
    let mut expanded = use_signal(|| None::<bool>);
    let mut renaming = use_signal(|| false);
    let shown = expanded().unwrap_or(holds_open);
    let indent = depth * 14;
    let on = open_page == Some(page.id);

    rsx! {
        li {
            div {
                class: if on { "bw-tree-row bw-tree-row-on" } else { "bw-tree-row" },
                style: "padding-left: {indent}px;",
                if children.is_empty() {
                    span { class: "bw-tree-toggle" }
                } else {
                    button {
                        class: if shown { "bw-tree-toggle bw-tree-toggle-open" } else { "bw-tree-toggle" },
                        r#type: "button",
                        "aria-label": if shown { "Hide pages under this one" } else { "Show pages under this one" },
                        "aria-expanded": shown,
                        onclick: move |_| expanded.set(Some(!shown)),
                        Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                    }
                }
                if renaming() {
                    div { class: "bw-link bw-link-renaming",
                        Icon { paths: icon::PAGE, size: 16 }
                        RenameField { page: page.clone(), class: "bw-rename", on_done: move |_| renaming.set(false) }
                    }
                } else {
                    Link {
                        class: if on { "bw-link bw-link-on" } else { "bw-link" },
                        to: Route::WikiPage { id: ctx.id(), page: page.id },
                        "aria-current": if on { "page" },
                        Icon { paths: icon::PAGE, size: 16 }
                        span { class: "bw-link-label", "{page.display_title()}" }
                    }
                    PageActions { page: page.clone(), place: "tree",
                        on_rename: move |_| renaming.set(true),
                        onerror: move |err| error.set(Some(err)),
                    }
                }
            }
            if shown {
                ul { class: "bw-list",
                    for child in children {
                        PageTreeItem { key: "{child.id}", page: child, depth: depth + 1, error }
                    }
                }
            }
        }
    }
}

/// Whether `ancestor` is somewhere above `page` in the tree.
pub(crate) fn is_ancestor(pages: &[PageSummary], ancestor: Uuid, page: Uuid) -> bool {
    let mut at = page;
    // Bounded, in case of a cycle (the schema doesn't rule one out).
    for _ in 0..pages.len() {
        let Some(parent) = pages.iter().find(|p| p.id == at).and_then(|p| p.parent_id) else {
            return false;
        };
        if parent == ancestor {
            return true;
        }
        at = parent;
    }
    false
}

/// The voice channel you're in, with Mute and Leave, along the bottom of the
/// side panel as in Discord. On every board's panel, since you stay in as
/// you move around.
#[component]
fn VoiceBar() -> Element {
    let voice = use_voice();
    let Some(conn) = voice.current.read().clone() else {
        return rsx! {};
    };
    let (mute_label, mute_icon) = match conn.muted {
        true => ("Unmute", icon::MIC_OFF),
        false => ("Mute", icon::MIC),
    };

    rsx! {
        div { class: "bw-voicebar", role: "status",
            div { class: "bw-voicebar-text",
                span { class: "bw-voicebar-status", "Voice connected" }
                Link { class: "bw-voicebar-where", to: Route::VoiceChannel { id: conn.board_id, channel: conn.channel_id },
                    "{conn.channel_name} / {conn.board_name}"
                }
            }
            button {
                class: if conn.muted { "bw-voicebar-button bw-voicebar-button-on" } else { "bw-voicebar-button" },
                r#type: "button",
                title: mute_label,
                "aria-label": mute_label,
                "aria-pressed": conn.muted,
                onclick: move |_| voice.toggle_mute(),
                Icon { paths: mute_icon, size: 18 }
            }
            button { class: "bw-voicebar-button bw-voicebar-leave", r#type: "button", title: "Leave", "aria-label": "Leave the voice channel",
                onclick: move |_| voice.leave(),
                Icon { paths: icon::HANG_UP, size: 18 }
            }
        }
    }
}

/// The board's name, which opens a menu of your boards: a `details`, so it
/// works before the wasm has loaded. The phone's stand-in for the rail.
#[component]
fn BoardSwitcher(id: Uuid, name: String) -> Element {
    let my_boards = use_my_boards();
    let boards = my_boards.boards.read().as_ref().map(|mine| mine.boards.clone()).unwrap_or_default();

    rsx! {
        details { class: "board-switch",
            summary { "aria-label": "{name}: switch board",
                span { class: "board-switch-current", "{name}" }
                Icon { paths: icon::CHEVRON_DOWN, size: 16 }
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

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn page(id: u128, parent: Option<u128>) -> PageSummary {
        PageSummary {
            id: Uuid::from_u128(id),
            parent_id: parent.map(Uuid::from_u128),
            title: String::new(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn ancestors_are_found_up_the_tree() {
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(2)), page(4, None)];
        let id = Uuid::from_u128;
        assert!(is_ancestor(&pages, id(1), id(3)));
        assert!(is_ancestor(&pages, id(2), id(3)));
        assert!(!is_ancestor(&pages, id(3), id(1)));
        assert!(!is_ancestor(&pages, id(4), id(3)));
        assert!(!is_ancestor(&pages, id(1), id(1)));
    }

    #[test]
    fn a_cycle_doesnt_hang() {
        let pages = [page(1, Some(2)), page(2, Some(1))];
        assert!(!is_ancestor(&pages, Uuid::from_u128(9), Uuid::from_u128(1)));
    }
}
