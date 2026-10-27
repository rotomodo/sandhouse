//! `/boards/<id>/…`: inside a board. Plane's project sidebar crossed with a
//! Discord server's channel list, down the left beside the rail (see
//! `ui::shell`), and whatever's open filling the rest:
//!
//! - `/boards/<id>`: the overview (`overview.rs`): members, requests, and
//!   cards to the rest, ending with a + for a new project space.
//! - `/boards/<id>/settings`: members' roles (`settings.rs`).
//! - `/boards/<id>/meetings`: meetings on now and coming up
//!   (`meetings.rs`).
//! - `/boards/<id>/c/<channel>`: a text channel (`channel.rs`).
//! - `/boards/<id>/v/<channel>`: a voice channel (`voice.rs`), presence
//!   only for now.
//! - `/boards/<id>/s/<space>`: a project space (`space.rs`): pages
//!   (`pages_space.rs`), a todo board (`work_items.rs`, with
//!   `/items/<number>` one item, `work_item.rs`), a wiki (`wiki.rs`) or a
//!   study space (`study/`). `/pages/<id>` is any space's page, to read
//!   and edit (`page.rs`), and `/pages/<id>/history` its history
//!   (`history.rs`). New spaces, and a space's settings, are a dialog
//!   (`space_dialog.rs`).
//! - `/boards/<id>/trash`: spaces, pages, work items and decks in the
//!   trash (`trash.rs`).
//!
//! Spaces and pages in the side panel, and work items in their list or
//! kanban, drag into place, and any of them can be dragged onto the Trash
//! at the bottom of the side panel. What's being dragged, and where it
//! would land, are shared (`BoardCtx::drag`, `BoardCtx::target`), since a
//! drag starts in one half of the screen and can end in the other.
//!
//! What a member may do is their role (`Board::role`): viewers get no
//! + buttons and can't drag, and only editors and up get the Trash.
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

use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

mod app;
mod bar;
mod channel;
mod diagram;
mod history;
mod meetings;
mod overview;
mod page;
mod page_actions;
mod pages_space;
mod settings;
mod space;
mod space_dialog;
mod study;
mod trash;
mod voice;
mod wiki;
mod work_item;
mod work_items;

pub use channel::TextChannel;
pub use diagram::DiagramPage;
pub use history::History;
pub use meetings::MeetingsPage;
pub use overview::BoardPage;
pub use page::PageView;
pub use settings::BoardSettingsPage;
pub use space::{LegacyItems, LegacyPages, SpacePage};
pub use study::{DeckPage, DeckQuiz, DeckStudy};
pub use trash::Trash;
pub use voice::VoiceChannel;
pub use wiki::WikiReader;
pub use work_item::WorkItemPage;

use bar::BoardTopBar;
use overview::BoardView;
use page_actions::{PageActions, RenameField};
use space::{SpaceIcon, space_route};
use space_dialog::{SpaceActions, SpaceDialog};
use work_items::ItemsCtx;

use crate::{
    api,
    models::{
        board::{Access, Board, BoardBackground, BoardNav, Permission},
        channel::{Channel, ChannelKind},
        order::insert_before,
        page::PageSummary,
        space::{Space, SpaceKind},
        work_item::WorkItemState,
    },
    ui::{
        Route,
        components::{
            Avatar, BoardTile, Footer, Missing, NewBoardLink, TopBar,
            icon::{self, Icon},
        },
        error_text, keyed,
        pages::FeedQuery,
        shell::use_my_boards,
        sleep,
        voice::{CallStatus, use_voice},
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
    /// What's being dragged, if anything.
    pub drag: Signal<Option<Drag>>,
    /// Where it would land if let go now, for the drop targets to light up.
    pub target: Signal<Option<DropTarget>>,
    /// Bumped when something's dropped on the side panel's Trash, so the
    /// trash's own page, if it's open, shows it.
    pub trashed: Signal<u64>,
    /// The space the space dialog is about (`None` for a new one), and
    /// how many times it's been opened, so each opening starts fresh.
    pub dialog: Signal<(u64, Option<Space>)>,
}

/// Something being dragged around the board.
// `Item` is the bigger by a few signals; there's only ever one of these.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy)]
pub(crate) enum Drag {
    /// A page from the side panel's tree.
    Page(Uuid),
    /// A space from the side panel.
    Space(Uuid),
    /// A work item from the list or kanban, which `view` shows (and does
    /// what's done to it, so the list changes at once).
    Item { number: i32, view: ItemsCtx },
}

/// Where a drag would land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DropTarget {
    /// The Trash at the bottom of the side panel.
    Trash,
    /// Before, inside or after page `row` in the side panel's tree.
    Page { row: Uuid, zone: Zone },
    /// Just before space `before` in the side panel, or last.
    Space { before: Option<Uuid> },
    /// Into `state`'s items, just before item `before`, or last.
    Item { state: WorkItemState, before: Option<i32> },
}

