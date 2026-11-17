//! The tabs themselves, and the router's history over them: each tab has
//! its own Back and Forward, and the router only ever sees the open one's.

use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};

use dioxus::history::History;
use uuid::Uuid;

use super::saved::{self, Saved, SavedTab};

/// Where a page was scrolled, element by element (`"window"` for the page
/// itself), as `strip`'s script reads and puts back.
pub(super) type Scroll = Vec<(String, f64)>;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tab {
    pub id: u64,
    /// The page open in it.
    pub path: String,
    /// What the page called itself last time it was open (`strip::name`);
    /// empty until then.
    pub title: String,
    back: Vec<String>,
    forward: Vec<String>,
    /// Where it was scrolled when you left it, for coming back.
    pub scroll: Scroll,
}

impl Tab {
    fn new(id: u64, path: String, title: String) -> Self {
        Self { id, path, title, back: Vec::new(), forward: Vec::new(), scroll: Vec::new() }
    }
}

/// The tabs, in the strip's order, and which is open. Never empty.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tabs {
    pub tabs: Vec<Tab>,
    pub active: u64,
    /// Every tab's id, the most recently open first: what Ctrl+Tab steps
    /// through, and where closing the open tab goes.
    pub recent: Vec<u64>,
    next: u64,
}

impl Tabs {
    pub fn new(path: String) -> Self {
        Self { tabs: vec![Tab::new(1, path, String::new())], active: 1, recent: vec![1], next: 2 }
    }

    fn from_saved(tabs: Vec<SavedTab>, active: usize) -> Option<Self> {
        if tabs.is_empty() {
            return None;
        }
        // Names saved before tabs could read the page's title were all
        // Dioxus's default: none, so they show their board's name again.
        let named = |title: String| if title == super::DEFAULT_TITLE { String::new() } else { title };
        let tabs: Vec<Tab> =
            tabs.into_iter().zip(1..).map(|(tab, id)| Tab::new(id, tab.path, named(tab.title))).collect();
        let active = tabs.get(active).unwrap_or(&tabs[0]).id;
        let mut recent: Vec<u64> = tabs.iter().map(|tab| tab.id).collect();
        recent.retain(|&id| id != active);
        recent.insert(0, active);
        let next = tabs.len() as u64 + 1;
        Some(Self { tabs, active, recent, next })
    }

    pub fn open_tab(&self) -> &Tab {
        self.tabs.iter().find(|tab| tab.id == self.active).expect("the open tab is one of the tabs")
    }

    pub(super) fn open_tab_mut(&mut self) -> &mut Tab {
        let active = self.active;
        self.tabs.iter_mut().find(|tab| tab.id == active).expect("the open tab is one of the tabs")
    }

    pub fn get(&self, id: u64) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// A link followed in the open tab.
    fn push(&mut self, path: String) {
        let tab = self.open_tab_mut();
        if tab.path == path {
            return;
        }
        let old = std::mem::replace(&mut tab.path, path);
        tab.back.push(old);
        tab.forward.clear();
    }

    fn replace(&mut self, path: String) {
        self.open_tab_mut().path = path;
    }

    fn go_back(&mut self) {
        let tab = self.open_tab_mut();
        if let Some(last) = tab.back.pop() {
            let old = std::mem::replace(&mut tab.path, last);
            tab.forward.push(old);
        }
    }

    fn go_forward(&mut self) {
        let tab = self.open_tab_mut();
        if let Some(next) = tab.forward.pop() {
            let old = std::mem::replace(&mut tab.path, next);
            tab.back.push(old);
        }
    }

    /// A new tab on `path`, just after the open one. It's the next in
    /// line for Ctrl+Tab, but stays in the background until `switch_to`.
    pub fn open(&mut self, path: String) -> u64 {
        let id = self.next;
        self.next += 1;
        let at = self.tabs.iter().position(|tab| tab.id == self.active).map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(at, Tab::new(id, path, String::new()));
        self.recent.insert(1.min(self.recent.len()), id);
        id
    }

    /// Opens tab `id`. False if it's already open, or gone.
    pub fn switch_to(&mut self, id: u64) -> bool {
        if id == self.active || self.get(id).is_none() {
            return false;
        }
        self.active = id;
        self.recent.retain(|&other| other != id);
        self.recent.insert(0, id);
        true
    }

    /// Closes tab `id`, unless it's the last. Closing the open one opens
    /// the one before it in `recent`.
    pub fn close(&mut self, id: u64) -> bool {
        if self.tabs.len() == 1 || self.get(id).is_none() {
            return false;
        }
        self.tabs.retain(|tab| tab.id != id);
        self.recent.retain(|&other| other != id);
        if self.active == id {
            self.active = self.recent[0];
        }
        true
    }

