//! Swiping between the phone layout's four screens, left to right:
//!
//! 1. A board's nav: its side panel, showing what's open lit up
//!    (`PhoneNav`).
//! 2. What's open in it: the overview, a channel, a space, a page
//!    (`Route::is_place`), or settings and the like.
//! 3. Messages.
//! 4. The inbox.
//!
//! The nav isn't a page of its own: it's a drawer under whatever's open
//! (board.css), so it can show where you are, and it closes again when you
//! open something (or the same thing) from it. The finger drags the drawer
//! itself, in `swipes.js`, which says "open" or "close" once it's at rest.
//!
//! The finger drags the screens like pages: moving right shows the one to
//! the left. From what's open that's the board's nav (as its back arrow
//! does), and moving left goes on to Messages, then the inbox. Same in the
//! app and the browser at phone width. `swipes.js` moves the screen with the
//! finger and decides when a swipe goes through; this says which ways lead
//! anywhere from each screen, and where.

use dioxus::prelude::*;

use crate::{Route, shell::MyBoardsState};

const ENGINE: &str = include_str!("swipes.js");

/// Whether a board's nav is open over what's open in it, on phones. Closed
/// again on every new page.
#[derive(Clone, Copy)]
pub(crate) struct PhoneNav(pub Signal<bool>);

impl PhoneNav {
    pub fn is_open(self) -> bool {
        *self.0.read()
    }

    pub fn open(self) {
        let mut open = self.0;
        open.set(true);
    }

    pub fn close(self) {
        let mut open = self.0;
        if *open.peek() {
            open.set(false);
        }
    }
}

pub(crate) fn use_phone_nav() -> PhoneNav {
    use_context()
}

/// Which way the finger moved.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Finger {
    Left,
    Right,
}

/// Where a swipe goes.
#[derive(Clone, PartialEq, Debug)]
enum Move {
    To(Route),
    /// Opens (`true`) or closes the board's nav, staying on the same page.
    Nav(bool),
}

/// Listens for swipes for as long as the shell is up, and provides
/// `PhoneNav`. Phones only, which `swipes.js` checks for itself, so a window
/// resized to phone width starts swiping without a reload.
pub(crate) fn use_swipes(boards: MyBoardsState) {
    let nav = use_context_provider(|| PhoneNav(Signal::new(false)));

    // Installed first, so it's there for the effects below.
    use_effect(move || {
        let engine = ENGINE.replace("__IN_APP__", if cfg!(feature = "native") { "true" } else { "false" });
        let mut swipes = document::eval(&format!("{engine}\nawait new Promise(() => {{}});"));
        spawn(async move {
            while let Ok(way) = swipes.recv::<String>().await {
                let finger = match way.as_str() {
                    "left" => Finger::Left,
                    "right" => Finger::Right,
                    // The drawer dragged open, or shut (or a link in it
                    // tapped: what it opens fills the screen, even when
                    // it's what was open already).
                    "open" => {
                        nav.open();
                        continue;
                    }
                    "close" => {
                        nav.close();
                        continue;
                    }
                    _ => continue,
                };
                let here = router().current::<Route>();
                // Read before the match: a borrow in its head would last
                // through the arms, which write to it.
                let open = *nav.0.peek();
                let moved = next(&here, open, finger, || main(boards));
                if moved.is_some() {
                    crate::haptics::play(crate::haptics::Haptic::Selection);
                }
                match moved {
                    Some(Move::To(to)) => {
                        navigator().push(to);
                    }
                    Some(Move::Nav(true)) => nav.open(),
                    Some(Move::Nav(false)) => nav.close(),
                    None => {}
                }
            }
        });
    });

    // A new page is never under the nav.
    let route = use_route::<Route>();
    use_effect(use_reactive!(|route| {
        let _ = route;
        nav.close();
    }));

    // On every new screen (and when where you were last changes): tell the
    // engine which ways lead anywhere, and let a screen swiped to slide in.
    use_effect(use_reactive!(|route| {
        let open = nav.is_open();
        let way = |finger| next(&route, open, finger, || main(boards)).is_some();
        let (left, right) = (way(Finger::Left), way(Finger::Right));
        document::eval(&format!(
            "window.shSwipeCan = {{ left: {left}, right: {right} }}; window.shSwipeArrived && window.shSwipeArrived();"
        ));
    }));
}

/// What's open in the last board you were in: the screen to the left of
/// Messages. `None` when you aren't on a board.
fn main(boards: MyBoardsState) -> Option<Route> {
    boards.boards.read().as_ref()?.last_visited?;
    Some(boards.target())
}

/// Where a swipe from `here` leads, if anywhere. `nav` is whether the
/// board's nav is open over it, and `main` what's open in the last board
/// (see above).
fn next(here: &Route, nav: bool, finger: Finger, main: impl FnOnce() -> Option<Route>) -> Option<Move> {
    use Finger::{Left, Right};
    let in_board = here.board_id().is_some();
    match (here, finger) {
        // The nav: back to what's open under it.
        _ if in_board && nav => (finger == Left).then_some(Move::Nav(false)),
        // What's open in a board: its nav, or on to Messages.
        (_, Right) if in_board => Some(Move::Nav(true)),
        (_, Left) if in_board => Some(Move::To(Route::Inbox {})),
        // Messages: back to the board, or on to the inbox. In a conversation,
        // back to the list first.
        (Route::Inbox {} | Route::Requests {}, Right) => main().map(Move::To),
        (Route::Inbox {} | Route::Requests {}, Left) => Some(Move::To(Route::InboxPage {})),
        (Route::Thread { .. } | Route::NewMessage { .. }, Right) => Some(Move::To(Route::Inbox {})),
        // The inbox: back to Messages.
        (Route::InboxPage {}, Right) => Some(Move::To(Route::Inbox {})),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Finger::*, Move, next};
    use crate::Route;
    use uuid::Uuid;

    #[test]
    fn swipes_move_along_nav_main_messages_inbox() {
        let board = Uuid::new_v4();
        let general = Route::TextChannel { id: board, channel: Uuid::new_v4() };
        let overview = Route::BoardPage { id: board };
        let main = || Some(general.clone());
        let go = |here: &Route, finger| next(here, false, finger, main);
        let to = |route: Route| Some(Move::To(route));

        // What's open, the overview included: the nav to the left, Messages
        // to the right.
        for open in [&general, &overview] {
            assert_eq!(go(open, Right), Some(Move::Nav(true)));
            assert_eq!(go(open, Left), to(Route::Inbox {}));
            // The nav, over it: back to it, and nothing further left.
            assert_eq!(next(open, true, Left, main), Some(Move::Nav(false)));
            assert_eq!(next(open, true, Right, main), None);
        }
        assert_eq!(go(&Route::Inbox {}, Right), to(general.clone()));
        assert_eq!(go(&Route::Inbox {}, Left), to(Route::InboxPage {}));
        assert_eq!(go(&Route::InboxPage {}, Right), to(Route::Inbox {}));
        assert_eq!(go(&Route::InboxPage {}, Left), None);
        assert_eq!(go(&Route::Thread { id: Uuid::new_v4() }, Right), to(Route::Inbox {}));

        // Not on a board yet: Messages leads nowhere to the right. And none
        // of this off the boards and messages (Discover, say).
        assert_eq!(next(&Route::Inbox {}, false, Right, || None), None);
        assert_eq!(go(&Route::discover(), Left), None);
        assert_eq!(go(&Route::discover(), Right), None);
    }
}
