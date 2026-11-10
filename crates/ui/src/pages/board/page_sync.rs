//! The page editor's half of editing together (`models::collab`): what's
//! typed, made into edits to send; others' edits, taken in and shown once
//! the editor can show them; and what hasn't reached the server yet, kept
//! to send (and saved on the device by `shared_text.rs`, so it survives a closed
//! tab or a lost connection).
//!
//! Two documents. `main` has everything known: the server's edits and
//! ours. `mirror` is what the editor shows, which can lag behind `main`
//! while someone types in a block (the editor holds outside changes until
//! they leave it). Typing is made into edits against `mirror`, the text
//! it was typed into, so it can never undo something the typist hadn't
//! seen; those edits go into `main` too, which merges them with whatever
//! came in meanwhile. When the editor takes in `main`'s text, `mirror`
//! catches up.
//!
//! No Dioxus in here, so it's tested on its own.

use models::collab::{BadUpdate, PageDoc, Pulled, TextAt};

/// How many texts given to the editor and not yet taken in are kept: it
/// takes the latest, so a few is plenty.
const MAX_OFFERS: usize = 8;

pub(super) struct DocSync {
    main: PageDoc,
    mirror: PageDoc,
    /// Where the text is in the document.
    at: TextAt,
    /// Texts given to the editor to show, not yet taken in, each with
    /// `main` as it was then; newest last.
    offers: Vec<(String, Vec<u8>)>,
    /// Where `main` was before our first edit the server hasn't confirmed:
    /// everything since goes (others' edits in it too, which the server
    /// already has and passes over).
    unsent_from: Option<Vec<u8>>,
    /// Where `main` was when what's on its way went, and whether we've
    /// typed since.
    in_flight: Option<(Vec<u8>, bool)>,
    /// The server's last edit taken in.
    head: i64,
}

impl DocSync {
    /// From the server's document (`state`, up to edit `head`), its text
    /// at `at`, plus any edits saved on this device that may not have
    /// reached it (`unsent`), which go out again.
    pub(super) fn open(state: &[u8], at: TextAt, head: i64, unsent: Option<&[u8]>) -> Result<DocSync, BadUpdate> {
        let mut main = PageDoc::from_state_at(state, at)?;
        let mut unsent_from = None;
        // Saved edits that no longer fit (another page's, somehow) are
        // dropped rather than keeping the page from opening.
        let before = main.version();
        if let Some(unsent) = unsent
            && main.apply(unsent).is_ok()
            && !main.waiting()
        {
            unsent_from = Some(before);
        } else if unsent.is_some() {
            main = PageDoc::from_state_at(state, at)?;
        }
        let mirror = main.copy();
        Ok(DocSync { main, mirror, at, offers: Vec::new(), unsent_from, in_flight: None, head })
    }

    /// What the editor should show: everything known.
    pub(super) fn text(&self) -> String {
        self.main.text()
    }

    pub(super) fn head(&self) -> i64 {
        self.head
    }

    /// The editor's text now, `text`: whatever changed, as edits to send.
    /// False if nothing did.
    pub(super) fn typed(&mut self, text: &str) -> bool {
        let Some(edit) = self.mirror.edit_to(text) else {
            return false;
        };
        if self.unsent_from.is_none() {
            self.unsent_from = Some(self.main.version());
        }
        if let Some((_, typed)) = &mut self.in_flight {
            *typed = true;
        }
        // An edit of ours always fits our own document.
        let _ = self.main.apply(&edit);
        if !self.offers.is_empty() {
            self.offer();
        }
        true
    }

