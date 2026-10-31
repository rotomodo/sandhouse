//! How a page's editor keeps both what's typed here and what others save,
//! so neither overwrites the other (`page.rs` drives it).
//!
//! It keeps three copies of the page: what's **typed** here (the editor's,
//! passed in), the **server**'s as last heard, with its version, and the
//! **base** both grew from. What the page should say is the three-way
//! merge of those (`models::merge::merge_text`): my changes since the
//! base, and theirs. Saves send that, over the server's version; one that
//! comes back behind brings theirs, and the next save merges again.
//!
//! The editor doesn't take in text while a block's being typed in, so the
//! merged text is offered (`offer`) and only counts as shown once the
//! editor says it took it (`taken`). Until then the base stays put, so
//! typing that carries on in the meantime still merges cleanly. And
//! nothing's offered while a save is out: the base it comes back to
//! (`saved`) assumes the editor hasn't moved under it.

use models::{
    merge::{MergedText, merge_text},
    page::Page,
};

/// A page's title and body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub title: String,
    pub body: String,
}

impl Text {
    pub fn of(page: &Page) -> Text {
        Text { title: page.title.clone(), body: page.body.clone() }
    }
}

/// A save to send: the page as merged, over the version it was merged
/// with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Send {
    pub text: Text,
    pub base: i32,
}

