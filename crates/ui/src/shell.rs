//! The frame around every page: getting between Discover and your boards.
//!
//! - Discover is the feed: posts, people, search.
//! - Boards opens the board you were last in, or the list of your boards
//!   (`/boards`) if you aren't on one yet.
//!
//! The top bar's `SideLinks`, just before Messages, are the way between
//! them at every width: a compass to Discover anywhere but Discover, and
//! your boards anywhere but your boards, so a page in neither (a blog post,
//! your account) has both. Visitors who aren't signed in and have no boards
//! on this device get Create board instead of the boards icon. They get
//! neither on pages for reading (`Route::is_simple`): there it's just the
//! page and its simple top bar.
//!
//! Wide screens add a narrow `Rail` down the left, for the signed in, in
//! either half and nowhere else: a tile per board, the same in both (what
//! to look for on Discover is in its own bar, `pages::feed`). Inside a
//! board, the board's name in its side panel also opens the switcher to
//! your other boards (`pages::board::sidebar`), which is the way between
//! boards on phones.
//!
//! `/` picks between them (see the app's `site::home`): where you were last
//! in your last board if you're on any, Discover if not. That counts a
//! guest's boards, so someone who started one signed out comes back to it.
//! The boards icon goes there too.
//!
//! The boards you're on are loaded once here and shared (`MyBoardsState`),
//! for the rail, the board page's switcher and the boards list. So is who's
//! signed in (`use_me`), for every top bar, and refreshed as you move
//! around: top bars come and go with their pages, and one that loaded its
//! own would suspend each time, which inside a board left the old board's
//! bar on the page (see `BoardLoader`). So is the
//! voice channel you're in (`ui::voice`), so you stay in it as you move
//! around, the side panel Messages and the inbox open in on wide
//! screens (`ui::panels`), the gateway that says when what's on screen
//! has changed (`ui::gateway`), and in the desktop app the strip of tabs
//! down the right (`native::tabs`).

use dioxus::prelude::*;
use uuid::Uuid;

/// How often, at most, the shell checks who you are again as you move
/// between pages.
const ME_EVERY_MS: u32 = 60_000;
/// How long you stay on a page in a board before it's noted, on the
/// server, as where you were.
const PLACE_AFTER_MS: u32 = 2_000;

use crate::{
    Route,
    cache::{Cache, Key, provide_cache, use_cache, use_cached},
    components::{
        BoardTile, Loading, NewBoardLink, Redirect, VerifyEmailDialog,
        icon::{self, Icon},
    },
    gateway::provide_gateway,
    history::{RouteTrail, Trail},
    latest::{Latest, use_latest},
    pages::provide_feed_memory,
    panels::{PanelHost, provide_panels},
    swipes::use_swipes,
    voice::use_voice_provider,
    webmcp::WebMcp,
};
use models::{
    board::{LastPlace, MyBoards},
    conversation::InboxCounts,
    user::User,
};

/// The boards the signed-in user is on; `None` when signed out.
#[derive(Clone, Copy)]
pub(crate) struct MyBoardsState {
    pub boards: Signal<Option<MyBoards>>,
    /// The fetches out, so only the newest one's answer is kept.
    fetches: Latest,
}

impl MyBoardsState {
    /// Refetches, after something that changes the list: a new board, a
    /// request answered.
    pub fn refresh(self) {
        spawn(self.fetch());
    }

    /// `refresh`, for callers that wait on it.
    pub async fn fetch(self) {
        let mut boards = self.boards;
        let this = self.fetches.start();
        if let Ok(fresh) = api::boards::my_boards().await
            && self.fetches.is_latest(this)
        {
            boards.set(fresh);
        }
    }

    /// Notes the board just opened as the one to come back to, as the server
    /// did. One that isn't in the list yet (just joined) means the list is
    /// stale, so it's refetched instead.
    pub fn visited(self, id: Uuid) {
        let mut boards = self.boards;
        let known = boards.peek().as_ref().is_some_and(|mine| mine.boards.iter().any(|board| board.id == id));
        if known {
            if let Some(mine) = boards.write().as_mut() {
                mine.last_visited = Some(id);
            }
        } else {
            self.refresh();
        }
    }

