//! Swiping on phones, to go back.
//!
//! Inside a board, back is its nav: its side panel, showing what's open lit
//! up (`PhoneNav`). The nav isn't a page of its own: it's a drawer under
//! whatever's open (board.css), kept there so it's there at once, and it
//! closes again when you open something (or the same thing) from it, or
//! swipe the other way. The finger drags the drawer itself, in `swipes.js`,
//! which says "open" or "close" once it's at rest.
//!
//! Anywhere else, the finger moving right goes Back, to wherever you came
//! from (Messages or the inbox from a board's overview: back to the
//! overview), when Back stays in the app. The page comes back from what's
//! kept (`ui::cache`), so it's there at once too. Moving left leads nowhere.
//!
//! On a canvas (a diagram, a sketch) sideways drags pan and draw, so no
//! swipe leads anywhere, except closing the nav once it's open over one.
//! Same in the app and the browser at phone width. `swipes.js` moves the
//! screen with the finger and decides when a swipe goes through; this says
//! which ways lead anywhere from each screen.

use dioxus::prelude::*;

use crate::{Route, history};

const ENGINE: &str = include_str!("swipes.js");

/// Whether a board's nav is open over what's open in it, on phones. Closed
/// again on every new page, unless asked to open on it (`open_on_arrival`),
/// or it's the page last left with the nav open and you came back to it
/// (`2`): the nav isn't a page of its own, so without that Back from
/// Messages opened from the nav would land on what was under it.
#[derive(Clone, Copy)]
pub(crate) struct PhoneNav(pub Signal<bool>, Signal<bool>, Signal<Option<Route>>);

impl PhoneNav {
    pub fn is_open(self) -> bool {
        *self.0.read()
    }

    /// Opens the nav on the next page instead of closing it: switching
    /// boards from the nav lands on the new board's nav.
    pub fn open_on_arrival(self) {
        let mut arrival = self.1;
        arrival.set(true);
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
#[derive(Clone, Copy, PartialEq, Debug)]
enum Move {
    /// Back in history, when that stays in the app.
    Back,
    /// Opens (`true`) or closes the board's nav, staying on the same page.
    Nav(bool),
}

/// Listens for swipes for as long as the shell is up, and provides
/// `PhoneNav`. Phones only, which `swipes.js` checks for itself, so a window
/// resized to phone width starts swiping without a reload.
pub(crate) fn use_swipes() {
    let nav = use_context_provider(|| PhoneNav(Signal::new(false), Signal::new(false), Signal::new(None)));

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
                let open = *nav.0.peek();
                let moved = next(&here, open, finger);
                if moved.is_some() {
                    crate::haptics::play(crate::haptics::Haptic::Selection);
                }
                match moved {
                    // Only offered when Back stays in the app (below).
                    Some(Move::Back) => history::go_back(),
                    Some(Move::Nav(true)) => nav.open(),
                    Some(Move::Nav(false)) => nav.close(),
                    None => {}
                }
            }
        });
    });

    // A new page is never under the nav, unless it was asked for, or
    // it's Back to where the nav was left open.
    let route = use_route::<Route>();
    let mut here = use_signal(|| None::<Route>);
    use_effect(use_reactive!(|route| {
        let left = here.replace(Some(route.clone()));
        if left.as_ref() == Some(&route) {
            return;
        }
        let mut left_open = nav.2;
        if *nav.0.peek() {
            left_open.set(left);
        }
        let mut arrival = nav.1;
        if *arrival.peek() {
            arrival.set(false);
            nav.open();
            return;
        }
        nav.close();
        let returning = left_open.peek().as_ref() == Some(&route);
        spawn(async move {
            // Asked on every arrival, so the app's own Back is forgotten.
            if history::came_back().await && returning && router().current::<Route>() == route {
                left_open.set(None);
                nav.open();
            }
        });
    }));

    // On every new screen: tell the engine which ways lead anywhere, and
    // let a screen swiped to slide in.
    use_effect(use_reactive!(|route| {
        let open = nav.is_open();
        // A JS expression: Back's count lives there on the web.
        let way = |finger| match next(&route, open, finger) {
            Some(Move::Back) => history::can_go_back_js(),
            Some(Move::Nav(_)) => "true".to_owned(),
            None => "false".to_owned(),
        };
        let (left, right) = (way(Finger::Left), way(Finger::Right));
        document::eval(&format!(
            "window.shSwipeCan = {{ left: {left}, right: {right} }}; window.shSwipeArrived && window.shSwipeArrived();"
        ));
    }));
}

/// Where a swipe from `here` leads, if anywhere. `nav` is whether the
/// board's nav is open over it.
fn next(here: &Route, nav: bool, finger: Finger) -> Option<Move> {
    use Finger::{Left, Right};
    let in_board = here.board_id().is_some();
    match finger {
        // The nav: back to what's open under it.
        _ if in_board && nav => (finger == Left).then_some(Move::Nav(false)),
        // A canvas: sideways drags pan and draw, so they lead nowhere.
        _ if is_canvas(here) => None,
        // What's open in a board: its nav.
        Right if in_board => Some(Move::Nav(true)),
        Right => Some(Move::Back),
        Left => None,
    }
}

/// Screens that are a canvas to draw or pan on: a diagram or a sketch.
fn is_canvas(here: &Route) -> bool {
    matches!(here, Route::DiagramPage { .. } | Route::SketchPage { .. } | Route::PublicDiagramPage { .. })
}

#[cfg(test)]
mod tests {
    use super::{Finger::*, Move, next};
    use crate::Route;
    use uuid::Uuid;

    #[test]
    fn swipes_go_back() {
        let board = Uuid::new_v4();
        let general = Route::TextChannel { id: board, channel: Uuid::new_v4() };
        let overview = Route::BoardPage { id: board };

        // What's open in a board, the overview included: its nav to the
        // left, nothing to the right. The nav, over it: back to it.
        for open in [&general, &overview] {
            assert_eq!(next(open, false, Right), Some(Move::Nav(true)));
            assert_eq!(next(open, false, Left), None);
            assert_eq!(next(open, true, Left), Some(Move::Nav(false)));
            assert_eq!(next(open, true, Right), None);
        }
        // Anywhere else, Messages and the inbox included: Back, and
        // nothing the other way.
        for here in [
            Route::Inbox {},
            Route::InboxPage {},
            Route::Thread { id: Uuid::new_v4() },
            Route::DirectThread { id: Uuid::new_v4(), thread: Uuid::new_v4() },
            Route::discover(),
        ] {
            assert_eq!(next(&here, false, Right), Some(Move::Back));
            assert_eq!(next(&here, false, Left), None);
        }
        // A canvas: neither way, but the nav, opened over it by its
        // button, still closes with a swipe.
        for canvas in [
            Route::DiagramPage { id: board, diagram: Uuid::new_v4() },
            Route::SketchPage { id: board, sketch: Uuid::new_v4() },
            Route::PublicDiagramPage { diagram: Uuid::new_v4() },
        ] {
            assert_eq!(next(&canvas, false, Right), None);
            assert_eq!(next(&canvas, false, Left), None);
        }
        let sketch = Route::SketchPage { id: board, sketch: Uuid::new_v4() };
        assert_eq!(next(&sketch, true, Left), Some(Move::Nav(false)));
    }
}