    /// Others' edits (and our own, coming back) from the server. True if
    /// the editor has something new to show.
    pub(super) fn heard(&mut self, pulled: Pulled) -> Result<bool, BadUpdate> {
        match pulled {
            Pulled::Edits { edits, head } => {
                for edit in &edits {
                    self.main.apply(&edit.0)?;
                }
                self.head = head;
            }
            Pulled::Whole(whole) => {
                self.main.apply(&whole.state.0)?;
                self.head = whole.head;
            }
        }
        if self.main.text() == self.mirror.text() {
            // Nothing new to show: just caught up (or our own came back).
            if self.main.version() != self.mirror.version() {
                self.mirror = self.main.copy();
            }
            self.offers.clear();
            return Ok(false);
        }
        self.offer();
        Ok(true)
    }

    /// Remembers `main`'s text as given to the editor.
    fn offer(&mut self) {
        let text = self.main.text();
        if self.offers.last().is_some_and(|(last, _)| *last == text) {
            return;
        }
        self.offers.push((text, self.main.state()));
        if self.offers.len() > MAX_OFFERS {
            self.offers.remove(0);
        }
    }

    /// The editor took in `text` (one it was given): typing from here on
    /// is into that.
    pub(super) fn shown(&mut self, text: &str) {
        let at = self.offers.iter().rposition(|(offered, _)| offered == text);
        match at {
            Some(at) => {
                // A new id for its edits: `main` may have more of the old
                // one's than this state does.
                if let Ok(doc) = PageDoc::from_state_at(&self.offers[at].1, self.at) {
                    self.mirror = doc;
                }
                self.offers.drain(..=at);
            }
            None if text == self.main.text() => {
                self.mirror = self.main.copy();
                self.offers.clear();
            }
            // Not something it was given, which shouldn't happen. What it
            // shows is what typing goes into, so that's the text now.
            None => {
                self.mirror = self.main.copy();
                self.offers.clear();
                self.typed(text);
            }
        }
    }

    /// What to send next, if there's anything and nothing's on its way:
    /// everything not yet confirmed, as one edit.
    pub(super) fn next_send(&mut self) -> Option<Vec<u8>> {
        if self.in_flight.is_some() {
            return None;
        }
        let edit = self.unsent()?;
        self.in_flight = Some((self.main.version(), false));
        Some(edit)
    }

    /// The server kept what was sent: only what's been typed since is left.
    pub(super) fn sent(&mut self) {
        if let Some((at, typed)) = self.in_flight.take() {
            self.unsent_from = typed.then_some(at);
        }
    }

    /// It didn't arrive (or isn't known to have): it goes again.
    pub(super) fn not_sent(&mut self) {
        self.in_flight = None;
    }

    /// The server won't take what was sent: dropped, and the page starts
    /// over from the server's.
    pub(super) fn refused(&mut self) {
        self.unsent_from = None;
        self.in_flight = None;
    }

    /// Whether anything typed hasn't been confirmed yet.
    pub(super) fn unsaved(&self) -> bool {
        self.unsent_from.is_some()
    }