    /// Notes where in board `id` you are now (`route`, a `Route::is_place`),
    /// as `record_place` tells the server, which also makes it the board to
    /// come back to.
    pub fn placed(self, id: Uuid, route: &Route) {
        let Some(path) = super::board_place(id, &route.to_string()) else {
            return;
        };
        let mut boards = self.boards;
        let same =
            boards.peek().as_ref().is_some_and(|mine| mine.last_visited == Some(id) && mine.place(id) == Some(&path));
        if same {
            return;
        }
        // Told once you've stayed a moment, so hopping through pages is one
        // write, for where you stopped.
        spawn({
            let path = path.clone();
            async move {
                crate::sleep(PLACE_AFTER_MS).await;
                let still = boards.peek().as_ref().is_some_and(|mine| mine.place(id) == Some(&path));
                if still {
                    let _ = api::boards::record_place(id, path).await;
                }
            }
        });
        if let Some(mine) = boards.write().as_mut() {
            mine.places.retain(|place| place.board != id);
            mine.places.push(LastPlace { board: id, path });
        }
        self.visited(id);
    }

    /// Where you were last in board `id`: the channel, space or page, if
    /// you've opened one there.
    pub fn place(self, id: Uuid) -> Option<Route> {
        let boards = self.boards.read();
        let path = boards.as_ref()?.place(id)?;
        let route = path.parse::<Route>().ok()?;
        (route.is_place() && route.board_id() == Some(id)).then_some(route)
    }

    /// Where `/` goes inside the app, and Messages' and the inbox's back
    /// arrow on phones when Back would leave the app
    /// (`components::ScreenBar`): what's open in your last board, or
    /// Discover if you aren't on one.
    pub fn main_screen(self) -> Route {
        let on_a_board = self.boards.read().as_ref().is_some_and(|mine| mine.last_visited.is_some());
        if on_a_board { self.target() } else { Route::discover() }
    }

    /// Where the boards icon and `/` go: where you were last in the last
    /// board you were in, else that board's overview, else the list.
    pub fn target(self) -> Route {
        let last = self.boards.read().as_ref().and_then(|mine| mine.last_visited);
        match last {
            Some(id) => self.place(id).unwrap_or(Route::BoardPage { id }),
            None => Route::Boards {},
        }
    }
}

pub(crate) fn use_my_boards() -> MyBoardsState {
    use_context()
}

/// What follows getting on a board you weren't on (joining an open board,
/// accepting an invite): see `EnterBoard::enter`.
#[derive(Clone, Copy)]
pub(crate) struct EnterBoard {
    boards: MyBoardsState,
    cache: Cache,
}

impl EnterBoard {
    /// The board switcher's list gains it, and you're taken to its page.
    /// Already there, looking at it from outside, the page loads again as
    /// a member's: moving to where you are wouldn't.
    pub fn enter(self, id: Uuid) {
        self.boards.refresh();
        let board = Route::BoardPage { id };
        if router().current::<Route>() == board {
            self.cache.reload(&Key::Board(id));
        } else {
            navigator().push(board);
        }
    }
}

pub(crate) fn use_enter_board() -> EnterBoard {
    EnterBoard { boards: use_my_boards(), cache: use_cache() }
}

/// Who's signed in, as the shell has it.
#[derive(Clone, Copy)]
struct Me(Signal<Option<User>>);

/// Who's signed in; `None` when signed out. Never suspends, unlike asking
/// the server.
pub(crate) fn use_me() -> Option<User> {
    use_context::<Me>().0.read().clone()
}

/// Which half a page belongs to.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Discover,
    Boards,
    /// Messages, account pages and the like: the top bar offers both.
    Neither,
}

fn side(route: &Route) -> Side {
    match route {
        Route::Feed { .. } | Route::PostPage { .. } | Route::Profile { .. } | Route::Home {} => Side::Discover,
        Route::Boards {} => Side::Boards,
        _ if route.board_id().is_some() => Side::Boards,
        _ => Side::Neither,
    }
}

/// What the shell loads: your boards, who you are, your badge counts.
type ShellData = (Option<MyBoards>, Option<User>, Option<InboxCounts>);

/// Signed out: what was kept for you goes, on disk too, and so do your
/// boards.
fn forget_saved(cache: Cache, my_boards: MyBoardsState) {
    cache.forget(&Key::Shell);
    #[cfg(feature = "native")]
    crate::cache::wipe();
    let mut boards = my_boards.boards;
    boards.set(None);
}