/// Which part of a page's row a page is dragged over: its top quarter puts
/// the page just before it, its bottom quarter just after, and the middle
/// inside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Zone {
    Before,
    Inside,
    After,
}

impl BoardCtx {
    pub fn id(self) -> Uuid {
        self.board.read().id
    }

    /// Whether your role lets you do `permission` here.
    pub fn can(self, permission: Permission) -> bool {
        self.board.read().can(permission)
    }

    /// Whether you may do `permission` in space `space`: anything in your
    /// own private space (the only private ones you're shown), else what
    /// your role allows.
    pub fn can_in(self, space: Uuid, permission: Permission) -> bool {
        self.nav.read().spaces.iter().any(|found| found.id == space && found.private) || self.can(permission)
    }

    /// Your role here and what it allows (members always have one).
    pub fn access(self) -> Access {
        self.board.read().access.clone().unwrap_or_default()
    }

    /// One of the board's spaces, as the side panel has it; `None` if it's
    /// not there (in the trash, or gone).
    pub fn space(self, id: Uuid) -> Option<Space> {
        self.nav.read().spaces.iter().find(|space| space.id == id).cloned()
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

    /// Marks where the drag would land, if that's somewhere new.
    pub fn aim(self, at: Option<DropTarget>) {
        let mut target = self.target;
        if *target.peek() != at {
            target.set(at);
        }
    }

    /// Forgets the drag: it was dropped or given up. Also on drop, not only
    /// on `dragend`, since what was dragged may have moved by then (to
    /// another group, say), and an element taken out mid-drag never hears
    /// its `dragend`.
    pub fn end_drag(self) {
        let mut drag = self.drag;
        if drag.peek().is_some() {
            drag.set(None);
        }
        self.aim(None);
    }
}

/// Starts dragging `what`. Browsers want some data on a drag before they'll
/// start it (Firefox), and "move" says it's not a copy.
fn start_drag(ctx: BoardCtx, event: &DragEvent, what: Drag, label: &str) {
    let transfer = event.data_transfer();
    let _ = transfer.set_data("text/plain", label);
    transfer.set_effect_allowed("move");
    let mut drag = ctx.drag;
    drag.set(Some(what));
}

/// Says a drop is welcome here (both `dragenter` and `dragover` have to)
/// and where it would land, and keeps the frame from saying otherwise.
fn welcome_drop(ctx: BoardCtx, event: &DragEvent, at: DropTarget) {
    event.prevent_default();
    event.stop_propagation();
    ctx.aim(Some(at));
}

pub(crate) fn use_board() -> BoardCtx {
    use_context()
}

/// Adds an untitled page to `space` (under `parent`, if given) and opens
/// it, for the side panel's and the pages list's "New page".
pub(crate) async fn new_page(ctx: BoardCtx, space: Uuid, parent: Option<Uuid>) -> Result<(), String> {
    let board = ctx.id();
    let page = api::pages::create_page(board, space, parent, String::new()).await.map_err(|err| error_text(&err))?;
    ctx.fetch_nav().await;
    navigator().push(Route::PageView { id: board, page });
    Ok(())
}

#[component]
pub fn BoardLayout(id: Uuid) -> Element {
    // Its own boundary, so the rail stays up while another board loads.
    rsx! {
        SuspenseBoundary {
            fallback: |_| rsx! {
                TopBar {}
                p { class: "feed-note", "Loading…" }
            },
            BoardLoader { id }
        }
    }
}

/// Loads the board at `id`, and again when you move to another one.
///
/// One loader for every board, kept as you move between them: a new loader
/// per board (keyed) is swapped in while it suspends, which Dioxus doesn't
/// handle (it loses track of the old board's nodes, and its top bar stays
/// on the page). Instead the future reloads with `id`, and the board's own
/// frame is keyed on the board (see `keyed`), so a new board gets a fresh
/// frame and context once it has loaded, not the old board's.
#[component]
fn BoardLoader(id: Uuid) -> Element {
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
    // usual one. Right after a move the last board's data is still here for
    // a render, so only a board that matches the address is shown.
    match &*loaded.read() {
        Some(Ok((board, Some(nav)))) if board.id == id => keyed(rsx! {
            BoardFrame { key: "{board.id}", board: board.clone(), nav: nav.clone() }
        }),
        // The key on the first node keys all three.
        Some(Ok((board, None))) if board.id == id => keyed(rsx! {
            TopBar { key: "{board.id}" }
            main { class: "board-page", BoardView { board: board.clone() } }
            Footer {}
        }),
        None | Some(Ok(_)) => rsx! {
            TopBar {}
            p { class: "feed-note", "Loading…" }
        },
        Some(Err((true, _))) => rsx! {
            TopBar {}
            Missing { title: "No such board · SandHouse" }
            main { class: "board-page",
                div { class: "feed-empty",
                    p { "There's no board here. It may have been deleted." }
                    Link { to: Route::Feed { query: FeedQuery::default() }, "Back to the feed" }
                }
            }
        },
        Some(Err((_, err))) => rsx! {
            TopBar {}
            p { class: "feed-note feed-error", "Couldn't load this board: {err}" }
        },
    }
}

/// A member's view: the side panel and what's open.
#[component]
fn BoardFrame(board: Board, nav: BoardNav) -> Element {
    let board = use_signal(|| board);
    let nav = use_signal(|| nav);
    let drag = use_signal(|| None);
    let target = use_signal(|| None);
    let trashed = use_signal(|| 0);
    let dialog = use_signal(|| (0, None));
    let ctx = use_context_provider(|| BoardCtx { board, nav, drag, target, trashed, dialog });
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
    // The board's own accent and background (board_themes.css).
    let look = board.read().look.clone();
    let backdrop = match (look.background, &look.background_url) {
        (BoardBackground::Image, Some(url)) => format!("--board-bg-image: url(\"{url}\");"),
        _ => String::new(),
    };

    rsx! {
        BoardTopBar {}
        div {
            class: "bw",
            "data-view": view,
            "data-board-theme": look.theme.slug(),
            // Dragged over somewhere nothing can go: the drop targets stop
            // their own events before they get here.
            ondragover: move |_| ctx.aim(None),
            BoardSidebar {}
            SpaceDialog {}
            main { class: "bw-main", "data-board-bg": look.background.slug(), style: "{backdrop}",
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
    let (id, name, look) = {
        let board = ctx.board.read();
        (board.id, board.name.clone(), board.look.clone())
    };

    rsx! {
        aside { class: "bw-side", "aria-label": "{name}",
            div { class: "bw-side-head",
                BoardTile { id, name: name.clone(), size: 28, image: look.image_url.clone(), color: look.color }
                BoardSwitcher { id, name: name.clone() }
            }
            div { class: "bw-side-scroll",
                nav { class: "bw-nav",
                    SideLink { to: Route::BoardPage { id }, icon: icon::HOME, label: "Overview",
                        active: matches!(route, Route::BoardPage { .. }),
                    }
                    SideLink { to: Route::MeetingsPage { id }, icon: icon::CALENDAR, label: "Meetings",
                        active: matches!(route, Route::MeetingsPage { .. }),
                    }
                    if ctx.access().sees_settings() {
                        SideLink { to: Route::BoardSettingsPage { id, tab: String::new() }, icon: icon::GEAR, label: "Settings",
                            active: matches!(route, Route::BoardSettingsPage { .. }),
                        }
                    }
                }
                ChannelSection { kind: ChannelKind::Text }
                ChannelSection { kind: ChannelKind::Voice }
                SpacesSection {}
            }
            if ctx.can(Permission::Delete) {
                TrashLink {}
            } else {
                div { class: "bw-side-foot",
                    SideLink { to: Route::Trash { id }, icon: icon::TRASH, label: "Trash",
                        active: matches!(route, Route::Trash { .. }),
                    }
                }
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
    let owner = ctx.can(Permission::Channels);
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
                                    li {
                                        key: "{member.user.id}",
                                        class: if voice.is_in(channel.id) && voice.is_speaking(member.user.id) { "bw-voice-person bw-voice-speaking" } else { "bw-voice-person" },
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

/// The board's project spaces, with a + for a new one (the space dialog).
/// Pages spaces and wikis open into their page trees.
#[component]
fn SpacesSection() -> Element {
    let ctx = use_board();
    let spaces = ctx.nav.read().spaces.clone();
    let error = use_signal(|| None::<String>);
    let dragging_space = matches!(*ctx.drag.read(), Some(Drag::Space(_)));
    let lit_end = *ctx.target.read() == Some(DropTarget::Space { before: None });

    rsx! {
        section { class: "bw-section",
            div { class: "bw-section-head",
                h2 { "Spaces" }
                // Any member can add a private space, whatever their role.
                button {
                    class: "bw-section-add",
                    r#type: "button",
                    title: "New project space",
                    "aria-label": "New project space",
                    onclick: move |_| space_dialog::open(ctx, None),
                    Icon { paths: icon::PLUS, size: 14 }
                }
            }
            if let Some(err) = error() {
                p { class: "bw-add-error", role: "alert", "{err}" }
            }
            if spaces.is_empty() {
                p { class: "bw-empty",
                    "No spaces yet. Add pages, a todo board, a wiki or a study space with +." 
                }
            }
            ul {
                class: "bw-list bw-spaces",
                // Past the last space: it goes last.
                ondragover: move |event| {
                    if dragging_space {
                        welcome_drop(ctx, &event, DropTarget::Space { before: None });
                    }
                },
                ondrop: move |event| drop_space(ctx, &event, error),
                for space in spaces {
                    SpaceItem { key: "{space.id}", space, error }
                }
                if lit_end {
                    li { class: "bw-space-end", span { class: "bw-drop-line bw-drop-line-before" } }
                }
            }
        }
    }
}

/// A space in the side panel: its icon or emoji and title, its ⋯ menu, a +
/// for a new page in spaces made of them, and those pages as a tree.
#[component]
fn SpaceItem(space: Space, error: Signal<Option<String>>) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let id = space.id;
    let open_page = match route {
        Route::PageView { page, .. } | Route::WikiReader { page, .. } | Route::History { page, .. } => Some(page),
        _ => None,
    };
    let (top, holds_open) = {
        let nav = ctx.nav.read();
        let top: Vec<PageSummary> =
            nav.pages.iter().filter(|page| page.space_id == id && page.parent_id.is_none()).cloned().collect();
        let holds_open = open_page.is_some_and(|open| nav.pages.iter().any(|page| page.id == open && page.space_id == id));
        (top, holds_open)
    };
    let on = matches!(route, Route::SpacePage { space, .. } if space == id);
    let tree = matches!(space.kind, SpaceKind::Pages | SpaceKind::Wiki);
    // Pages spaces start open, wikis closed (they have their own contents),
    // either open when one of their pages is.
    let mut expanded = use_signal(|| None::<bool>);
    let shown = tree && expanded().unwrap_or(space.kind == SpaceKind::Pages || holds_open);
    let lifted = matches!(*ctx.drag.read(), Some(Drag::Space(dragged)) if dragged == id);
    let other_space = matches!(*ctx.drag.read(), Some(Drag::Space(dragged)) if dragged != id);
    let lit = *ctx.target.read() == Some(DropTarget::Space { before: Some(id) });
    let draggable = ctx.can_in(id, Permission::Spaces);
    let title = space.title.clone();

    let add = move |_| {
        spawn(async move {
            if let Err(err) = new_page(ctx, id, None).await {
                error.set(Some(format!("Couldn't add a page: {err}")));
            }
        });
    };

    rsx! {
        li { class: "bw-space",
            div {
                class: if lifted { "bw-tree-row bw-space-row bw-tree-row-lifted" } else { "bw-tree-row bw-space-row" },
                draggable: if draggable { "true" } else { "false" },
                ondragstart: move |event| {
                    if draggable {
                        start_drag(ctx, &event, Drag::Space(id), &title);
                    }
                },
                ondragend: move |_| ctx.end_drag(),
                if lit {
                    span { class: "bw-drop-line bw-drop-line-before", style: "left: 8px;" }
                }
                if tree && !top.is_empty() {
                    button {
                        class: if shown { "bw-tree-toggle bw-tree-toggle-open" } else { "bw-tree-toggle" },
                        r#type: "button",
                        "aria-label": if shown { "Hide its pages" } else { "Show its pages" },
                        "aria-expanded": shown,
                        onclick: move |_| expanded.set(Some(!shown)),
                        Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                    }
                } else {
                    span { class: "bw-tree-toggle" }
                }
                Link {
                    class: if on { "bw-link bw-link-on" } else { "bw-link" },
                    to: space_route(&space),
                    "aria-current": if on { "page" },
                    draggable: "false",
                    SpaceIcon { space: space.clone(), size: 16 }
                    span { class: "bw-link-label", "{space.title}" }
                    if space.is_public {
                        span { class: "bw-public", title: "Anyone with the link can read it", "Public" }
                    }
                    if space.private {
                        span { class: "bw-public bw-private", title: "Private: only you can see it",
                            Icon { paths: icon::LOCK, size: 12 }
                        }
                    }
                }
                span { class: "page-actions",
                    SpaceActions { space: space.clone(), place: "side", onerror: move |err| error.set(Some(err)) }
                    if tree && ctx.can_in(id, Permission::Edit) {
                        button {
                            class: "page-action",
                            r#type: "button",
                            title: "New page",
                            "aria-label": "New page in {space.title}",
                            onclick: add,
                            Icon { paths: icon::PLUS, size: 16 }
                        }
                    }
                }
                // While another space is dragged: its top half puts that one
                // before this, its bottom half after.
                if other_space {
                    div {
                        class: "bw-drop bw-drop-half-top",
                        ondragenter: move |event| welcome_drop(ctx, &event, DropTarget::Space { before: Some(id) }),
                        ondragover: move |event| welcome_drop(ctx, &event, DropTarget::Space { before: Some(id) }),
                        ondrop: move |event| drop_space(ctx, &event, error),
                    }
                    div {
                        class: "bw-drop bw-drop-half-bottom",
                        ondragenter: move |event| welcome_drop(ctx, &event, DropTarget::Space { before: next_space(ctx, id) }),
                        ondragover: move |event| welcome_drop(ctx, &event, DropTarget::Space { before: next_space(ctx, id) }),
                        ondrop: move |event| drop_space(ctx, &event, error),
                    }
                }
            }
            if shown {
                ul { class: "bw-list bw-tree",
                    for page in top {
                        PageTreeItem { key: "{page.id}", page, depth: 1, wiki: space.kind == SpaceKind::Wiki, error }
                    }
                }
            }
        }
    }
}

/// The space after `id` in the side panel, if any.
fn next_space(ctx: BoardCtx, id: Uuid) -> Option<Uuid> {
    let nav = ctx.nav.peek();
    let at = nav.spaces.iter().position(|space| space.id == id)?;
    nav.spaces.get(at + 1).map(|space| space.id)
}

/// Lets go of a dragged space where it would land: shown there at once,
/// put back if the move fails.
fn drop_space(ctx: BoardCtx, event: &DragEvent, mut error: Signal<Option<String>>) {
    event.prevent_default();
    event.stop_propagation();
    let (dragged, at) = (*ctx.drag.peek(), *ctx.target.peek());
    ctx.end_drag();
    let (Some(Drag::Space(id)), Some(DropTarget::Space { before })) = (dragged, at) else {
        return;
    };
    if before == Some(id) {
        return;
    }
    let mut nav = ctx.nav;
    let mut spaces = nav.peek().spaces.clone();
    let Some(from) = spaces.iter().position(|space| space.id == id) else {
        return;
    };
    let space = spaces.remove(from);
    insert_before(&mut spaces, space, |other| Some(other.id) == before);
    if spaces == nav.peek().spaces {
        return;
    }
    nav.write().spaces = spaces;
    error.set(None);
    let board = ctx.id();
    spawn_forever(async move {
        if let Err(err) = api::spaces::move_space(board, id, before).await {
            error.set(Some(format!("Couldn't move it: {}", error_text(&err))));
        }
        ctx.fetch_nav().await;
    });
}

/// The trash, along the bottom of the side panel: where pages and work
/// items are dragged to throw them out, and what opens what's in there.
#[component]
fn TrashLink() -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let mut error = use_signal(|| None::<String>);
    let mut trashed = ctx.trashed;
    let lit = *ctx.target.read() == Some(DropTarget::Trash);
    let open = match route {
        Route::PageView { page, .. } | Route::WikiReader { page, .. } => Some(page),
        _ => None,
    };

    let here = route.clone();
    let drop = move |event: DragEvent| {
        event.prevent_default();
        event.stop_propagation();
        let dragged = *ctx.drag.peek();
        ctx.end_drag();
        match dragged {
            Some(Drag::Page(id)) => {
                error.set(None);
                spawn(async move {
                    match page_actions::trash(ctx, id, open).await {
                        Ok(()) => *trashed.write() += 1,
                        Err(err) => error.set(Some(format!("Couldn't move it to the trash: {err}"))),
                    }
                });
            }
            Some(Drag::Space(id)) => {
                error.set(None);
                let here = here.clone();
                spawn(async move {
                    match space_dialog::trash(ctx, id, here).await {
                        Ok(()) => *trashed.write() += 1,
                        Err(err) => error.set(Some(format!("Couldn't move it to the trash: {err}"))),
                    }
                });
            }
            // Its own errors show over the list it was dragged from.
            Some(Drag::Item { number, view }) => view.trash(number),
            None => {}
        }
    };

    rsx! {
        div {
            class: if lit { "bw-side-foot bw-side-foot-over" } else { "bw-side-foot" },
            ondragenter: move |event| {
                if ctx.drag.peek().is_some() {
                    welcome_drop(ctx, &event, DropTarget::Trash);
                }
            },
            ondragover: move |event| {
                if ctx.drag.peek().is_some() {
                    welcome_drop(ctx, &event, DropTarget::Trash);
                }
            },
            ondrop: drop,
            SideLink { to: Route::Trash { id: ctx.id() }, icon: icon::TRASH, label: "Trash",
                active: matches!(route, Route::Trash { .. }),
            }
            if let Some(err) = error() {
                p { class: "bw-add-error", role: "alert", "{err}" }
            }
        }
    }
}

/// A page in its space's tree, indented by `depth`. Wiki pages open to be
/// read (`wiki`), others in the editor.
#[component]
fn PageTreeItem(page: PageSummary, depth: u32, wiki: bool, error: Signal<Option<String>>) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let open_page = match route {
        Route::PageView { page, .. } | Route::WikiReader { page, .. } | Route::History { page, .. } => Some(page),
        _ => None,
    };
    // The page being dragged, if one is.
    let dragging = match *ctx.drag.read() {
        Some(Drag::Page(dragged)) => Some(dragged),
        _ => None,
    };
    let draggable = ctx.can_in(page.space_id, Permission::Edit);
    let (children, holds_open, takes) = {
        let nav = ctx.nav.read();
        let children: Vec<PageSummary> = nav.pages.iter().filter(|child| child.parent_id == Some(page.id)).cloned().collect();
        // Opened from elsewhere (a link, a new subpage): show the way down
        // to it.
        let holds_open = open_page.is_some_and(|open| open != page.id && is_ancestor(&nav.pages, page.id, open));
        // Somewhere the dragged page can go: in the same space, and not
        // itself or a page under it.
        let takes = dragging.is_some_and(|dragged| {
            dragged != page.id
                && nav.pages.iter().any(|p| p.id == dragged && p.space_id == page.space_id)
                && !is_ancestor(&nav.pages, dragged, page.id)
        });
        (children, holds_open, takes)
    };
    // Open on the way down to the open page until toggled by hand.
    let mut expanded = use_signal(|| None::<bool>);
    let mut renaming = use_signal(|| false);
    let shown = expanded().unwrap_or(holds_open);
    let indent = depth * 14;
    let on = open_page == Some(page.id);
    let id = page.id;
    let hint = match *ctx.target.read() {
        Some(DropTarget::Page { row, zone }) if row == id => Some(zone),
        _ => None,
    };
    let mut class = String::from("bw-tree-row");
    if on {
        class.push_str(" bw-tree-row-on");
    }
    if dragging == Some(id) {
        class.push_str(" bw-tree-row-lifted");
    }
    if hint == Some(Zone::Inside) {
        class.push_str(" bw-tree-row-drop-inside");
    }
    let title = page.display_title().to_owned();

    rsx! {
        li {
            div {
                class,
                style: "padding-left: {indent}px;",
                draggable: if renaming() || !draggable { "false" } else { "true" },
                ondragstart: move |event| {
                    if draggable {
                        start_drag(ctx, &event, Drag::Page(id), &title);
                    }
                },
                ondragend: move |_| ctx.end_drag(),
                if let Some(zone @ (Zone::Before | Zone::After)) = hint {
                    span {
                        class: if zone == Zone::Before { "bw-drop-line bw-drop-line-before" } else { "bw-drop-line bw-drop-line-after" },
                        style: "left: {indent + 20}px;",
                    }
                }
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
                        to: if wiki { Route::WikiReader { id: ctx.id(), page: page.id } } else { Route::PageView { id: ctx.id(), page: page.id } },
                        "aria-current": if on { "page" },
                        // Not draggable itself, so dragging it drags the row.
                        draggable: "false",
                        Icon { paths: icon::PAGE, size: 16 }
                        span { class: "bw-link-label", "{page.display_title()}" }
                    }
                    if draggable {
                        PageActions { page: page.clone(), place: "tree",
                            on_rename: move |_| renaming.set(true),
                            onerror: move |err| error.set(Some(err)),
                        }
                    }
                }
                // While another page is dragged: its top, middle and bottom,
                // laid over the row, say where it would go.
                if takes {
                    for zone in [Zone::Before, Zone::Inside, Zone::After] {
                        div {
                            key: "{zone:?}",
                            class: match zone {
                                Zone::Before => "bw-drop bw-drop-before",
                                Zone::Inside => "bw-drop bw-drop-inside",
                                Zone::After => "bw-drop bw-drop-after",
                            },
                            ondragenter: move |event| welcome_drop(ctx, &event, DropTarget::Page { row: id, zone }),
                            ondragover: move |event| welcome_drop(ctx, &event, DropTarget::Page { row: id, zone }),
                            ondrop: move |event| {
                                event.prevent_default();
                                event.stop_propagation();
                                let dragged = *ctx.drag.peek();
                                ctx.end_drag();
                                if let Some(Drag::Page(dragged)) = dragged {
                                    if zone == Zone::Inside {
                                        expanded.set(Some(true));
                                    }
                                    drop_page(ctx, dragged, id, zone, error);
                                }
                            },
                        }
                    }
                }
            }
            if shown {
                ul { class: "bw-list",
                    for child in children {
                        PageTreeItem { key: "{child.id}", page: child, depth: depth + 1, wiki, error }
                    }
                }
            }
        }
    }
}

/// Puts page `id` where it was dropped: just before page `row`, inside it
/// (last), or just after it. The tree shows it there at once; the server's
/// copy follows either way, which puts it back if the move failed.
fn drop_page(ctx: BoardCtx, id: Uuid, row: Uuid, zone: Zone, mut error: Signal<Option<String>>) {
    let mut nav = ctx.nav;
    let before = nav.peek().pages.clone();
    let Some((parent, next)) = drop_spot(&before, id, row, zone) else {
        return;
    };
    let after = moved_page(&before, id, parent, next);
    if after == before {
        return;
    }
    nav.write().pages = after;
    error.set(None);
    let board = ctx.id();
    // Not `spawn`: the row it was dropped on may be gone by the time this
    // finishes (the page it was in no longer has pages under it, say).
    spawn_forever(async move {
        if let Err(err) = api::pages::move_page(board, id, parent, next).await {
            error.set(Some(format!("Couldn't move it: {}", error_text(&err))));
        }
        ctx.fetch_nav().await;
    });
}

/// Where page `id`, dropped on `zone` of page `row`, goes: the page it'll
/// be in, and the page it'll be just before (`None` for last).
fn drop_spot(pages: &[PageSummary], id: Uuid, row: Uuid, zone: Zone) -> Option<(Option<Uuid>, Option<Uuid>)> {
    let target = pages.iter().find(|page| page.id == row)?;
    Some(match zone {
        Zone::Before => (target.parent_id, Some(row)),
        Zone::Inside => (Some(row), None),
        Zone::After => {
            let mut siblings = pages
                .iter()
                .filter(|page| page.space_id == target.space_id && page.parent_id == target.parent_id && page.id != id);
            let next = siblings.by_ref().find(|page| page.id == row).and(siblings.next()).map(|page| page.id);
            (target.parent_id, next)
        }
    })
}

/// The pages with `id` moved under `parent`, just before page `before` (or
/// last), the way the server will put them.
fn moved_page(pages: &[PageSummary], id: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> Vec<PageSummary> {
    let mut pages = pages.to_vec();
    let Some(at) = pages.iter().position(|page| page.id == id) else {
        return pages;
    };
    let mut page = pages.remove(at);
    page.parent_id = parent;
    insert_before(&mut pages, page, |other| Some(other.id) == before);
    pages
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
    let (status, status_class) = match voice.call.read().status {
        CallStatus::Live => ("Voice connected", "bw-voicebar-status"),
        CallStatus::Connecting => ("Connecting…", "bw-voicebar-status bw-voicebar-status-wait"),
        CallStatus::Reconnecting => ("Reconnecting…", "bw-voicebar-status bw-voicebar-status-wait"),
        CallStatus::Lost => ("Voice connection lost", "bw-voicebar-status bw-voicebar-status-lost"),
    };

    rsx! {
        div { class: "bw-voicebar", role: "status",
            div { class: "bw-voicebar-text",
                span { class: status_class, "{status}" }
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
                        BoardTile { id: board.id, name: board.name.clone(), size: 24, image: board.image_url.clone(), color: board.color }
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
                NewBoardLink { class: "board-switch-item",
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
            space_id: Uuid::nil(),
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

    fn order(pages: &[PageSummary]) -> Vec<(u128, Option<u128>)> {
        pages.iter().map(|page| (page.id.as_u128(), page.parent_id.map(|id| id.as_u128()))).collect()
    }

    #[test]
    fn pages_drop_before_inside_or_after_a_row() {
        let id = Uuid::from_u128;
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(1)), page(4, None)];
        assert_eq!(drop_spot(&pages, id(4), id(2), Zone::Before), Some((Some(id(1)), Some(id(2)))));
        assert_eq!(drop_spot(&pages, id(4), id(2), Zone::After), Some((Some(id(1)), Some(id(3)))));
        assert_eq!(drop_spot(&pages, id(4), id(3), Zone::After), Some((Some(id(1)), None)));
        assert_eq!(drop_spot(&pages, id(4), id(2), Zone::Inside), Some((Some(id(2)), None)));
        // Dragging 1 below 4 at the top: nothing after 4 but 1 itself.
        assert_eq!(drop_spot(&pages, id(1), id(4), Zone::After), Some((None, None)));
        assert_eq!(drop_spot(&pages, id(4), id(9), Zone::Before), None);
    }

    #[test]
    fn moved_pages_land_where_dropped() {
        let id = Uuid::from_u128;
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(1)), page(4, None)];
        let moved = moved_page(&pages, id(4), Some(id(1)), Some(id(3)));
        assert_eq!(order(&moved), [(1, None), (2, Some(1)), (4, Some(1)), (3, Some(1))]);
        let moved = moved_page(&pages, id(2), None, None);
        assert_eq!(order(&moved), [(1, None), (3, Some(1)), (4, None), (2, None)]);
        // Back where it was: no change.
        assert_eq!(moved_page(&pages, id(2), Some(id(1)), Some(id(3))), pages.to_vec());
    }

    #[test]
    fn a_cycle_doesnt_hang() {
        let pages = [page(1, Some(2)), page(2, Some(1))];
        assert!(!is_ancestor(&pages, Uuid::from_u128(9), Uuid::from_u128(1)));
    }
}