    /// Moves tab `id` to `index` in the strip.
    pub fn move_to(&mut self, id: u64, index: usize) -> bool {
        let Some(from) = self.tabs.iter().position(|tab| tab.id == id) else { return false };
        let to = index.min(self.tabs.len() - 1);
        if from == to {
            return false;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        true
    }

    fn saved(&self, user: Uuid, wide: bool) -> Saved {
        Saved {
            user,
            tabs: self.tabs.iter().map(|tab| SavedTab { path: tab.path.clone(), title: tab.title.clone() }).collect(),
            active: self.tabs.iter().position(|tab| tab.id == self.active).unwrap_or(0),
            wide,
        }
    }
}

/// The main window's router history (`ui::Session` provides it): the tabs,
/// shared with the strip, which reads and changes them through the same
/// `Rc`.
pub struct TabbedHistory {
    tabs: RefCell<Tabs>,
    /// The router's: re-renders whatever reads the route.
    updater: RefCell<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Whose tabs they are, once the strip has said; they're saved for
    /// them as they change.
    owner: Cell<Option<Uuid>>,
    /// Names showing beside the icons (wide windows only; see tabs.css).
    wide: Cell<bool>,
    /// The tabs from last time, until the strip says whose they are.
    pending: RefCell<Option<Saved>>,
}

impl TabbedHistory {
    /// Opens on the page of the tab that was open last time, so the app
    /// comes back to it without passing through `/` (whose redirect would
    /// land on top of it). With nothing saved, on `/`, which takes you on
    /// to where you were (`ui::shell::Home`).
    pub fn new() -> Self {
        let pending = saved::load().filter(|saved| !saved.tabs.is_empty());
        let first = pending
            .as_ref()
            .map(|saved| saved.tabs.get(saved.active).unwrap_or(&saved.tabs[0]).path.clone())
            .unwrap_or_else(|| "/".to_owned());
        Self {
            tabs: RefCell::new(Tabs::new(first)),
            updater: RefCell::new(None),
            owner: Cell::new(None),
            wide: Cell::new(pending.as_ref().is_some_and(|saved| saved.wide)),
            pending: RefCell::new(pending),
        }
    }

    /// A copy of the tabs as they are now, for drawing.
    pub(super) fn tabs(&self) -> Tabs {
        self.tabs.borrow().clone()
    }

    /// The open tab's id, without copying every tab's history.
    pub(super) fn active(&self) -> u64 {
        self.tabs.borrow().active
    }

    pub(super) fn wide(&self) -> bool {
        self.wide.get()
    }

    /// Changes the tabs, saves them, and (when `route_changed`) has the
    /// router show the open tab's page.
    pub(super) fn change<T>(&self, route_changed: bool, change: impl FnOnce(&mut Tabs) -> T) -> T {
        let out = change(&mut self.tabs.borrow_mut());
        self.save();
        if route_changed {
            self.refresh();
        }
        out
    }

    pub(super) fn set_wide(&self, wide: bool) {
        self.wide.set(wide);
        self.save();
    }

    /// Has everything that reads the route draw again: the page, for a
    /// different open tab, and the strip.
    pub(super) fn refresh(&self) {
        let updater = self.updater.borrow().clone();
        if let Some(updater) = updater {
            updater();
        }
    }

    /// The tabs are `user`'s from now on. The first time, those from last
    /// time if they're `user`'s, or a fresh tab on `/` if they're someone
    /// else's (the page open now is theirs); after that, someone new
    /// signing in starts with one tab where they are. True if the open
    /// page changed.
    pub(super) fn claim(&self, user: Uuid) -> bool {
        if self.owner.replace(Some(user)) == Some(user) {
            return false;
        }
        let here = self.tabs.borrow().open_tab().path.clone();
        let tabs = match self.pending.take() {
            Some(saved) if saved.user == user => Tabs::from_saved(saved.tabs, saved.active),
            Some(_) => {
                self.wide.set(false);
                Some(Tabs::new("/".to_owned()))
            }
            None => None,
        };
        let tabs = tabs.unwrap_or_else(|| Tabs::new(here.clone()));
        let changed = tabs.open_tab().path != here;
        *self.tabs.borrow_mut() = tabs;
        self.save();
        changed
    }

    fn save(&self) {
        let Some(user) = self.owner.get() else { return };
        let saved = self.tabs.borrow().saved(user, self.wide.get());
        saved::store(&saved);
    }
}

impl History for TabbedHistory {
    fn current_route(&self) -> String {
        self.tabs.borrow().open_tab().path.clone()
    }

    fn can_go_back(&self) -> bool {
        !self.tabs.borrow().open_tab().back.is_empty()
    }

