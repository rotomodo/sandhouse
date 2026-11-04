//! The frame around every page: getting between Discover and your boards.
//!
//! - Discover is the feed: posts, people, search.
//! - Boards opens the board you were last in, or the list of your boards
//!   (`/boards`) if you aren't on one yet.
//!
//! On wide screens it's a rail down the left, Discord style, with a tile per
//! board you're on and one to start a board. Its top cell meets the top bar
//! to make a corner, boxed in by both their borders, and holds one button to
//! the other half: Discover while you're in your boards, Boards everywhere
//! else. On phones it's a Discover | Boards switch along
//! the bottom, and the board page's switcher stands in for the tiles.
//! Visitors who aren't signed in get neither on pages for reading
//! (`Route::is_simple`): there it's just the page and its simple top bar.
//!
//! `/` picks between them (see the app's `site::home`): where you were last
//! in your last board if you're on any, Discover if not. The Boards switch
//! goes there too.
//!
//! The boards you're on are loaded once here and shared (`MyBoardsState`),
//! for the rail, the board page's switcher and the boards list. So is who's
//! signed in (`use_me`), for every top bar, and refreshed as you move
//! around: top bars come and go with their pages, and one that loaded its
//! own would suspend each time, which inside a board left the old board's
//! bar on the page (see `BoardLoader`). So is the
//! voice channel you're in (`ui::voice`), so you stay in it as you move
//! around, the side panel Messages and the inbox open in on wide
//! screens (`ui::panels`), and the gateway that says when what's on screen
//! has changed (`ui::gateway`).

use dioxus::prelude::*;
use uuid::Uuid;

use models::{
    board::{LastPlace, MyBoards},
    conversation::InboxCounts,
    user::User,
};
use crate::{
    Route,
    components::{
        BoardTile, NewBoardLink, Redirect, VerifyEmailDialog,
        icon::{self, Icon},
    },
    cache::{Cache, Key, provide_cache, use_cache, use_cached},
    gateway::provide_gateway,
    history::{RouteTrail, Trail},
    pages::provide_feed_memory,
    panels::{PanelHost, provide_panels},
    swipes::use_swipes,
    voice::use_voice_provider,
};

