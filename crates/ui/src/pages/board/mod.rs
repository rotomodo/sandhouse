//! `/boards/<id>/…`: inside a board. Plane's project sidebar crossed with a
//! Discord server's channel list, down the left, and whatever's open
//! filling the rest:
//!
//! - `/boards/<id>`: the overview (`overview.rs`): members, requests, and
//!   cards to the rest, ending with a + for a new project space.
//! - `/boards/<id>/members`: who's on it (`members.rs`), for those who
//!   don't manage members; those who do, do it in the settings' Members
//!   tab (with Invite, `invite.rs`).
//! - `/boards/<id>/settings`: the board's settings (`settings/`).
//! - `/boards/<id>/meetings`: meetings on now and coming up
//!   (`meetings.rs`).
//! - `/boards/<id>/c/<channel>`: a text channel (`channel.rs`).
//! - `/boards/<id>/v/<channel>`: a voice channel (`voice.rs`), presence
//!   only for now.
//! - `/boards/<id>/s/<space>`: a project space (`space.rs`): pages
//!   (`pages_space.rs`), a todo board (`work_items/`, with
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
//! Ask to join; opening anything else in it (a shared link) takes them to
//! its public page if it has one, else to the overview's address
//! (`SendOutsiderOn`).
//!
//! On phones there's no room for both: the overview shows the side panel
//! above it, and everything else fills the screen with a way back
//! (`PaneHeader`).
//!
//! Here: the layout, which loads the board and lays out its frame, and
//! `PaneHeader`. The rest of the frame is split up:
//!
//! - `ctx.rs`: `BoardCtx`, what everything inside the board shares, and
//!   what's being dragged (`Drag`) and where to (`DropTarget`).
//! - `dnd.rs`: dragging and dropping: starting a drag, the drop targets
//!   (`DropArea`), and where dropped pages and spaces land.
//! - `sidebar/`: the side panel: channels, spaces and their page trees,
//!   the Trash, the voice bar and the board switcher.

use std::{collections::HashMap, future::Future};

use dioxus::prelude::*;
use uuid::Uuid;

mod bar;
mod channel;
mod channel_dialog;
mod channel_menu;
mod channel_to_item;
mod ctx;
mod diagram;
mod dnd;
mod doc_space;
mod draw;
mod folders;
mod history;
mod invite;
mod item_comments;
mod latex;
mod meetings;
mod members;
mod notify_menu;
mod overview;
mod page;
mod page_actions;
mod page_trail;
mod pages_space;
mod settings;
mod sidebar;
mod slides;
mod space;
mod space_dialog;
mod study;
mod subitems;
mod templates;
mod trash;
mod visibility;
mod voice;
mod warm;
mod wiki;
mod work_item;
mod work_items;

pub use channel::{ChannelThread, TextChannel};
pub use diagram::DiagramPage;
pub use draw::SketchPage;
pub use history::History;
pub use latex::LatexDocPage;
pub use meetings::MeetingsPage;
pub use members::BoardMembers;
pub use overview::BoardPage;
pub use page::PageView;
pub use settings::BoardSettingsPage;
pub use slides::{PresentPage, PresentationPage};
pub use space::{LegacyItems, LegacyPages, SpacePage};
pub use study::{DeckPage, DeckProgress, DeckQuiz, DeckQuizzes, DeckStudy, EditQuiz, NewQuiz, QuizPage};
pub use trash::Trash;
pub use voice::VoiceChannel;
pub use wiki::WikiReader;
pub use work_item::WorkItemPage;

pub(crate) use ctx::{BoardCtx, new_page, use_board};
// What embeds and public pages draw diagrams and slides with.
pub(crate) use diagram::DiagramThumb;
pub(crate) use slides::SlideView;

use bar::BoardTopBar;
use channel_dialog::ChannelDialog;
use overview::BoardView;
use sidebar::BoardSidebar;
use space_dialog::{IconDialog, SpaceDialog};
use templates::TemplateDialog;
use visibility::VisibilityDialog;

