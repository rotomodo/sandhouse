//! Swiping between the phone layout's four screens, left to right:
//!
//! 1. A board's nav: its overview, with the side panel (`BoardPage`).
//! 2. What's open in it: a channel, a space, a page (`Route::is_place`).
//! 3. Messages.
//! 4. The inbox.
//!
//! The finger drags the screens like pages: moving right shows the one to
//! the left. From what's open that's the board's nav (as its back arrow
//! does), and moving left goes on to Messages, then the inbox. Same in the
//! app and the browser at phone width. `swipes.js` moves the screen with the
//! finger and decides when a swipe goes through; this says which ways lead
//! anywhere from each screen, and where.

use dioxus::prelude::*;

use crate::ui::{Route, shell::MyBoardsState};

const ENGINE: &str = include_str!("swipes.js");

/// Which way the finger moved.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Finger {
    Left,
    Right,
}

/// Listens for swipes for as long as the shell is up. Phones only, which
/// `swipes.js` checks for itself, so a window resized to phone width
/// starts swiping without a reload.
pub(crate) fn use_swipes(boards: MyBoardsState) {
    // Installed first, so it's there for the effect below.
    use_effect(move || {
        let engine = ENGINE.replace("__IN_APP__", if cfg!(feature = "native") { "true" } else { "false" });
        let mut swipes = document::eval(&format!("{engine}\nawait new Promise(() => {{}});"));
        spawn(async move {
            while let Ok(way) = swipes.recv::<String>().await {
                let finger = match way.as_str() {
                    "left" => Finger::Left,
                    "right" => Finger::Right,
                    _ => continue,
                };
                let here = router().current::<Route>();
                if let Some(to) = next(&here, finger, |board| boards.place(board), || main(boards)) {
                    navigator().push(to);
                }
            }
        });
    });

    // On every new screen (and when where you were last changes): tell the
    // engine which ways lead anywhere, and let a screen swiped to slide in.
    let route = use_route::<Route>();
    use_effect(use_reactive!(|route| {
        let way = |finger| next(&route, finger, |board| boards.place(board), || main(boards)).is_some();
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

/// Where a swipe from `here` leads, if anywhere. `place` is where you were
/// last in a board, and `main` what's open in the last board (see above).
fn next(
    here: &Route,
    finger: Finger,
    place: impl FnOnce(uuid::Uuid) -> Option<Route>,
    main: impl FnOnce() -> Option<Route>,
) -> Option<Route> {
    use Finger::{Left, Right};
    match (here, finger) {
        // The nav: on to what was open in this board.
        (Route::BoardPage { id }, Left) => place(*id),
        (Route::BoardPage { .. }, Right) => None,
        // What's open in a board: back to its nav, or on to Messages.
        (route, Right) if route.board_id().is_some() => route.board_id().map(|id| Route::BoardPage { id }),
        (route, Left) if route.board_id().is_some() => Some(Route::Inbox {}),
        // Messages: back to the board, or on to the inbox. In a conversation,
        // back to the list first.
        (Route::Inbox {} | Route::Requests {}, Right) => main(),
        (Route::Inbox {} | Route::Requests {}, Left) => Some(Route::InboxPage {}),
        (Route::Thread { .. } | Route::NewMessage { .. }, Right) => Some(Route::Inbox {}),
        // The inbox: back to Messages.
        (Route::InboxPage {}, Right) => Some(Route::Inbox {}),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Finger::*, next};
    use crate::ui::Route;
    use uuid::Uuid;

    #[test]
    fn swipes_move_along_nav_main_messages_inbox() {
        let board = Uuid::new_v4();
        let general = Route::TextChannel { id: board, channel: Uuid::new_v4() };
        let place = |_| Some(general.clone());
        let main = || Some(general.clone());
        let go = |here: &Route, finger| next(here, finger, place, main);

        let nav = Route::BoardPage { id: board };
        assert_eq!(go(&nav, Left), Some(general.clone()));
        assert_eq!(go(&nav, Right), None);
        assert_eq!(go(&general, Right), Some(nav.clone()));
        assert_eq!(go(&general, Left), Some(Route::Inbox {}));
        assert_eq!(go(&Route::Inbox {}, Right), Some(general.clone()));
        assert_eq!(go(&Route::Inbox {}, Left), Some(Route::InboxPage {}));
        assert_eq!(go(&Route::InboxPage {}, Right), Some(Route::Inbox {}));
        assert_eq!(go(&Route::InboxPage {}, Left), None);
        assert_eq!(go(&Route::Thread { id: Uuid::new_v4() }, Right), Some(Route::Inbox {}));

        // Nowhere to go from the nav of a board with nothing opened yet, and
        // none of this off the boards and messages (Discover, say).
        assert_eq!(next(&nav, Left, |_| None, main), None);
        assert_eq!(go(&Route::discover(), Left), None);
        assert_eq!(go(&Route::discover(), Right), None);
    }
}
