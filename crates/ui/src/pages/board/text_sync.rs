//! A text editor's half of editing together (`models::collab`), on the
//! device's copy of the document (`device_docs`): what's typed, made into
//! edits of it; and what others typed, given to the editor once it can
//! show it.
//!
//! The editor shows the text as the document was at some version (`base`),
//! which lags behind it while someone types in a block (the editor holds
//! outside changes until they leave it). Typing is made into edits against
//! that version, the text it was typed into, so it never undoes something
//! the typist hadn't seen; the document merges them with whatever came in
//! meanwhile. Once the editor takes in a text it was given, `base` moves to
//! the version that text is of.
//!
//! No Dioxus in here, so it's tested on its own.

use loro::{ExportMode, Frontiers, LoroDoc};

use models::collab::{TextAt, edit_text, find_text};

/// How many texts given to the editor and not yet taken in are kept: it
/// takes the latest, so a few is plenty.
const MAX_OFFERS: usize = 8;

pub(super) struct DocSync {
    /// Where the text is in the document.
    at: TextAt,
    /// The version of the document whose text the editor shows, and its
    /// text (`mine`).
    base: Frontiers,
    mine: String,
    /// Texts given to the editor to show, not yet taken in, each with the
    /// version it's of; newest last.
    offers: Vec<(String, Frontiers)>,
}

impl DocSync {
    /// The text at `at` in `doc`, to start the editor on; `None` if there's
    /// no such text (a LaTeX file deleted meanwhile).
    pub(super) fn open(doc: &LoroDoc, at: TextAt) -> Option<DocSync> {
        let mine = find_text(doc, at)?.to_string();
        Some(DocSync { at, base: doc.oplog_frontiers(), mine, offers: Vec::new() })
    }

    /// What the editor shows, as far as this side knows.
    pub(super) fn text(&self) -> &str {
        &self.mine
    }

    /// The editor's text now, `text`: whatever changed, as edits of `doc`.
    /// The text to give the editor after, if the document reads otherwise
    /// (others' edits merged in); `Err` if the text isn't there any more.
    pub(super) fn typed(&mut self, doc: &LoroDoc, text: &str) -> Result<Option<String>, String> {
        if text == self.mine {
            return Ok(None);
        }
        let gone = || "it's been deleted".to_owned();
        if self.base == doc.oplog_frontiers() {
            // Nobody else's edits since: straight into the document.
            edit_text(&find_text(doc, self.at).ok_or_else(gone)?, text);
            doc.commit();
            self.base = doc.oplog_frontiers();
        } else {
            // Into the version it was typed into, then merged in.
            let fork = doc.fork_at(&self.base).map_err(|err| err.to_string())?;
            let from = fork.oplog_vv();
            edit_text(&find_text(&fork, self.at).ok_or_else(gone)?, text);
            fork.commit();
            let edits = fork.export(ExportMode::updates(&from)).map_err(|err| err.to_string())?;
            doc.import(&edits).map_err(|err| err.to_string())?;
            self.base = fork.oplog_frontiers();
        }
        self.mine = text.to_owned();
        Ok(self.heard(doc))
    }

    /// The document may have moved on: its text, to give the editor, if
    /// that's new.
    pub(super) fn heard(&mut self, doc: &LoroDoc) -> Option<String> {
        let now = find_text(doc, self.at)?.to_string();
        if now == self.mine {
            // Nothing new to show: just caught up (or our own came back).
            self.base = doc.oplog_frontiers();
            self.offers.clear();
            return None;
        }
        if self.offers.last().is_some_and(|(last, _)| *last == now) {
            return None;
        }
        self.offers.push((now.clone(), doc.oplog_frontiers()));
        if self.offers.len() > MAX_OFFERS {
            self.offers.remove(0);
        }
        Some(now)
    }

    /// The editor took in `text`: typing from here on is into that. False
    /// if it isn't a text it was given (which shouldn't happen): then it's
    /// to be taken as typed, since what it shows is what typing goes into.
    pub(super) fn shown(&mut self, text: &str) -> bool {
        let Some(at) = self.offers.iter().rposition(|(offered, _)| offered == text) else {
            return text == self.mine;
        };
        self.base = self.offers[at].1.clone();
        self.mine = text.to_owned();
        self.offers.drain(..=at);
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

    #[test]
    fn typing_goes_into_the_document() {
        let (server, device) = page("One\n");
        let mut sync = DocSync::open(&device, BODY).unwrap();
        assert_eq!(sync.typed(&device, "One\nTwo\n").unwrap(), None);
        assert_eq!(sync.typed(&device, "One\nTwo\n").unwrap(), None, "nothing new");
        send(&device, &server);
        assert_eq!(body(&server), "One\nTwo\n");
        assert_eq!(space_doc::read(&server)["title"], "T");
    }

    #[test]
    fn others_edits_wait_for_the_editor_and_typing_meanwhile_isnt_lost() {
        let (server, a) = page("Intro\nBody\n");
        let b = space_doc::load(&server.export(ExportMode::Snapshot).unwrap()).unwrap();
        let mut sync = DocSync::open(&a, BODY).unwrap();
        // B edits the intro, and A's copy hears of it: offered, not shown.
        let mut theirs = DocSync::open(&b, BODY).unwrap();
        theirs.typed(&b, "Intro, by B\nBody\n").unwrap();
        send(&b, &a);
        assert_eq!(sync.heard(&a).as_deref(), Some("Intro, by B\nBody\n"));
        assert_eq!(sync.heard(&a), None, "offered once");
        // A goes on typing into what its editor still shows (B's not in it).
        let offer = sync.typed(&a, "Intro\nBody, by A\n").unwrap();
        assert_eq!(offer.as_deref(), Some("Intro, by B\nBody, by A\n"), "both, in what's offered");
        assert_eq!(body(&a), "Intro, by B\nBody, by A\n");
        // A leaves the block, and the editor takes in the latest offer.
        assert!(sync.shown("Intro, by B\nBody, by A\n"));
        sync.typed(&a, "Intro, by B\nBody, by A!\n").unwrap();
        send(&a, &server);
        send(&b, &server);
        send(&server, &b);
        assert_eq!(body(&server), "Intro, by B\nBody, by A!\n");
        assert_eq!(body(&b), body(&server));
    }

    #[test]
    fn a_text_that_goes_says_so() {
        let (_, device) = page("x\n");
        assert!(DocSync::open(&device, TextAt::Field("nope")).is_none());
    }
}
