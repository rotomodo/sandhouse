//! Text being edited together, in the device's copy of its document
//! (`device_docs`): whichever kind it is (`DocOf`: a page's body, a LaTeX
//! file, a work item's description). It opens once the document's on the
//! device (offline too, in the apps), makes what's typed into edits of it
//! (`text_sync::DocSync`), which go to the server with the board's other
//! changes, and gives the editor others' edits as they come in.
//!
//! Each editor wires it to its own screen with `Hooks`: what to do with the
//! text once it's open, and with new text to show. A page's editor shows
//! `shown` (the `LiveEditor`'s `source`); a LaTeX file's sends it to its
//! own bridge. A new kind of text to edit together needs nothing here, only
//! a `DocOf` variant with where its text is (`DocOf::text_at`).
//!
//! See `docs/guides/co-editing.md`.

use dioxus::prelude::*;
use uuid::Uuid;

use super::text_sync::DocSync;
use crate::device_docs::{DeviceDocs, use_device_docs};
use models::collab::DocOf;

/// What an editor does with what happens to its text. Both optional.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Hooks {
    /// The text opened, reading this: to put in the editor (`shown` has it
    /// too).
    pub opened: Option<Callback<String>>,
    /// New text to show: others' edits, merged with what's typed (`shown`
    /// has it too).
    pub show: Option<Callback<String>>,
}

/// One text being edited. `Copy`, so every handler can hold it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct SharedText {
    board: Uuid,
    docs: DeviceDocs,
    /// Which text; `None` while there's none (a LaTeX document between
    /// files).
    of: Signal<Option<DocOf>>,
    /// `None` until it's open.
    sync: Signal<Option<DocSync>>,
    /// What the editor's given to show: everything known, which it takes
    /// in once you stop typing where it changed.
    pub shown: Signal<String>,
    /// Whether it's open, read on its own so typing doesn't re-render.
    pub ready: Signal<bool>,
    /// Why what's typed isn't kept (it's too long, or the text is gone),
    /// while it isn't.
    pub error: Signal<Option<String>>,
    hooks: Hooks,
}

/// `of` on `board`, shown as `text` until it's open. It opens as soon as
/// its document is on the device: the editor's screen keeps that pulled
/// (`use_doc`).
pub(super) fn use_shared_text(board: Uuid, of: Option<DocOf>, text: &str, hooks: Hooks) -> SharedText {
    let text = text.to_owned();
    let shared = SharedText {
        board,
        docs: use_device_docs(),
        of: use_signal(|| of),
        sync: use_signal(|| None),
        shown: use_signal(|| text),
        ready: use_signal(|| false),
        error: use_signal(|| None),
        hooks,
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
    pub(super) fn of(self) -> Option<DocOf> {
        *self.of.peek()
    }

    /// Opens it if it isn't open and its document's here; else gives the
    /// editor what's new in it.
    fn catch_up(self, of: Option<DocOf>) {
        let Some(of) = of else { return };
        let mut sync = self.sync;
        if sync.peek().is_none() {
            let opened = self.docs.peek_doc(self.board, of.doc(), |doc| DocSync::open(doc, of.text_at())).flatten();
            let Some(opened) = opened else { return };
            let text = opened.text().to_owned();
            sync.set(Some(opened));
            let (mut ready, mut shown) = (self.ready, self.shown);
            ready.set(true);
            shown.set(text.clone());
            if let Some(opened) = self.hooks.opened {
                opened.call(text);
            }
            return;
        }
        let heard =
            self.docs.peek_doc(self.board, of.doc(), |doc| sync.write().as_mut().and_then(|sync| sync.heard(doc)));
        if let Some(text) = heard.flatten() {
            self.show(text);
        }
    }

    /// Gives the editor `text` to show, if it hasn't it.
    fn show(self, text: String) {
        let mut shown = self.shown;
        if *shown.peek() != text {
            shown.set(text.clone());
            if let Some(show) = self.hooks.show {
                show.call(text);
            }
        }
    }

    fn set_error(self, next: Option<String>) {
        let mut error = self.error;
        if *error.peek() != next {
            error.set(next);
        }
    }

    /// Moves on to another text (or none).
    pub(super) fn switch(self, to: Option<DocOf>) {
        if self.of() == to {
            return;
        }
        let (mut of, mut sync, mut ready) = (self.of, self.sync, self.ready);
        sync.set(None);
        ready.set(false);
        self.set_error(None);
        of.set(to);
    }

    /// The editor reads `text` now: made into edits of the document, which
    /// go to the server with the board's next push. Others' edits come
    /// back with it to show. A text over its kind's limit is held back,
    /// with why, until it's cut.
    pub(super) fn typed(self, text: String) {
        let Some(of) = self.of() else { return };
        let mut sync = self.sync;
        if sync.peek().as_ref().is_none_or(|sync| sync.text() == text) {
            return;
        }
        if let Err(why) = of.kind().fits(&text) {
            return self.set_error(Some(why));
        }
        let typed =
            self.docs.edit(self.board, of.doc(), |doc| sync.write().as_mut().map(|sync| sync.typed(doc, &text)));
        match typed.flatten() {
            Some(Ok(offer)) => {
                self.set_error(None);
                let mut shown = self.shown;
                shown.set(text);
                if let Some(offer) = offer {
                    self.show(offer);
                }
            }
            // The text's gone from under it (a LaTeX file deleted), or the
            // document was loaded again: open it again from what's here.
            Some(Err(why)) => {
                self.set_error(Some(why));
                let mut ready = self.ready;
                sync.set(None);
                ready.set(false);
            }
            None => self.set_error(Some(format!("this {} isn't on this device any more", of.kind().noun()))),
        }
    }

    /// The editor took in what it was given.
    pub(super) fn took(self, text: String) {
        let mut sync = self.sync;
        let taken = sync.write().as_mut().is_some_and(|sync| sync.shown(&text));
        if taken {
            let mut shown = self.shown;
            shown.set(text);
        } else {
            self.typed(text);
        }
    }
}