#[component]
pub fn Shell() -> Element {
    // What's been loaded, so boards and spaces seen before show at once;
    // first, as this loads through it too.
    provide_cache();
    crate::device_docs::provide();
    // Resolved during server rendering, so the top bar arrives filled in.
    // Signed in, kept (on disk too, in the apps), so the app
    // opens on it and the fresh copy follows.
    let loaded = use_cached(
        (),
        |_| Key::Shell,
        |(_, me, _): &ShellData| me.is_some(),
        |_| async {
            let boards = api::boards::my_boards().await.ok().flatten();
            let me = api::current_user().await.ok().flatten();
            let counts = api::conversations::inbox_counts().await.ok().flatten();
            Ok::<ShellData, ()>((boards, me, counts))
        },
    )?;
    let stale = loaded.stale;
    let cache = use_cache();
    let (initial, initial_me, counts) = loaded.result.and_then(Result::ok).unwrap_or_default();
    let boards = use_signal(|| initial);
    let fetches = use_latest();
    let my_boards = use_context_provider(|| MyBoardsState { boards, fetches });
    let mut me = use_signal(|| initial_me);
    use_context_provider(|| Me(me));
    // Checked again on a new page (at most every `ME_EVERY_MS`), in the
    // background: a new name or avatar, or an email confirmed in another
    // tab, shows up as you go. Signed out meanwhile (the session ran out),
    // nothing kept is yours any more.
    let route = use_route::<Route>();
    // Just fetched with the shell, unless that's the kept copy.
    let mut checked = use_hook(|| CopyValue::new(if stale { 0 } else { chrono::Utc::now().timestamp_millis() }));
    use_effect(use_reactive!(|route| {
        let _ = route;
        let now = chrono::Utc::now().timestamp_millis();
        if now - *checked.peek() < i64::from(ME_EVERY_MS) {
            return;
        }
        checked.set(now);
        spawn(async move {
            let Ok(fresh) = api::current_user().await else { return };
            // Signed out (on the website, the page loads again after it):
            // the unsent changes kept here go.
            #[cfg(not(feature = "native"))]
            if fresh.is_none() {
                crate::device_docs::wipe();
            }
            if *me.peek() != fresh {
                if fresh.is_none() {
                    forget_saved(cache, my_boards);
                }
                me.set(fresh);
            }
        });
    }));
    // Shown from the cache: your boards may have changed too (and the
    // counts, `provide_panels`).
    use_hook(move || {
        if stale {
            my_boards.refresh();
        }
    });
    // Hearing what's changed, for every page's checks for news; the dots'
    // too, so before the panels.
    provide_gateway(me);
    // Others' edits of the documents open here, through it.
    crate::device_docs::use_doc_stream();
    use_voice_provider();
    // Phones: swiping back, to a board's nav or the page before.
    use_swipes();
    // Phones: what's in view above the keyboard, for full-screen popups.
    crate::viewport::use_viewport_vars();
    // Both outlive the page on screen: the feed as you left it, and the
    // page you came from.
    provide_feed_memory();
    use_context_provider(|| Trail { prev: Signal::new(None) });
    // Messages and the inbox on wide screens, and the top bar's dots.
    let panels = provide_panels(counts, stale, me.peek().as_ref().map(|me| me.id));
    // What's shown is what's kept, while signed in.
    use_effect(move || {
        let kept = (boards(), me(), (panels.counts)());
        if kept.1.is_some() {
            cache.put(Key::Shell, kept);
        }
    });
    // The apps' notifications, for whoever's signed in (not a guest).
    let notified = me.read().as_ref().filter(|me| !me.is_guest).map(|me| me.id);

    rsx! {
        RouteTrail {}
        if me.read().is_some() {
            Rail {}
        }
        // Pages wait for their data below their own top bar and heading
        // (`LoadingBoundary`); this is for one that doesn't, so its wait
        // shows the loader, not a blank window.
        SuspenseBoundary {
            fallback: |_| rsx! { Loading {} },
            Outlet::<Route> {}
        }
        PanelHost {}
        // What "Start a board" opens until your email is confirmed.
        VerifyEmailDialog {}
        if let Some(id) = notified {
            Notifications { key: "{id}", me: id }
        }
        if let Some(id) = notified {
            KeptBoards { key: "{id}" }
        }
        // The desktop app's tabs, for whoever's signed in.
        if let Some(id) = me.read().as_ref().map(|me| me.id) {
            TabStrip { key: "{id}", me: id }
        }
        // The MCP tools, for an agent in the browser (WebMCP).
        if let Some(id) = me.read().as_ref().map(|me| me.id) {
            WebMcp { key: "{id}" }
        }
    }
}

#[cfg(feature = "desktop")]
use crate::native::tabs::TabStrip;

/// Tabs are the desktop app's (`native::tabs`).
#[cfg(not(feature = "desktop"))]
#[component]
fn TabStrip(me: Uuid) -> Element {
    let _ = me;
    rsx! {}
}

#[cfg(feature = "native")]
use crate::native::notify::Notifications;