/// How a save that went through turned out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landed {
    /// Just what was typed.
    Plain,
    /// With others' changes merged in; `conflicts` places where we both
    /// changed the same lines, which keep both.
    Merged { conflicts: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageSync {
    base: Text,
    server: Text,
    version: i32,
    /// A save on its way: what was typed when it went, and how it merged.
    out: Option<(Text, MergedText)>,
    /// Merged text handed to the editor that it hasn't taken yet, and the
    /// server's body it was merged with.
    offered: Option<(String, String)>,
}

impl PageSync {
    pub fn new(page: &Page) -> PageSync {
        PageSync { base: Text::of(page), server: Text::of(page), version: page.version, out: None, offered: None }
    }

    pub fn version(&self) -> i32 {
        self.version
    }

    /// Whether a save is on its way.
    pub fn sending(&self) -> bool {
        self.out.is_some()
    }

    /// What the page should say, given what's typed: the title as typed,
    /// unless it's untouched since the base (then the server's), and the
    /// body merged.
    pub fn view(&self, typed: &Text) -> (Text, MergedText) {
        let title = if typed.title == self.base.title { self.server.title.clone() } else { typed.title.clone() };
        let body = if self.base.body == self.server.body {
            MergedText { text: typed.body.clone(), conflicts: 0 }
        } else {
            merge_text(&self.base.body, &typed.body, &self.server.body)
        };
        (Text { title, body: body.text.clone() }, body)
    }

    /// A save to send now, if there's anything to save and nothing's
    /// already out. Until it's back (`saved`, `behind`, `failed`), nothing
    /// is offered to the editor.
    pub fn send(&mut self, typed: &Text) -> Option<Send> {
        if self.out.is_some() {
            return None;
        }
        let (text, merged) = self.view(typed);
        if text == self.server {
            return None;
        }
        self.offered = None;
        self.out = Some((typed.clone(), merged));
        Some(Send { text, base: self.version })
    }

    /// The save went through, as `page`. What was typed when it went is
    /// the new base: the editor's text has grown from it since (nothing
    /// was offered meanwhile), and so has the server's.
    pub fn saved(&mut self, page: &Page) -> Landed {
        let landed = match self.out.take() {
            Some((typed, merged)) => {
                let landed = if merged.text == typed.body {
                    Landed::Plain
                } else {
                    Landed::Merged { conflicts: merged.conflicts }
                };
                self.base = typed;
                landed
            }
            None => Landed::Plain,
        };
        self.server = Text::of(page);
        self.version = page.version;
        landed
    }

    /// Someone saved first: `latest` is theirs. The base stays, so the
    /// next save merges what's typed with it.
    pub fn behind(&mut self, latest: &Page) {
        self.out = None;
        self.heard(latest);
    }

    /// The save didn't make it; the next one tries again from here.
    pub fn failed(&mut self) {
        self.out = None;
    }

    /// A newer copy of the page, seen while checking for others' saves. Not
    /// taken while a save is out: its answer brings the latest anyway.
    pub fn heard(&mut self, latest: &Page) -> bool {
        if self.out.is_some() || latest.version <= self.version {
            return false;
        }
        self.server = Text::of(latest);
        self.version = latest.version;
        true
    }

    /// The title to show in place of what's there, if it's untouched here
    /// and someone else changed it. The title box takes it straight away,
    /// so it's the base from then on.
    pub fn title_to_show(&mut self, typed: &str) -> Option<String> {
        if self.out.is_some() || typed != self.base.title || self.server.title == self.base.title {
            return None;
        }
        self.base.title = self.server.title.clone();
        Some(self.server.title.clone())
    }

    /// The body the editor should show, if it differs from what it has:
    /// what's typed with others' changes merged in. Nothing while a save's
    /// out.
    pub fn offer(&mut self, typed: &str) -> Option<String> {
        if self.out.is_some() {
            self.offered = None;
            return None;
        }
        let typed_text = Text { title: self.base.title.clone(), body: typed.to_owned() };
        let body = self.view(&typed_text).0.body;
        if body == typed {
            self.offered = None;
            return None;
        }
        self.offered = Some((body.clone(), self.server.body.clone()));
        Some(body)
    }

    /// The editor took in `shown`: if it's what was offered, it holds the
    /// server's body (as offered) plus what was typed here, so that body is
    /// the base now. False if it wasn't the offer (nothing changes).
    pub fn taken(&mut self, shown: &str) -> bool {
        match self.offered.take() {
            Some((offered, server)) if offered == shown => {
                self.base.body = server;
                true
            }
            other => {
                self.offered = other;
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use models::page::Saved;
    use uuid::Uuid;

    use super::*;

    fn page(version: i32, title: &str, body: &str) -> Page {
        Page {
            id: Uuid::nil(),
            board_id: Uuid::nil(),
            space_id: Uuid::nil(),
            parent_id: None,
            title: title.into(),
            body: body.into(),
            created_by: None,
            updated_by: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            trashed_at: None,
            version,
        }
    }

    fn typed(title: &str, body: &str) -> Text {
        Text { title: title.into(), body: body.into() }
    }

    /// The server's side of a save: it goes through if it's over the
    /// latest version, and comes back with the latest if not.
    struct Server {
        page: Page,
    }

    impl Server {
        fn new(title: &str, body: &str) -> Server {
            Server { page: page(0, title, body) }
        }

        fn save(&mut self, send: &Send) -> Saved {
            if send.base != self.page.version {
                return Saved::Behind { latest: self.page.clone() };
            }
            self.page = page(self.page.version + 1, &send.text.title, &send.text.body);
            Saved::Saved { page: self.page.clone() }
        }
    }

    /// Saves until it goes through, the way the page does.
    fn save_all(sync: &mut PageSync, server: &mut Server, typed: &Text) -> Option<Landed> {
        for _ in 0..5 {
            let send = sync.send(typed)?;
            match server.save(&send) {
                Saved::Saved { page } => return Some(sync.saved(&page)),
                Saved::Behind { latest } => sync.behind(&latest),
            }
        }
        panic!("never landed");
    }

    #[test]
    fn a_save_with_nothing_new_isnt_sent() {
        let mut sync = PageSync::new(&page(0, "Plan", "one"));
        assert_eq!(sync.send(&typed("Plan", "one")), None);
        assert!(!sync.sending());
    }

    #[test]
    fn two_people_typing_in_different_places_both_keep_theirs() {
        let mut server = Server::new("Plan", "intro\n\nmiddle\n\nend");
        let mut maya = PageSync::new(&server.page);
        let mut jonah = PageSync::new(&server.page);

        let jonah_typed = typed("Plan", "intro\n\nmiddle\n\nend, by Jonah");
        assert_eq!(save_all(&mut jonah, &mut server, &jonah_typed), Some(Landed::Plain));

        // Maya never saw Jonah's; her save goes back once and merges.
        let maya_typed = typed("Plan", "intro, by Maya\n\nmiddle\n\nend");
        assert_eq!(save_all(&mut maya, &mut server, &maya_typed), Some(Landed::Merged { conflicts: 0 }));
        assert_eq!(server.page.body, "intro, by Maya\n\nmiddle\n\nend, by Jonah");
    }

    #[test]
    fn typing_on_while_theirs_waits_to_be_shown_still_merges_cleanly() {
        let mut server = Server::new("Plan", "a\n\nb\n\nc");
        let mut sync = PageSync::new(&server.page);
        // Someone else's save, seen while checking.
        server.page = page(1, "Plan", "a\n\nb\n\nc, theirs");
        assert!(sync.heard(&server.page));

        // Maya is typing in a block: the merge is offered, not taken.
        let offered = sync.offer("a, mine\n\nb\n\nc").unwrap();
        assert_eq!(offered, "a, mine\n\nb\n\nc, theirs");
        // She types on in the same line before it's shown: still clean.
        assert_eq!(sync.offer("a, mine and more\n\nb\n\nc").unwrap(), "a, mine and more\n\nb\n\nc, theirs");
        let more = typed("Plan", "a, mine and more\n\nb\n\nc");
        assert_eq!(save_all(&mut sync, &mut server, &more), Some(Landed::Merged { conflicts: 0 }));
        assert_eq!(server.page.body, "a, mine and more\n\nb\n\nc, theirs");

        // And typing on after that save, before the editor's shown theirs.
        let then = typed("Plan", "a, mine and more, then some\n\nb\n\nc");
        assert_eq!(save_all(&mut sync, &mut server, &then), Some(Landed::Merged { conflicts: 0 }));
        assert_eq!(server.page.body, "a, mine and more, then some\n\nb\n\nc, theirs");
    }

    #[test]
    fn once_the_editor_takes_the_merge_it_is_the_base() {
        let mut server = Server::new("Plan", "a\n\nb");
        let mut sync = PageSync::new(&server.page);
        server.page = page(1, "Plan", "a\n\nb, theirs");
        sync.heard(&server.page);

        let offered = sync.offer("a, mine\n\nb").unwrap();
        assert_eq!(offered, "a, mine\n\nb, theirs");
        // Something else isn't the offer; the offer is.
        assert!(!sync.taken("a, mine\n\nb"));
        assert!(sync.taken(&offered));
        // Nothing more to offer, and what's typed from here merges on top.
        assert_eq!(sync.offer(&offered), None);
        let more = format!("{offered}\n\nc");
        assert_eq!(save_all(&mut sync, &mut server, &typed("Plan", &more)), Some(Landed::Plain));
        assert_eq!(server.page.body, "a, mine\n\nb, theirs\n\nc");
    }

    #[test]
    fn nothing_is_offered_while_a_save_is_out() {
        let mut server = Server::new("Plan", "a");
        let mut sync = PageSync::new(&server.page);
        let send = sync.send(&typed("Plan", "a, mine")).unwrap();
        assert!(sync.sending());
        // Theirs can't come in while it's out, and nothing is offered.
        assert!(!sync.heard(&page(5, "Plan", "theirs")));
        assert_eq!(sync.offer("a, mine"), None);
        assert_eq!(sync.send(&typed("Plan", "a, mine!")), None);
        let Saved::Saved { page } = server.save(&send) else {
            panic!("nobody else saved");
        };
        assert_eq!(sync.saved(&page), Landed::Plain);
        assert!(!sync.sending());
    }

    #[test]
    fn the_same_lines_changed_by_both_keep_both() {
        let mut server = Server::new("Plan", "a\nb\nc");
        let mut sync = PageSync::new(&server.page);
        server.page = page(1, "Plan", "a\ntheirs\nc");
        assert_eq!(save_all(&mut sync, &mut server, &typed("Plan", "a\nmine\nc")), Some(Landed::Merged { conflicts: 1 }));
        assert_eq!(server.page.body, "a\ntheirs\nmine\nc");
    }

    #[test]
    fn a_title_left_alone_takes_theirs_and_one_typed_keeps_mine() {
        let mut server = Server::new("Plan", "a");
        let mut sync = PageSync::new(&server.page);
        server.page = page(1, "Renamed", "a");
        sync.heard(&server.page);
        assert_eq!(sync.title_to_show("Plan"), Some("Renamed".into()));
        assert_eq!(sync.title_to_show("Renamed"), None);

        // Both rename it: mine goes, theirs stays in the history.
        server.page = page(2, "Their title", "a");
        sync.heard(&server.page);
        assert_eq!(sync.title_to_show("My title"), None);
        save_all(&mut sync, &mut server, &typed("My title", "a"));
        assert_eq!(server.page.title, "My title");
    }

    #[test]
    fn a_failed_save_leaves_it_to_send_again() {
        let mut sync = PageSync::new(&page(0, "Plan", "a"));
        let first = sync.send(&typed("Plan", "b")).unwrap();
        sync.failed();
        assert_eq!(sync.send(&typed("Plan", "b")), Some(first));
    }

    #[test]
    fn an_older_copy_heard_late_is_ignored() {
        let mut sync = PageSync::new(&page(3, "Plan", "a"));
        assert!(!sync.heard(&page(2, "Plan", "old")));
        assert_eq!(sync.send(&typed("Plan", "a")), None);
    }
}