/// The boards the signed-in user is on; `None` when signed out.
#[derive(Clone, Copy)]
pub(crate) struct MyBoardsState {
    pub boards: Signal<Option<MyBoards>>,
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
        if let Ok(fresh) = api::boards::my_boards().await {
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
        let same = boards.peek().as_ref().is_some_and(|mine| mine.last_visited == Some(id) && mine.place(id) == Some(&path));
        if same {
            return;
        }
        spawn({
            let path = path.clone();
            async move {
                let _ = api::boards::record_place(id, path).await;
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

    /// The screen left of Messages on phones (`components::ScreenBar`, and
    /// swiping): what's open in your last board, or Discover if you aren't on
    /// one.
    pub fn main_screen(self) -> Route {
        let on_a_board = self.boards.read().as_ref().is_some_and(|mine| mine.last_visited.is_some());
        if on_a_board { self.target() } else { Route::discover() }
    }

    /// Where the Boards switch and `/` go: where you were last in the last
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
    /// Messages, account pages and the like: neither half of the phone
    /// switch is lit, and the corner offers Boards.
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
    // Resolved during server rendering, so the rail and the top bar arrive
    // filled in. Signed in, kept (on disk too, in the apps), so the app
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
    let my_boards = use_context_provider(|| MyBoardsState { boards });
    let mut me = use_signal(|| initial_me);
    use_context_provider(|| Me(me));
    // Checked again on each new page, in the background: a new name or
    // avatar, or an email confirmed in another tab, shows up as you go.
    // Signed out meanwhile (the session ran out), nothing kept is yours
    // any more.
    let route = use_route::<Route>();
    use_effect(use_reactive!(|route| {
        let _ = route;
        spawn(async move {
            if let Ok(fresh) = api::current_user().await
                && *me.peek() != fresh
            {
                if fresh.is_none() {
                    forget_saved(cache, my_boards);
                }
                me.set(fresh);
            }
        });
    }));
    // Shown from the cache: your boards may have changed too. (The counts
    // follow when the gateway connects.)
    use_hook(move || {
        if stale {
            my_boards.refresh();
        }
    });
    // Hearing what's changed, for every page's checks for news; the dots'
    // too, so before the panels.
    provide_gateway(me);
    use_voice_provider();
    // Phones: swiping between a board's nav, what's open, Messages and the
    // inbox.
    use_swipes(use_my_boards());
    // Both outlive the page on screen: the feed as you left it, and the
    // page you came from.
    provide_feed_memory();
    use_context_provider(|| Trail { prev: Signal::new(None) });
    // Messages and the inbox on wide screens, and the top bar's dots.
    let panels = provide_panels(counts, me.peek().as_ref().map(|me| me.id));
    // What's shown is what's kept, while signed in.
    use_effect(move || {
        let kept = (boards(), me(), (panels.counts)());
        if kept.1.is_some() {
            cache.put(Key::Shell, kept);
        }
    });
    // A visitor on a page for reading: no rail or switch, just the page.
    let bare = route.is_simple() && me.read().is_none();
    // The apps' notifications, for whoever's signed in (not a guest).
    let notified = me.read().as_ref().filter(|me| !me.is_guest).map(|me| me.id);

    rsx! {
        RouteTrail {}
        if !bare {
            Rail {}
        }
        Outlet::<Route> {}
        PanelHost {}
        if !bare {
            SpaceBar {}
        }
        // What "Start a board" opens until your email is confirmed.
        VerifyEmailDialog {}
        if let Some(id) = notified {
            Notifications { key: "{id}", me: id }
        }
    }
}

#[cfg(feature = "native")]
use crate::native::notify::Notifications;

/// Notifications outside the window are the apps' (`native::notify`).
#[cfg(not(feature = "native"))]
#[component]
fn Notifications(me: Uuid) -> Element {
    let _ = me;
    rsx! {}
}

/// Wide screens: the corner button, then your boards, then a button to
/// start one.
#[component]
fn Rail() -> Element {
    let state = use_my_boards();
    let route = use_route::<Route>();
    let open = route.board_id();
    let boards = state.boards.read().as_ref().map(|mine| mine.boards.clone()).unwrap_or_default();

    rsx! {
        nav { class: "rail", "aria-label": "Discover and your boards",
            div { class: "rail-corner",
                if side(&route) == Side::Boards {
                    Link {
                        class: "rail-corner-button",
                        to: Route::discover(),
                        title: "Discover",
                        "aria-label": "Discover",
                        Icon { paths: icon::PEOPLE, size: 24 }
                    }
                } else {
                    Link {
                        class: "rail-corner-button",
                        to: state.target(),
                        title: "Boards",
                        "aria-label": "Boards",
                        Icon { paths: icon::BOARDS, size: 24 }
                    }
                }
            }
            div { class: "rail-list",
                ul { class: "rail-boards",
                    for board in boards {
                        li { key: "{board.id}",
                            Link {
                                class: if open == Some(board.id) { "rail-board rail-board-open" } else { "rail-board" },
                                to: Route::BoardPage { id: board.id },
                                title: "{board.name}",
                                "aria-label": "{board.name}",
                                BoardTile { id: board.id, name: board.name.clone(), size: 44, image: board.image_url.clone(), color: board.color }
                                if board.pending_count > 0 {
                                    span { class: "rail-badge", "aria-label": "{board.pending_count} asking to join",
                                        "{board.pending_count}"
                                    }
                                }
                            }
                        }
                    }
                    li {
                        NewBoardLink {
                            class: if route == (Route::NewBoard {}) { "rail-new rail-new-open" } else { "rail-new" },
                            title: "Start a board",
                            Icon { paths: icon::PLUS }
                        }
                    }
                }
            }
        }
    }
}

/// Phones: just the switch, along the bottom. The board page's switcher
/// stands in for the rail's tiles.
#[component]
fn SpaceBar() -> Element {
    let state = use_my_boards();
    let route = use_route::<Route>();
    let pending = state.boards.read().as_ref().map_or(0, MyBoards::pending_count);
    rsx! {
        nav { class: "spacebar", "aria-label": "Discover and your boards",
            Switch { side: side(&route), boards_to: state.target(), pending }
        }
    }
}

/// The two big buttons. `pending` puts a count of join requests on Boards
/// (the rail shows them per board instead).
#[component]
fn Switch(side: Side, boards_to: Route, pending: i64) -> Element {
    rsx! {
        div { class: "switch",
            Link {
                class: if side == Side::Discover { "switch-item switch-item-on" } else { "switch-item" },
                to: Route::discover(),
                "aria-current": if side == Side::Discover { "page" },
                Icon { paths: icon::PEOPLE, size: 22 }
                span { "Discover" }
            }
            Link {
                class: if side == Side::Boards { "switch-item switch-item-on" } else { "switch-item" },
                to: boards_to,
                "aria-current": if side == Side::Boards { "page" },
                Icon { paths: icon::BOARDS, size: 22 }
                span { "Boards" }
                if pending > 0 {
                    span { class: "rail-badge", "aria-label": "{pending} asking to join", "{pending}" }
                }
            }
        }
    }
}

/// `/` inside the app. Loading `/` from the server redirects before this
/// renders (see the app's `site::home`); this covers in-app links to it.
#[component]
pub fn Home() -> Element {
    let state = use_my_boards();
    let on_a_board = state.boards.peek().as_ref().is_some_and(|mine| mine.last_visited.is_some());
    let to = if on_a_board { state.target() } else { Route::discover() };
    rsx! { Redirect { to } }
}