/// Only the board that's open is kept in step (its frame), in the apps as
/// on the website. The apps also send what's left unsent on boards you've
/// left (`device_docs::BoardSyncs`), and check the others every few
/// minutes (`device_docs::BackgroundBoards`).
#[cfg(feature = "native")]
#[component]
fn KeptBoards() -> Element {
    let boards: Vec<Uuid> = use_my_boards()
        .boards
        .read()
        .as_ref()
        .map(|mine| mine.boards.iter().map(|board| board.id).collect())
        .unwrap_or_default();
    let open = use_route::<Route>().board_id();
    rsx! {
        crate::device_docs::BoardSyncs { boards: boards.clone(), open }
        crate::device_docs::BackgroundBoards { boards, open }
    }
}

#[cfg(not(feature = "native"))]
#[component]
fn KeptBoards() -> Element {
    rsx! {}
}

/// Notifications outside the window are the apps' (`native::notify`).
#[cfg(not(feature = "native"))]
#[component]
fn Notifications(me: Uuid) -> Element {
    let _ = me;
    rsx! {}
}

/// The way between the halves, in the top bar just before Messages
/// (`components::TopBar`, `BoardBar`): the compass to Discover anywhere but
/// Discover, your boards anywhere but your boards. The boards icon's dot:
/// someone's asking to join one of them (the rail and the board switcher
/// say which). Signed out with no boards on this device, Create board in
/// the boards icon's place, everywhere.
#[component]
pub(crate) fn SideLinks() -> Element {
    let state = use_my_boards();
    let route = use_route::<Route>();
    let side = side(&route);
    let pending = state.boards.read().as_ref().map_or(0, MyBoards::pending_count);
    let boards_label =
        if pending > 0 { format!("Your boards, {pending} asking to join") } else { "Your boards".into() };
    // Signed out with no boards on this device: nothing to switch to yet,
    // so a way to make one (kept as a guest's, `components::GuestNote`).
    let nothing_yet =
        use_me().is_none() && state.boards.read().as_ref().is_none_or(|mine| mine.boards.is_empty());
    rsx! {
        if side != Side::Discover {
            Link { class: "nav-icon side-link", to: Route::discover(), title: "Discover", "aria-label": "Discover",
                Icon { paths: icon::COMPASS }
            }
        }
        if nothing_yet {
            NewBoardLink { class: "button button-ghost side-new", title: "Create board",
                Icon { paths: icon::PLUS, size: 16 }
                span { class: "side-new-label", "Create board" }
            }
        } else if side != Side::Boards {
            Link { class: "nav-icon side-link", to: state.target(), title: "Your boards", "aria-label": boards_label,
                Icon { paths: icon::BOARDS }
                if pending > 0 {
                    span { class: "nav-dot" }
                }
            }
        }
    }
}

/// Wide screens (shell.css): a narrow rail down the left, under the top
/// bar, on Discover and inside your boards: a tile per board (the open one
/// marked) and one to start a board. Nothing anywhere else.
#[component]
fn Rail() -> Element {
    let route = use_route::<Route>();
    if side(&route) == Side::Neither {
        return rsx! {};
    }
    rsx! {
        nav { class: "rail", "aria-label": "Your boards",
            RailBoards { open: route.board_id() }
        }
    }
}

/// A tile per board you're on, each opening where you were last in it, with
/// the count of who's asking to join; `open` marked. Then one to start a
/// board.
#[component]
fn RailBoards(open: Option<Uuid>) -> Element {
    let state = use_my_boards();
    let boards = state.boards.read().as_ref().map(|mine| mine.boards.clone()).unwrap_or_default();
    rsx! {
        ul { class: "rail-list",
            for board in boards {
                li { key: "{board.id}",
                    Link {
                        class: if open == Some(board.id) { "rail-board rail-board-open" } else { "rail-board" },
                        to: state.place(board.id).unwrap_or(Route::BoardPage { id: board.id }),
                        title: "{board.name}",
                        "aria-label": if board.pending_count > 0 { format!("{}, {} asking to join", board.name, board.pending_count) } else { board.name.clone() },
                        BoardTile { id: board.id, name: board.name.clone(), size: 30, image: board.image_url.clone(), color: board.color }
                        if board.pending_count > 0 {
                            span { class: "rail-badge", "aria-hidden": "true", "{board.pending_count}" }
                        }
                    }
                }
            }
            li {
                NewBoardLink { class: "rail-new", title: "Start a board",
                    Icon { paths: icon::PLUS, size: 16 }
                }
            }
        }
    }
}

/// `/` inside the app. Loading `/` from the server redirects before this
/// renders (see the app's `site::home`); this covers in-app links to it.
#[component]
pub fn Home() -> Element {
    rsx! { Redirect { to: use_my_boards().main_screen() } }
}
