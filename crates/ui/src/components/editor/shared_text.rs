//! Text being edited together, in the device's copy of its document
//! (`device_docs`): whichever kind it is (`DocOf`: a page's body, a LaTeX
//! file, a work item's description). It opens once the document's on the
//! device (offline too, in the apps), makes what's typed into edits of it
//! (`text_sync::DocSync`), which go to the server with the board's other
//! changes, and gives the editor others' edits as they come in. Both ways
//! as changes (`models::text_changes`), never the whole text.
//!
//! Its editor hears from it through `Hooks`: the text to start (over)
//! from, and offers of others' changes. A LaTeX file's gives them at the
//! start (`use_shared_text`); the Markdown editor attaches its own when it
//! opens (`attach`). A new kind of text to edit together needs nothing
//! here, only a `DocOf` variant with where its text is (`DocOf::text_at`).
//!
//! See `docs/guides/co-editing.md`.

use dioxus::prelude::*;
use uuid::Uuid;

use super::text_sync::{DocSync, Offer, Refused};
use crate::device_docs::{DeviceDocs, use_device_docs};
use models::{collab::DocOf, text_changes::Change};

/// What an editor does with what happens to its text. Both optional.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Hooks {
    /// The text opened (or opened again), reading this, at this rev: the
    /// editor starts over from it.
    pub opened: Option<Callback<(String, u64)>>,
    /// Others' changes, to take in (`SharedText::took`) unless there's
    /// typing it hasn't sent.
    pub offer: Option<Callback<Offer>>,
}

/// One text being edited. `Copy`, so every handler can hold it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct SharedText {
    board: Uuid,
    docs: DeviceDocs,
    /// Which text; `None` while there's none (a LaTeX document between
    /// files).
    of: Signal<Option<DocOf>>,
    /// `None` until it's open.
    sync: Signal<Option<DocSync>>,
    /// The text as known: the editor's, with others' edits it's been
    /// offered. What's read to find its links, or shown read-only.
    pub shown: Signal<String>,
    /// Whether it's open, read on its own so typing doesn't re-render.
    pub ready: Signal<bool>,
    /// Why what's typed isn't kept (it's too long, or the text is gone),
    /// while it isn't.
    pub error: Signal<Option<String>>,
    /// Where its editor hears from it, and which attaching set them (0:
    /// `use_shared_text`'s).
    hooks: CopyValue<(u64, Hooks)>,
}

/// `of` on `board`, shown as `text` until it's open. It opens as soon as
/// its document is on the device: the editor's screen keeps that pulled
/// (`use_doc`). Already there, it's open from the first render, so the
/// editor never starts on something else (the text read-only, a moment
/// before; in the apps that showed).
pub(crate) fn use_shared_text(board: Uuid, of: Option<DocOf>, text: &str, hooks: Hooks) -> SharedText {
    let docs = use_device_docs();
    let sync = use_signal(|| {
        of.and_then(|of| docs.peek_doc(board, of.doc(), |doc| DocSync::open(doc, of.text_at())).flatten())
    });
    let shared = SharedText {
        board,
        docs,
        of: use_signal(|| of),
        sync,
        shown: use_signal(|| sync.peek().as_ref().map_or_else(|| text.to_owned(), |sync| sync.text().to_owned())),
        ready: use_signal(|| sync.peek().is_some()),
        error: use_signal(|| None),
        hooks: use_hook(|| CopyValue::new((0, hooks))),
    };
    // Opens it, and hears others' edits, as the device's copy changes.
    use_effect(move || {
        shared.docs.track();
        let of = *shared.of.read();
        shared.catch_up(of);
    });
    shared
}

impl SharedText {
    pub(crate) fn of(self) -> Option<DocOf> {
        *self.of.peek()
    }

    fn hooks(self) -> Hooks {
        self.hooks.read().1
    }

    /// An editor opening on it, hearing from it through `hooks` from now
    /// on: the text to start it on, at what rev, and a token to `detach`
    /// with. Others' changes it hasn't been offered follow (`refresh`).
    pub(crate) fn attach(self, hooks: Hooks) -> (String, u64, u64) {
        static ATTACHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let token = ATTACHED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut slot = self.hooks;
        slot.set((token, hooks));
        let mut sync = self.sync;
        let start = match sync.write().as_mut() {
            Some(sync) => {
                sync.restart();
                (sync.text().to_owned(), sync.rev())
            }
            // Not open yet: `opened` brings the text and rev it's at.
            None => (self.shown.peek().clone(), 0),
        };
        (start.0, start.1, token)
    }