    /// Everything not yet confirmed, as one edit, to keep on the device.
    pub(super) fn unsent(&self) -> Option<Vec<u8>> {
        self.unsent_from.as_ref().map(|from| self.main.since(from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use models::collab::{Bytes, DocState};

    /// The server, as a document and its edits in order.
    struct Server {
        doc: PageDoc,
        edits: Vec<Vec<u8>>,
    }

    impl Server {
        fn new(text: &str) -> Server {
            Server { doc: PageDoc::from_text(text), edits: Vec::new() }
        }

        fn open(&self) -> DocSync {
            DocSync::open(&self.doc.state(), TextAt::Own, self.edits.len() as i64, None).unwrap()
        }

        fn take(&mut self, edit: Vec<u8>) {
            self.doc.apply(&edit).unwrap();
            self.edits.push(edit);
        }

        /// What `sync` hasn't had yet.
        fn pull(&self, sync: &DocSync) -> Pulled {
            let since = sync.head() as usize;
            Pulled::Edits {
                edits: self.edits[since..].iter().cloned().map(Bytes).collect(),
                head: self.edits.len() as i64,
            }
        }

        /// `sync` sends what it has, and the server keeps it.
        fn send(&mut self, sync: &mut DocSync) {
            if let Some(edit) = sync.next_send() {
                self.take(edit);
                sync.sent();
            }
        }
    }

    #[test]
    fn typing_goes_out_and_comes_back_as_it_was() {
        let mut server = Server::new("One\n");
        let mut a = server.open();
        assert!(a.typed("One\nTwo\n"));
        assert!(!a.typed("One\nTwo\n"), "nothing new");
        assert!(a.unsaved());
        server.send(&mut a);
        assert!(!a.unsaved());
        // Its own edit coming back shows nothing new.
        assert!(!a.heard(server.pull(&a)).unwrap());
        assert_eq!((server.doc.text(), a.text()), ("One\nTwo\n".to_owned(), "One\nTwo\n".to_owned()));
    }

    #[test]
    fn others_edits_wait_for_the_editor_and_typing_meanwhile_isnt_lost() {
        let mut server = Server::new("Intro\nBody\n");
        let (mut a, mut b) = (server.open(), server.open());
        // B edits the intro.
        b.typed("Intro, by B\nBody\n");
        server.send(&mut b);
        // A hears it while typing in the body: offered, not yet shown.
        assert!(a.heard(server.pull(&a)).unwrap());
        assert_eq!(a.text(), "Intro, by B\nBody\n");
        // A goes on typing into what its editor still shows (B's not in it).
        a.typed("Intro\nBody, by A\n");
        assert_eq!(a.text(), "Intro, by B\nBody, by A\n", "both, in what's offered");
        // A leaves the block, and the editor takes in the latest offer.
        a.shown("Intro, by B\nBody, by A\n");
        a.typed("Intro, by B\nBody, by A!\n");
        server.send(&mut a);
        b.heard(server.pull(&b)).unwrap();
        assert_eq!(server.doc.text(), "Intro, by B\nBody, by A!\n");
        assert_eq!(b.text(), server.doc.text());
    }

    #[test]
    fn what_wasnt_confirmed_goes_again_and_survives_reopening() {
        let mut server = Server::new("x\n");
        let mut a = server.open();
        a.typed("x\ny\n");
        let first = a.next_send().unwrap();
        // Lost on the way.
        a.not_sent();
        a.typed("x\ny\nz\n");
        // Both go, as one.
        let again = a.next_send().unwrap();
        assert!(a.next_send().is_none(), "one at a time");
        a.not_sent();
        // The tab closes; what's kept on the device opens with the page.
        let kept = a.unsent().unwrap();
        let mut reopened = DocSync::open(&server.doc.state(), TextAt::Own, 0, Some(&kept)).unwrap();
        assert_eq!(reopened.text(), "x\ny\nz\n");
        server.send(&mut reopened);
        assert_eq!(server.doc.text(), "x\ny\nz\n");
        // Sending the old ones too changes nothing.
        server.take(first);
        server.take(again);
        assert_eq!(server.doc.text(), "x\ny\nz\n");
    }

    #[test]
    fn far_behind_takes_the_whole_document() {
        let mut server = Server::new("a\n");
        let (mut a, mut b) = (server.open(), server.open());
        b.typed("a\nb\n");
        server.send(&mut b);
        let whole = Pulled::Whole(DocState { state: Bytes(server.doc.state()), head: 1 });
        assert!(a.heard(whole).unwrap());
        a.shown("a\nb\n");
        assert_eq!(a.head(), 1);
        a.typed("a\nb\nc\n");
        server.send(&mut a);
        assert_eq!(server.doc.text(), "a\nb\nc\n");
    }

    #[test]
    fn saved_edits_that_dont_fit_are_dropped() {
        let server = Server::new("x\n");
        let mut stranger = PageDoc::from_text("y\n");
        let foreign = stranger.edit_to("y\nz\n").unwrap();
        let sync = DocSync::open(&server.doc.state(), TextAt::Own, 0, Some(&foreign)).unwrap();
        assert_eq!(sync.text(), "x\n");
        assert!(!sync.unsaved());
    }
}