use crate::{
    Route,
    cache::{Key, use_cache, use_cached},
    components::{
        Footer, IconButton, InboxLinks, LoadError, Loading, Missing, PreloadEditor, TopBar, capitalized,
        editor::shared_text::People,
        icon::{self, Icon},
        not_found, use_dialog_slot, use_waiting,
    },
    error_text,
    gateway::use_topic,
    keyed,
    shell::{use_me, use_my_boards},
    swipes::use_phone_nav,
    voice::use_voice,
};
use models::{
    board::{Board, BoardBackground, BoardNav},
    gateway::Topic,
};

/// How often, without the gateway, the side panel checks who's in voice
/// (and for new channels and pages), and the top bar who's active, in
/// milliseconds. Well inside `ACTIVE_TIMEOUT_SECS`: without the gateway,
/// fetching is what keeps you active. With it, the gateway does
/// (`backend::presence`), and says when any of it changes.
const NAV_POLL_MS: u32 = 10_000;

/// A server function's answer, its error a sentence as the board's own
/// checks make them (`capitalized`), for a `Mutation` that shows either.
async fn sentence<T>(call: impl Future<Output = Result<T, HttpError>>) -> Result<T, String> {
    call.await.map_err(|err| capitalized(&error_text(&err)))
}

#[component]
pub fn BoardLayout(id: Uuid) -> Element {
    // Its own boundary, so the shell stays up while another board loads.
    rsx! {
        PreloadEditor {}
        SuspenseBoundary {
            fallback: |_| rsx! {
                TopBar {}
                Loading {}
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
/// frame and context once it has loaded, not the old board's. While it
/// loads, this shows its own loading arm rather than waiting on the
/// boundary again (`use_cached`, as `cache::use_reloaded` explains): that
/// left a second top bar too.
#[component]
fn BoardLoader(id: Uuid) -> Element {
    // Rendered on the server, so a shared link arrives filled in; a board
    // seen before shows at once, from the cache, and `BoardFrame` fetches
    // it again. Only members' boards are kept: anyone else's view changes
    // when they join.
    let loaded = use_cached(
        id,
        |id| Key::Board(*id),
        |(_, nav): &(Board, Option<BoardNav>)| nav.is_some(),
        |id| async move {
            let board = api::boards::get_board(id).await.map_err(not_found)?;
            let nav = match board.membership.is_member() {
                true => Some(api::boards::board_nav(id).await.map_err(|err| (false, error_text(&err)))?),
                false => None,
            };
            Ok::<_, (bool, String)>((board, nav))
        },
    )?;
    let stale = loaded.stale;

    // Members get the board's own top bar (`BoardFrame`); everyone else the
    // usual one. Right after a move the last board's data is still here for
    // a render, so only a board that matches the address is shown.
    match &loaded.result {
        Some(Ok((board, Some(nav)))) if board.id == id => keyed(rsx! {
            BoardFrame { key: "{board.id}", board: board.clone(), nav: nav.clone(), stale }
        }),
        // The key on the first node keys all four.
        Some(Ok((board, None))) if board.id == id => keyed(rsx! {
            TopBar { key: "{board.id}" }
            main { class: "board-page", BoardView { board: board.clone() } }
            Footer {}
            SendOutsiderOn { board: board.id }
        }),
        None | Some(Ok(_)) => rsx! {
            TopBar {}
            Loading {}
        },
        Some(Err((true, _))) => rsx! {
            TopBar {}
            Missing { title: "No such board · SandHouse" }
            main { class: "board-page",
                div { class: "feed-empty",
                    p { "There's no board here. It may have been deleted." }
                    Link { to: Route::discover(), "Back to the feed" }
                }
            }
        },
        Some(Err((_, err))) => rsx! {
            TopBar {}
            LoadError { what: "load this board", err }
        },
    }
}

/// For someone not on `board` who opened somewhere in it other than its
/// overview, a shared link say (which shows them the overview, with Ask
/// to join): sends them on to what they opened's public page if it has
/// one (in a public space), else to the overview's own address.
#[component]
fn SendOutsiderOn(board: Uuid) -> Element {
    let route = use_route::<Route>();
    use_effect(use_reactive!(|route| {
        if matches!(route, Route::BoardPage { .. }) {
            return;
        }
        let item = route.item();
        spawn(async move {
            let public = match item {
                Some(item) => api::items::public_item(item).await.ok().filter(|found| found.board_id == board),
                None => None,
            };
            // Only a page outside the board: a kind with no public page
            // would come back here.
            let to = public.map(|target| crate::item_route(&target, true)).filter(|to| to.board_id().is_none());
            navigator().replace(to.unwrap_or(Route::BoardPage { id: board }));
        });
    }));
    rsx! {}
}

/// A member's view: the side panel and what's open. `stale`: shown from
/// the cache, so the board is fetched again at once (the side panel always
/// is, below).
#[component]
fn BoardFrame(board: Board, nav: BoardNav, stale: bool) -> Element {
    // Its documents, kept in step with the server on this device.
    let board_id = board.id;
    crate::device_docs::use_board_sync(board_id);
    // Pictures seen here are kept in its folder, to show offline.
    #[cfg(feature = "native")]
    crate::native::use_shown_board(board_id);
    let docs = crate::device_docs::use_device_docs();
    let pages = use_memo(move || models::page::summaries(docs.metas(board_id)));
    let page_tree = use_memo(move || ctx::PageTree::new(&pages.read()));
    let board = use_signal(|| board);
    let nav = use_signal(|| nav);
    let drag = use_signal(|| None);
    let target = use_signal(|| None);
    let trashed = use_signal(|| 0);
    let dialog = use_dialog_slot(space_dialog::DIALOG);
    let visibility = use_dialog_slot(visibility::DIALOG);
    let icon = use_dialog_slot(space_dialog::ICON_DIALOG);
    let mut full = use_signal(|| false);
    let people = use_dialog_slot(channel_dialog::DIALOG);
    let template = use_dialog_slot(templates::DIALOG);
    let expanded = use_signal(HashMap::new);
    let renaming = use_signal(|| None);
    let me = crate::shell::use_me().map(|me| me.id);
    let ctx = use_context_provider(|| BoardCtx {
        board,
        me,
        nav,
        docs,
        pages,
        page_tree,
        drag,
        target,
        trashed,
        dialog,
        visibility,
        icon,
        full,
        people,
        template,
        expanded,
        renaming,
    });
    // Who others' carets in its text are.
    use_context_provider(|| People(Callback::new(move |id| ctx.person(id))));
    // What its links lead to, fetched as the pointer rests on them.
    warm::use_warm_links();
    let my_boards = use_my_boards();
    let voice = use_voice();

    // Opening it made it the board to come back to (see `get_board`), and
    // opening a channel, space or page in it is where in it to come back to.
    let id = board.peek().id;
    use_effect(move || my_boards.visited(id));
    // The side panel opened as you left it on this device. In an effect,
    // so only in the browser or app, not while rendering on the server.
    use_effect(move || {
        spawn(ctx.load_expanded());
    });
    let route = use_route::<Route>();
    use_effect(use_reactive!(|route| {
        if route.is_place() {
            my_boards.placed(id, &route);
        }
        if !route.in_space() && *full.peek() {
            full.set(false);
        }
    }));

    // What's shown is what's kept, so coming back shows the latest.
    // Not once it's been found gone, until the loader takes it down.
    let cache = use_cache();
    let mut gone = use_hook(|| CopyValue::new(false));
    use_effect(move || {
        let kept = (board(), Some(nav()));
        if !*gone.peek() {
            cache.put(Key::Board(id), kept);
        }
    });
    // Shown from the cache: the board itself may have changed (renamed,
    // your role, its look), or you may no longer be on it, or it's gone.
    // Either of those loads it again without the cache, to say so. Can't
    // reach the server: what's kept stays up.
    use_future(move || async move {
        if !stale {
            return;
        }
        let mut board = board;
        match api::boards::get_board(id).await {
            Ok(fresh) if fresh.membership.is_member() => {
                if *board.peek() != fresh {
                    board.set(fresh);
                }
                return;
            }
            Ok(_) => {}
            Err(err) if matches!(err.status, StatusCode::NOT_FOUND | StatusCode::FORBIDDEN) => {}
            Err(_) => return,
        }
        gone.set(true);
        cache.forget(&Key::Board(id));
    });
    // Who's in voice: straight after you join or leave, and when the
    // gateway says for everyone else. Not as the board opens: the side
    // panel just came with it.
    let voice_seen = use_hook(|| CopyValue::new(*voice.changed.peek()));
    use_effect(move || {
        let now = *voice.changed.read();
        let mut seen = voice_seen;
        if *seen.peek() != now {
            seen.set(now);
            ctx.refresh_nav();
        }
    });
    // Fetching the nav is also what keeps you active on the board, so it
    // keeps its pace even while the gateway's connected (which only makes
    // it sooner), rather than slowing to `SAFETY_POLL_MS`.
    let news = use_topic(Topic::BoardNav(id));
    use_future(move || async move {
        // Shown from the cache: fetched again at once.
        let mut now = stale;
        loop {
            if !std::mem::take(&mut now) {
                news.changed(NAV_POLL_MS).await;
            }
            ctx.fetch_nav().await;
        }
    });

    // On phones, the side panel over what's open, or what's open alone.
    let view = if use_phone_nav().is_open() { "nav" } else { "pane" };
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
            "data-full": if full() { "true" },
            // Dragged over somewhere nothing can go: the drop targets stop
            // their own events before they get here.
            ondragover: move |_| ctx.aim(None),
            BoardSidebar {}
            SpaceDialog {}
            IconDialog {}
            TemplateDialog {}
            VisibilityDialog {}
            ChannelDialog {}
            main { class: "bw-main", "data-board-bg": look.background.slug(), style: "{backdrop}",
                // Panes load their own data; while one does, only the pane
                // waits, not the whole app (the root boundary blanks it all).
                SuspenseBoundary {
                    fallback: |_| rsx! {
                        div { class: "bw-scroll", Loading {} }
                    },
                    Outlet::<Route> {}
                }
            }
        }
    }
}

/// The bar along the top of what's open, Plane style: where you are on the
/// left (`children`, usually a few `span`s and links), actions on the right.
/// On phones it's the only bar (the board's top bar is hidden; see
/// board.css), so it starts with a way to the board's nav (`PhoneNav`) and
/// ends with Messages and the inbox (Sign in for a guest, who has neither).
/// Not in a space, where the space's own actions need the room: there the
/// way to the nav gets their dot instead, and the nav's top bar has them,
/// a tap away. `phone`
/// keeps it off wide screens, for pages that don't otherwise have one.
/// In a space, it ends with the way in and out of full screen
/// (`FullScreenButton`).
#[component]
pub(crate) fn PaneHeader(children: Element, actions: Option<Element>, #[props(default)] phone: bool) -> Element {
    let nav = use_phone_nav();
    let signed_in = use_me().is_some();
    // Members' boards only: guests reading a public board have no side
    // panel to hide.
    let board = try_use_context::<BoardCtx>();
    let in_space = use_route::<Route>().in_space();
    let waiting = use_waiting();
    // Messages and the inbox, or Sign in: all but a member's space.
    let inbox = !(in_space && signed_in);
    let back_dot = !inbox && waiting;
    rsx! {
        header { class: if phone { "bw-head bw-head-phone" } else { "bw-head" },
            button {
                class: "bw-back",
                r#type: "button",
                title: "The board's channels and spaces",
                "aria-label": if back_dot { "Open the board's nav (new messages or inbox)" } else { "Open the board's nav" },
                onclick: move |_| nav.open(),
                span { class: "bw-back-icon", Icon { paths: icon::CHEVRON_RIGHT, size: 18 } }
                if back_dot {
                    span { class: "nav-dot" }
                }
            }
            div { class: "bw-crumbs", {children} }
            if let Some(actions) = actions {
                div { class: "bw-actions", {actions} }
            }
            if let Some(board) = board.filter(|_| in_space) {
                FullScreenButton { full: board.full }
            }
            if inbox {
                div { class: "bw-inbox",
                    if signed_in {
                        InboxLinks {}
                    } else {
                        Link { class: "button button-ghost button-small", to: Route::sign_in(), "Sign in" }
                    }
                }
            }
        }
    }
}

/// Full screen and back (`BoardCtx::full`): only what's open, its header
/// and all, with the side panel and the app's bars out of sight. Wide
/// screens only; phones show only what's open already.
#[component]
fn FullScreenButton(full: Signal<bool>) -> Element {
    let on = full();
    let label = if on { "Exit full screen" } else { "Full screen" };
    rsx! {
        IconButton {
            class: "bw-full",
            label,
            icon: if on { icon::SHRINK } else { icon::EXPAND },
            "aria-pressed": on,
            onclick: move |_| full.toggle(),
        }
    }
}
