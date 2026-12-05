//! A text editor's half of editing together (`models::collab`), on the
//! device's copy of the document (`device_docs`): what's typed, made into
//! edits of it; and what others typed, given to the editor once it can
//! show it. Both ways as changes (`models::text_changes`), never the whole
//! text.
//!
//! The editor shows the text as the document was at some version (`base`),
//! which lags behind it while someone types (the editor holds outside
//! changes until it's sent its typing). Typing is made into edits against
//! that version, the text it was typed into, so it never undoes something
//! the typist hadn't seen; the document merges them with whatever came in
//! meanwhile.
//!
//! Both sides count what's happened to the editor's text (`rev`): each set
//! of changes typed, and each offer taken in. An offer is changes to the
//! text as of a `rev`; the editor takes it in only if it's still at that
//! `rev` with no typing waiting, and otherwise sends its typing, which
//! moves `rev` on here and brings a fresh offer. So only one offer is ever
//! out, and changes always land on the text they were made for.
//!
//! Carets cross as Loro cursors (`caret`, `place`), which stay where they
//! are through others' edits, but only while the editor shows the document
//! as it is: positions in a text it's about to change would land wrong.
//!
//! No Dioxus in here, so it's tested on its own.

use loro::{
    ContainerTrait, ExportMode, Frontiers, LoroDoc,
    cursor::{Cursor, Side},
};
use serde::Serialize;

use models::{
    collab::{Bytes, TextAt, edit_text, find_text},
    gateway::Caret,
    text_changes::{self, Change},
};

/// Others' changes for the editor: to the text as of `rev`. Taken in, the
/// editor says so with `seq`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Offer {
    pub seq: u64,
    pub rev: u64,
    pub changes: Vec<Change>,
}

/// Why typing wasn't made into edits.
#[derive(Debug, PartialEq)]
pub(crate) enum Refused {
    /// The text would go over its kind's limit (why): kept here, and
    /// written once it's back under.
    TooLong(String),
    /// The changes don't fit what this side thinks the editor shows, or the
    /// text isn't there any more (why, if it's worth saying): the editor's
    /// to start over from the document.
    StartOver(Option<String>),
}

/// The offer that's out: what the text reads once it's taken in, and the
/// document's version that is.
struct Out {
    seq: u64,
    text: String,
    version: Frontiers,
}

pub(crate) struct DocSync {
    /// Where the text is in the document.
    at: TextAt,
    /// The version of the document whose text the editor shows, and its
    /// text (`mine`, with `\n` line ends only, as editors keep it).
    base: Frontiers,
    mine: String,
    /// Whether the document's text is `mine` exactly, with no `\r` the
    /// editor dropped: typing then goes straight in as the editor's
    /// changes, and otherwise as the difference.
    exact: bool,
    /// Typing the document doesn't have yet, held back for going over its
    /// kind's limit: `mine` has it, and it goes in, as the difference, with
    /// the typing that brings the text back under. Others' edits wait
    /// meanwhile, so they don't undo it in the editor.
    behind: bool,
    /// What's happened to the editor's text: changes typed, offers taken.
    /// Counted from `first_rev`, so typing meant for a text before it was
    /// opened again can't pass for typing into this one.
    rev: u64,
    /// The offer that's out, if one is.
    out: Option<Out>,
    /// The last offer's `seq`.
    seq: u64,
}

/// Where an opened text's rev starts: apart from every other opening's.
fn first_rev() -> u64 {
    static OPENED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 24
}

impl DocSync {
    /// The text at `at` in `doc`, to start the editor on (at `rev()`);
    /// `None` if there's no such text (a LaTeX file deleted meanwhile).
    pub(crate) fn open(doc: &LoroDoc, at: TextAt) -> Option<DocSync> {
        let read = find_text(doc, at)?.to_string();
        let exact = !read.contains('\r');
        let mine = text_changes::normalize(&read).into_owned();
        Some(DocSync {
            at,
            base: doc.oplog_frontiers(),
            mine,
            exact,
            behind: false,
            rev: first_rev(),
            out: None,
            seq: 0,
        })
    }

    /// What the editor shows, as far as this side knows.
    pub(crate) fn text(&self) -> &str {
        &self.mine
    }

    /// How many changes to the editor's text this side has heard of.
    pub(crate) fn rev(&self) -> u64 {
        self.rev
    }

    /// The text as known: what the editor shows once it takes in the
    /// offer that's out, if one is.
    pub(crate) fn latest(&self) -> &str {
        self.out.as_ref().map_or(&self.mine, |out| &out.text)
    }

    /// A new editor shows `text()` at `rev()`: the offer that's out (to the
    /// one before) is dropped, for `heard` to make again.
    pub(crate) fn restart(&mut self) {
        self.out = None;
    }

