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

use models::collab::{BadUpdate, PageDoc, Pulled, merge};

/// How many texts given to the editor and not yet taken in are kept: it
/// takes the latest, so a few is plenty.
const MAX_OFFERS: usize = 8;

pub(super) struct DocSync {
    main: PageDoc,
    mirror: PageDoc,
    /// Texts given to the editor to show, not yet taken in, each with
    /// `main` as it was then; newest last.
    offers: Vec<(String, Vec<u8>)>,
    /// Our edits the server hasn't confirmed, oldest first; the first
    /// `in_flight` are on their way.
    outbox: Vec<Vec<u8>>,
    in_flight: usize,
    /// The server's last edit taken in.
    head: i64,
}

impl DocSync {
    /// From the server's document (`state`, up to edit `head`), plus any
    /// edits saved on this device that may not have reached it
    /// (`unsent`), which go out again.
    pub(super) fn open(state: &[u8], head: i64, unsent: Option<&[u8]>) -> Result<DocSync, BadUpdate> {
        let mut main = PageDoc::from_state(state)?;
        let mut outbox = Vec::new();
        // Saved edits that no longer fit (another page's, somehow) are
        // dropped rather than keeping the page from opening.
        if let Some(unsent) = unsent
            && main.apply(unsent).is_ok()
            && !main.waiting()
        {
            outbox.push(unsent.to_vec());
        } else if unsent.is_some() {
            main = PageDoc::from_state(state)?;
        }
        let mirror = main.copy();
        Ok(DocSync { main, mirror, offers: Vec::new(), outbox, in_flight: 0, head })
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
        // An edit of ours always fits our own document.
        let _ = self.main.apply(&edit);
        self.outbox.push(edit);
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
            if self.main.seen() != self.mirror.seen() {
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
                if let Ok(doc) = PageDoc::from_state(&self.offers[at].1) {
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
        if self.in_flight > 0 || self.outbox.is_empty() {
            return None;
        }
        self.in_flight = self.outbox.len();
        merge(&self.outbox).ok()
    }

    /// The server kept what was sent.
    pub(super) fn sent(&mut self) {
        self.outbox.drain(..self.in_flight);
        self.in_flight = 0;
    }

    /// It didn't arrive (or isn't known to have): it goes again.
    pub(super) fn not_sent(&mut self) {
        self.in_flight = 0;
    }

    /// The server won't take what was sent: dropped, and the page starts
    /// over from the server's.
    pub(super) fn refused(&mut self) {
        self.outbox.clear();
        self.in_flight = 0;
    }

    /// Whether anything typed hasn't been confirmed yet.
    pub(super) fn unsaved(&self) -> bool {
        !self.outbox.is_empty()
    }

    /// Everything not yet confirmed, as one edit, to keep on the device.
    pub(super) fn unsent(&self) -> Option<Vec<u8>> {
        if self.outbox.is_empty() { None } else { merge(&self.outbox).ok() }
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
            DocSync::open(&self.doc.state(), self.edits.len() as i64, None).unwrap()
        }

        fn take(&mut self, edit: Vec<u8>) {
            self.doc.apply(&edit).unwrap();
            self.edits.push(edit);
        }

        /// What `sync` hasn't had yet.
        fn pull(&self, sync: &DocSync) -> Pulled {
            let since = sync.head() as usize;
            Pulled::Edits { edits: self.edits[since..].iter().cloned().map(Bytes).collect(), head: self.edits.len() as i64 }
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
        let mut reopened = DocSync::open(&server.doc.state(), 0, Some(&kept)).unwrap();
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
        let sync = DocSync::open(&server.doc.state(), 0, Some(&foreign)).unwrap();
        assert_eq!(sync.text(), "x\n");
        assert!(!sync.unsaved());
    }
}