    /// The editor that attached with `token` closed.
    pub(crate) fn detach(self, token: u64) {
        let mut slot = self.hooks;
        if slot.read().0 == token {
            slot.set((0, Hooks::default()));
        }
    }

    /// Offers the editor whatever's new in the document that it hasn't been
    /// offered (just attached, or just took the last offer).
    pub(crate) fn refresh(self) {
        self.catch_up(self.of());
    }

    /// Opens it if it isn't open and its document's here; else offers the
    /// editor what's new in it.
    fn catch_up(self, of: Option<DocOf>) {
        let Some(of) = of else { return };
        let mut sync = self.sync;
        if sync.peek().is_none() {
            let opened = self.docs.peek_doc(self.board, of.doc(), |doc| DocSync::open(doc, of.text_at())).flatten();
            let Some(opened) = opened else { return };
            let (text, rev) = (opened.text().to_owned(), opened.rev());
            sync.set(Some(opened));
            let (mut ready, mut shown) = (self.ready, self.shown);
            ready.set(true);
            shown.set(text.clone());
            if let Some(opened) = self.hooks().opened {
                opened.call((text, rev));
            }
            return;
        }
        let heard =
            self.docs.peek_doc(self.board, of.doc(), |doc| sync.write().as_mut().and_then(|sync| sync.heard(doc)));
        if let Some(offer) = heard.flatten() {
            self.offer(offer);
        }
    }

    /// Gives the editor `offer`, and notes what the text will read.
    fn offer(self, offer: Offer) {
        self.note_latest();
        if let Some(give) = self.hooks().offer {
            give.call(offer);
        }
    }

    /// `shown` as the text's now known to read.
    fn note_latest(self) {
        let sync = self.sync.peek();
        let Some(latest) = sync.as_ref().map(DocSync::latest) else { return };
        let mut shown = self.shown;
        if *shown.peek() != latest {
            shown.set(latest.to_owned());
        }
    }

    fn set_error(self, next: Option<String>) {
        let mut error = self.error;
        if *error.peek() != next {
            error.set(next);
        }
    }

    /// Moves on to another text (or none).
    pub(crate) fn switch(self, to: Option<DocOf>) {
        if self.of() == to {
            return;
        }
        let (mut of, mut sync, mut ready) = (self.of, self.sync, self.ready);
        sync.set(None);
        ready.set(false);
        self.set_error(None);
        of.set(to);
    }

    /// The editor typed `changes` at `rev`: made into edits of the
    /// document, which go to the server with the board's next push. Others'
    /// edits come back with it to offer. A text over its kind's limit is
    /// held back, with why, until it's cut.
    pub(crate) fn typed(self, rev: u64, changes: Vec<Change>) {
        let Some(of) = self.of() else { return };
        let mut sync = self.sync;
        if sync.peek().is_none() {
            return;
        }
        let kind = of.kind();
        let typed = self.docs.edit(self.board, of.doc(), |doc| {
            sync.write()
                .as_mut()
                .map(|sync| sync.typed(doc, rev, &changes, |text| kind.fits(text).map_err(String::from)))
        });
        match typed.flatten() {
            Some(Ok(offer)) => {
                self.set_error(None);
                match offer {
                    Some(offer) => self.offer(offer),
                    None => self.note_latest(),
                }
            }
            Some(Err(Refused::TooLong(why))) => {
                self.set_error(Some(why));
                self.note_latest();
            }
            // The editor and this side don't agree on its text (or it's
            // gone from under it: a LaTeX file deleted): open it again from
            // what's here, and the editor starts over from that.
            Some(Err(Refused::StartOver(why))) => {
                self.set_error(why);
                let mut ready = self.ready;
                sync.set(None);
                ready.set(false);
                self.catch_up(Some(of));
            }
            None => self.set_error(Some(format!("this {} isn't on this device any more", of.kind().noun()))),
        }
    }

    /// The editor took in offer `seq`; whatever's come in since follows.
    pub(crate) fn took(self, seq: u64) {
        let mut sync = self.sync;
        let taken = sync.write().as_mut().is_some_and(|sync| sync.took(seq));
        if taken {
            self.refresh();
        }
    }
}