    /// The editor typed `changes`, at `rev`: made into edits of `doc`, if
    /// the text then `fits` its kind's limit. An offer to give the editor
    /// after, if the document reads otherwise (others' edits merged in).
    pub(crate) fn typed(
        &mut self,
        doc: &LoroDoc,
        rev: u64,
        changes: &[Change],
        fits: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<Option<Offer>, Refused> {
        if rev != self.rev {
            return Err(Refused::StartOver(None));
        }
        if changes.is_empty() {
            return Ok(None);
        }
        let mut next = self.mine.clone();
        text_changes::apply(&mut next, changes).map_err(|_| Refused::StartOver(None))?;
        if let Err(why) = fits(&next) {
            // The editor shows it: kept, not written.
            self.mine = next;
            self.behind = true;
            self.rev += 1;
            self.out = None;
            return Err(Refused::TooLong(why));
        }
        // Straight in as the editor's changes when the document's text at
        // `base` is what the editor showed; else as the difference.
        let as_changes = self.exact && !self.behind;
        let (mine, next_text) = (&self.mine, &next);
        let write = |text: &loro::LoroText| -> Result<(), String> {
            if as_changes {
                text_changes::apply_to(text, mine, changes).map_err(|err| err.to_string())
            } else {
                edit_text(text, next_text);
                Ok(())
            }
        };
        let gone = || "it's been deleted".to_owned();
        let written = if self.base == doc.oplog_frontiers() {
            // Nobody else's edits since: straight into the document.
            (|| {
                write(&find_text(doc, self.at).ok_or_else(gone)?)?;
                doc.commit();
                Ok::<_, String>(doc.oplog_frontiers())
            })()
        } else {
            // Into the version it was typed into, then merged in.
            (|| {
                let fork = doc.fork_at(&self.base).map_err(|err| err.to_string())?;
                let from = fork.oplog_vv();
                write(&find_text(&fork, self.at).ok_or_else(gone)?)?;
                fork.commit();
                let edits = fork.export(ExportMode::updates(&from)).map_err(|err| err.to_string())?;
                doc.import(&edits).map_err(|err| err.to_string())?;
                Ok(fork.oplog_frontiers())
            })()
        };
        self.base = written.map_err(|why| Refused::StartOver(Some(why)))?;
        self.mine = next;
        self.exact = true;
        self.behind = false;
        self.rev += 1;
        // What's out was for the text before this typing.
        self.out = None;
        Ok(self.heard(doc))
    }

    /// The document may have moved on: an offer of what's new in it, if
    /// there is something and no offer's out already (the editor's answer
    /// to that one brings the rest).
    pub(crate) fn heard(&mut self, doc: &LoroDoc) -> Option<Offer> {
        let version = doc.oplog_frontiers();
        if version == self.base || self.out.is_some() || self.behind {
            return None;
        }
        let read = find_text(doc, self.at)?.to_string();
        let now = text_changes::normalize(&read);
        if now == self.mine {
            // Nothing new to show: just caught up (or our own came back).
            self.base = version;
            self.exact = !read.contains('\r');
            return None;
        }
        let changes = text_changes::between(&self.mine, &now);
        self.seq += 1;
        self.out = Some(Out { seq: self.seq, text: now.into_owned(), version });
        Some(Offer { seq: self.seq, rev: self.rev, changes })
    }

    /// Whether the editor's text is the document's as it is now: nothing of
    /// others' it hasn't taken in, nothing of its own held back.
    pub(crate) fn shows_now(&self, doc: &LoroDoc) -> bool {
        self.exact && !self.behind && self.out.is_none() && self.base == doc.oplog_frontiers()
    }

    /// The editor's selection at `rev` (`anchor` and `head`, UTF-16 units
    /// of `text()`), for others: `None` unless it shows the document as it
    /// is now (`shows_now`) at that `rev`.
    pub(crate) fn caret(&self, doc: &LoroDoc, rev: u64, anchor: usize, head: usize) -> Option<Caret> {
        if rev != self.rev || !self.shows_now(doc) {
            return None;
        }
        let text = find_text(doc, self.at)?;
        let cursor = |unit| {
            let at = text_changes::unit_to_char(&self.mine, unit)?;
            text.get_cursor(at, Side::Middle).map(|cursor| Bytes(cursor.encode()))
        };
        Some(Caret { anchor: cursor(anchor)?, head: cursor(head)? })
    }

    /// Where someone else's `caret` is in the editor's text, in UTF-16
    /// units (anchor, head): `None` if it's in another text or in edits not
    /// here yet, or the editor doesn't show the document as it is now.
    pub(crate) fn place(&self, doc: &LoroDoc, caret: &Caret) -> Option<(usize, usize)> {
        if !self.shows_now(doc) {
            return None;
        }
        let text = find_text(doc, self.at)?;
        let place = |bytes: &Bytes| {
            let cursor = Cursor::decode(&bytes.0).ok()?;
            if cursor.container != text.id() {
                return None;
            }
            let at = doc.get_cursor_pos(&cursor).ok()?.current.pos;
            text_changes::char_to_unit(&self.mine, at)
        };
        Some((place(&caret.anchor)?, place(&caret.head)?))
    }

    /// The editor took in offer `seq`: typing from here on is into what it
    /// made. False if that isn't the offer that's out (it can't be: the
    /// editor only takes one made for its `rev`).
    pub(crate) fn took(&mut self, seq: u64) -> bool {
        if self.out.as_ref().is_none_or(|out| out.seq != seq) {
            return false;
        }
        let Some(out) = self.out.take() else { return false };
        self.base = out.version;
        self.mine = out.text;
        self.rev += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use loro::ExportMode;
    use serde_json::json;

    use super::*;
    use models::{
        page::PAGE,
        space_doc::{self, Kind},
    };

    const BODY: TextAt = TextAt::Field("body");

    /// A page reading `body`, as the server made it, and a device's copy.
    fn page(body: &str) -> (LoroDoc, LoroDoc) {
        let server = space_doc::new_doc();
        let value = PAGE.parse(json!({ "title": "T", "body": body })).unwrap();
        space_doc::write(&server, PAGE.shape(), &value).unwrap();
        let device = space_doc::load(&server.export(ExportMode::Snapshot).unwrap()).unwrap();
        (server, device)
    }

    fn body(doc: &LoroDoc) -> String {
        find_text(doc, BODY).unwrap().to_string()
    }

    /// Everything `from` has that `to` hasn't.
    fn send(from: &LoroDoc, to: &LoroDoc) {
        to.import(&from.export(ExportMode::updates(&to.oplog_vv())).unwrap()).unwrap();
    }

    fn change(from: usize, to: usize, insert: &str) -> Change {
        Change(from, to, insert.to_owned())
    }

    fn ok(_: &str) -> Result<(), String> {
        Ok(())
    }

    /// What an editor showing `text` shows once it takes in `offer`.
    fn take(text: &str, offer: &Offer) -> String {
        let mut text = text.to_owned();
        text_changes::apply(&mut text, &offer.changes).unwrap();
        text
    }

    #[test]
    fn typing_goes_into_the_document() {
        let (server, device) = page("One\n");
        let mut sync = DocSync::open(&device, BODY).unwrap();
        let r = sync.rev();
        assert_eq!(sync.typed(&device, r, &[change(4, 4, "Two\n")], ok).unwrap(), None);
        assert_eq!(sync.rev(), r + 1);
        assert_eq!(sync.text(), "One\nTwo\n");
        assert!(sync.typed(&device, r, &[change(0, 0, "x")], ok).is_err(), "typed at a rev that's gone");
        assert!(sync.typed(&device, r + 1, &[change(99, 99, "x")], ok).is_err(), "past the end");
        assert_eq!(sync.text(), "One\nTwo\n", "nothing changed by either");
        send(&device, &server);
        assert_eq!(body(&server), "One\nTwo\n");
        assert_eq!(space_doc::read(&server)["title"], "T");
    }

    #[test]
    fn others_edits_wait_for_the_editor_and_typing_meanwhile_isnt_lost() {
        let (server, a) = page("Intro\nBody\n");
        let b = space_doc::load(&server.export(ExportMode::Snapshot).unwrap()).unwrap();
        let mut sync = DocSync::open(&a, BODY).unwrap();
        let r = sync.rev();
        let mut editor = sync.text().to_owned();
        // B edits the intro, and A's copy hears of it: offered.
        let mut theirs = DocSync::open(&b, BODY).unwrap();
        let t = theirs.rev();
        theirs.typed(&b, t, &[change(5, 5, ", by B")], ok).unwrap();
        send(&b, &a);
        let offer = sync.heard(&a).unwrap();
        assert_eq!((offer.seq, offer.rev), (1, r));
        assert_eq!(sync.heard(&a), None, "one offer out at a time");
        // A typed before it came: the editor sends that instead of taking
        // it, and a fresh offer comes back with both.
        text_changes::apply(&mut editor, &[change(10, 10, ", by A")]).unwrap();
        let fresh = sync.typed(&a, r, &[change(10, 10, ", by A")], ok).unwrap().unwrap();
        assert_eq!(body(&a), "Intro, by B\nBody, by A\n");
        assert_eq!(fresh.rev, r + 1);
        assert!(!sync.took(offer.seq), "the stale one");
        editor = take(&editor, &fresh);
        assert_eq!(editor, "Intro, by B\nBody, by A\n");
        assert!(sync.took(fresh.seq));
        assert_eq!(sync.rev(), r + 2);
        sync.typed(&a, r + 2, &[change(22, 22, "!")], ok).unwrap();
        send(&a, &server);
        send(&b, &server);
        send(&server, &b);
        assert_eq!(body(&server), "Intro, by B\nBody, by A!\n");
        assert_eq!(body(&b), body(&server));
    }

    #[test]
    fn typing_into_an_older_version_merges() {
        let (server, a) = page("One\nTwo\n");
        let b = space_doc::load(&server.export(ExportMode::Snapshot).unwrap()).unwrap();
        let mut sync = DocSync::open(&a, BODY).unwrap();
        let r = sync.rev();
        let mut theirs = DocSync::open(&b, BODY).unwrap();
        let t = theirs.rev();
        theirs.typed(&b, t, &[change(0, 3, "Uno")], ok).unwrap();
        send(&b, &a);
        // A's editor hasn't heard: its typing is against "One\nTwo\n".
        let offer = sync.typed(&a, r, &[change(7, 7, "!")], ok).unwrap().unwrap();
        assert_eq!(body(&a), "Uno\nTwo!\n");
        assert_eq!(take("One\nTwo!\n", &offer), "Uno\nTwo!\n");
    }

    #[test]
    fn a_text_with_carriage_returns_is_shown_and_typed_into_without_them() {
        let (_, device) = page("One\r\nTwo\r\n");
        let mut sync = DocSync::open(&device, BODY).unwrap();
        let r = sync.rev();
        assert_eq!(sync.text(), "One\nTwo\n");
        sync.typed(&device, r, &[change(8, 8, "Three\n")], ok).unwrap();
        assert_eq!(body(&device), "One\nTwo\nThree\n");
        sync.typed(&device, r + 1, &[change(0, 0, "> ")], ok).unwrap();
        assert_eq!(body(&device), "> One\nTwo\nThree\n");
    }

    #[test]
    fn typing_over_the_limit_waits_for_the_text_to_come_back_under() {
        let (_, device) = page("short\n");
        let mut sync = DocSync::open(&device, BODY).unwrap();
        let r = sync.rev();
        let limit = |text: &str| if text.len() > 8 { Err("too long".to_owned()) } else { Ok(()) };
        assert_eq!(
            sync.typed(&device, r, &[change(5, 5, " and long")], limit),
            Err(Refused::TooLong("too long".into()))
        );
        assert_eq!((sync.text(), sync.rev()), ("short and long\n", r + 1), "kept as the editor shows it");
        assert_eq!(body(&device), "short\n", "not written");
        sync.typed(&device, r + 1, &[change(5, 14, "er")], limit).unwrap();
        assert_eq!(body(&device), "shorter\n");
    }

    #[test]
    fn a_caret_stays_by_its_words_through_others_typing() {
        let (server, a) = page("Hello 🌊 sea\n");
        let b = space_doc::load(&server.export(ExportMode::Snapshot).unwrap()).unwrap();
        let mut mine = DocSync::open(&a, BODY).unwrap();
        let mut theirs = DocSync::open(&b, BODY).unwrap();
        // B's caret before "sea" (unit 9: the wave is two), "sea" selected.
        let caret = theirs.caret(&b, theirs.rev(), 9, 12).unwrap();
        assert_eq!(theirs.caret(&b, theirs.rev() + 1, 9, 12), None, "at a rev that isn't the editor's");
        assert_eq!(mine.place(&a, &caret), Some((9, 12)));
        // A types at the start; B's caret moves along with "sea".
        let r = mine.rev();
        mine.typed(&a, r, &[change(0, 0, "Oh, ")], ok).unwrap();
        assert_eq!(mine.place(&a, &caret), Some((13, 16)));
        // Others' typing not yet taken in: no place, until it is.
        let t = theirs.rev();
        theirs.typed(&b, t, &[change(0, 0, ">")], ok).unwrap();
        send(&b, &a);
        let offer = mine.heard(&a).unwrap();
        assert_eq!(mine.place(&a, &caret), None);
        assert!(mine.took(offer.seq));
        assert_eq!(mine.place(&a, &caret), Some((14, 17)));
    }

    #[test]
    fn a_text_that_goes_says_so() {
        let (_, device) = page("x\n");
        assert!(DocSync::open(&device, TextAt::Field("nope")).is_none());
    }
}