    fn go_back(&self) {
        self.change(false, Tabs::go_back);
    }

    fn can_go_forward(&self) -> bool {
        !self.tabs.borrow().open_tab().forward.is_empty()
    }

    fn go_forward(&self) {
        self.change(false, Tabs::go_forward);
    }

    fn push(&self, path: String) {
        self.change(false, |tabs| tabs.push(path));
    }

    fn replace(&self, path: String) {
        self.change(false, |tabs| tabs.replace(path));
    }

    fn updater(&self, callback: Arc<dyn Fn() + Send + Sync>) {
        *self.updater.borrow_mut() = Some(callback);
    }
}

#[cfg(test)]
mod tests {
    use super::{SavedTab, Tabs};

    fn paths(tabs: &Tabs) -> Vec<&str> {
        tabs.tabs.iter().map(|tab| tab.path.as_str()).collect()
    }

    #[test]
    fn each_tab_has_its_own_back_and_forward() {
        let mut tabs = Tabs::new("/a".into());
        tabs.push("/b".into());
        let second = tabs.open("/x".into());
        assert!(tabs.switch_to(second));
        tabs.push("/y".into());
        tabs.go_back();
        assert_eq!(tabs.open_tab().path, "/x");
        assert!(tabs.open_tab().back.is_empty());

        assert!(tabs.switch_to(1));
        assert_eq!(tabs.open_tab().path, "/b");
        tabs.go_back();
        assert_eq!(tabs.open_tab().path, "/a");
        tabs.go_forward();
        assert_eq!(tabs.open_tab().path, "/b");
        // Following a link drops what was ahead, and the same page twice
        // is one step.
        tabs.go_back();
        tabs.push("/c".into());
        tabs.push("/c".into());
        assert!(tabs.open_tab().forward.is_empty());
        assert_eq!(tabs.open_tab().back, vec!["/a".to_owned()]);
    }

    #[test]
    fn new_tabs_go_after_the_open_one_and_next_in_line() {
        let mut tabs = Tabs::new("/a".into());
        let b = tabs.open("/b".into());
        let c = tabs.open("/c".into());
        // Still on the first; the newest is right after it.
        assert_eq!(tabs.active, 1);
        assert_eq!(paths(&tabs), ["/a", "/c", "/b"]);
        assert_eq!(tabs.recent, [1, c, b]);
    }

    #[test]
    fn closing_the_open_tab_goes_back_to_the_last_one_open() {
        let mut tabs = Tabs::new("/a".into());
        let b = tabs.open("/b".into());
        let c = tabs.open("/c".into());
        tabs.switch_to(b);
        tabs.switch_to(c);
        assert!(tabs.close(c));
        assert_eq!(tabs.active, b);
        assert!(tabs.close(1));
        assert_eq!(tabs.active, b);
        // The last one stays.
        assert!(!tabs.close(b));
        assert_eq!(paths(&tabs), ["/b"]);
    }

    #[test]
    fn moves_tabs_within_the_strip() {
        let mut tabs = Tabs::new("/a".into());
        let b = tabs.open("/b".into());
        tabs.switch_to(b);
        let c = tabs.open("/c".into());
        assert_eq!(paths(&tabs), ["/a", "/b", "/c"]);
        assert!(tabs.move_to(c, 0));
        assert_eq!(paths(&tabs), ["/c", "/a", "/b"]);
        assert!(tabs.move_to(c, 99));
        assert_eq!(paths(&tabs), ["/a", "/b", "/c"]);
        assert!(!tabs.move_to(c, 2));
    }

    #[test]
    fn restores_saved_tabs_with_the_one_that_was_open() {
        let saved =
            vec![SavedTab { path: "/a".into(), title: "A".into() }, SavedTab { path: "/b".into(), title: "B".into() }];
        let tabs = Tabs::from_saved(saved.clone(), 1).unwrap();
        assert_eq!(tabs.open_tab().path, "/b");
        assert_eq!(tabs.recent[0], tabs.active);
        // An index past the end (a hand-edited file) opens the first.
        assert_eq!(Tabs::from_saved(saved, 7).unwrap().open_tab().path, "/a");
        assert!(Tabs::from_saved(Vec::new(), 0).is_none());
    }

    #[test]
    fn forgets_names_that_were_only_dioxuss_default_title() {
        let saved = vec![
            SavedTab { path: "/a".into(), title: super::super::DEFAULT_TITLE.into() },
            SavedTab { path: "/b".into(), title: "Roadmap".into() },
        ];
        let tabs = Tabs::from_saved(saved, 0).unwrap();
        let titles: Vec<&str> = tabs.tabs.iter().map(|tab| tab.title.as_str()).collect();
        assert_eq!(titles, ["", "Roadmap"]);
    }
}
