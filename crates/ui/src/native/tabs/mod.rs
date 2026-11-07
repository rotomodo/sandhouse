//! Tabs in the desktop app: a strip down the window's right edge, one tile
//! per tab, to keep a few pages open and flip between them without a
//! second window.
//!
//! - **One router, many histories** (`history`): the main window's router
//!   history is `TabbedHistory`, which keeps a Back / Forward stack per
//!   tab and shows the router only the open tab's. Following a link
//!   changes the open tab, as in a browser; Back and the back arrows stay
//!   inside it. Switching tabs points the router at another tab's page.
//! - **Pages load again on the way back.** Only the open tab's page is
//!   drawn; a tab you come back to is drawn afresh. What was loaded is
//!   still cached (`ui::cache`), so it shows at once, and it's scrolled
//!   back to where you left it (`strip`'s script). Keeping hidden pages
//!   alive would mean every page tolerating copies of itself in the
//!   document: its scripts look things up in the whole document, listen
//!   for keys on the window and size themselves by the window's scroll.
//! - **The strip** (`strip`): on wide windows the tabs can show names
//!   too; on narrower ones they're icons only, and on phone-sized windows
//!   the strip goes (tabs.css). The keys: Ctrl+Tab back to the last tab
//!   (held, further back, most recent first), Ctrl+1–9, Ctrl+T, Ctrl+W,
//!   and Ctrl+click or a middle click on a link for a new tab (Cmd for
//!   Ctrl on the Mac, except Ctrl+Tab).
//! - **Kept between launches** (`saved`), for whoever was signed in: the
//!   app opens on the tab that was open.
//!
//! The main window only, and only for someone signed in (`ui::shell`).

use std::rc::Rc;

use dioxus::history::History;
use dioxus::prelude::*;

use crate::Route;

mod history;
mod saved;
mod strip;

use history::TabbedHistory;
pub use strip::TabStrip;

/// The tabs, for the strip and whatever opens one; the same
/// `TabbedHistory` the router has.
#[derive(Clone)]
struct TabsHandle {
    history: Rc<TabbedHistory>,
    /// Bumped for changes the route doesn't show (a tab opened behind,
    /// closed, moved, renamed), so the strip draws again.
    version: Signal<u64>,
    /// The tab just opened behind the open one, which slides in.
    arriving: Signal<Option<u64>>,
}

impl TabsHandle {
    /// `path` in a new tab just after the open one, which stays open, as
    /// a Ctrl+click does in a browser. Nothing for a path that isn't one
    /// of the app's pages.
    fn open_in_background(&self, path: String) {
        if path.parse::<Route>().is_err() {
            return;
        }
        let id = self.history.change(false, |tabs| tabs.open(path));
        let (mut version, mut arriving) = (self.version, self.arriving);
        arriving.set(Some(id));
        version += 1;
    }
}

/// Makes the tabs the router's history. Once, in the main window, above
/// the router (`ui::Session`).
pub fn use_tabs_provider() {
    use_hook(|| {
        let history = Rc::new(TabbedHistory::new());
        provide_context(history.clone() as Rc<dyn History>);
        provide_context(TabsHandle { history, version: Signal::new(0), arriving: Signal::new(None) });
    });
}

/// Opens a page in a new tab, behind the open one: what a menu's "Open in
/// new tab" does (`components::DropdownNewTab`). None where there are no
/// tabs (another window).
pub(crate) fn use_open_in_tab() -> Option<impl Fn(Route) + Clone + 'static> {
    let handle = try_use_context::<TabsHandle>()?;
    Some(move |route: Route| handle.open_in_background(route.to_string()))
}
