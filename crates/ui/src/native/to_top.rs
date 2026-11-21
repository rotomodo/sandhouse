//! A new page starts at the top. The browser's history (`WebHistory`)
//! scrolls there on every push; the apps' (the desktop's tabs, Dioxus's
//! `MemoryHistory` on iOS and in second windows) don't, so a post opened
//! from far down the feed showed scrolled as far down. Back is left as it
//! is: the page it goes to scrolls where it was itself (`ui::history`,
//! the desktop's tabs). So it can, a push notes where the page left was
//! scrolled to, and every move notes whether it was Back
//! (`history::arrived`).

use std::{rc::Rc, sync::Arc};

use dioxus::{history::History, prelude::*};

/// The history the router would use, scrolling to the top on a push.
/// Once, below whatever provides the history and above the router.
pub fn use_to_top_on_push() {
    use_hook(|| {
        let inner = dioxus::history::history();
        provide_context(Rc::new(ToTopOnPush(inner)) as Rc<dyn History>);
    });
}

struct ToTopOnPush(Rc<dyn History>);

impl History for ToTopOnPush {
    fn current_route(&self) -> String {
        self.0.current_route()
    }

    fn current_prefix(&self) -> Option<String> {
        self.0.current_prefix()
    }

    fn can_go_back(&self) -> bool {
        self.0.can_go_back()
    }

    fn go_back(&self) {
        self.0.go_back();
        crate::history::arrived(true);
    }

    fn can_go_forward(&self) -> bool {
        self.0.can_go_forward()
    }

    fn go_forward(&self) {
        self.0.go_forward();
        crate::history::arrived(false);
    }

    fn push(&self, route: String) {
        let left = self.0.current_route();
        self.0.push(route);
        crate::history::arrived(false);
        let scroll = document::eval(
            "const left = await dioxus.recv();
             (window.__shScroll ||= {})[left] = window.scrollY;
             window.scrollTo(0, 0);",
        );
        let _ = scroll.send(left);
    }

    fn replace(&self, path: String) {
        self.0.replace(path);
    }

    fn external(&self, url: String) -> bool {
        self.0.external(url)
    }

    fn updater(&self, callback: Arc<dyn Fn() + Send + Sync>) {
        self.0.updater(callback);
    }

    fn include_prevent_default(&self) -> bool {
        self.0.include_prevent_default()
    }
}
