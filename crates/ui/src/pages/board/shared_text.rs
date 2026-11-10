//! Text being edited together, kept in step with the server: whichever
//! kind it is (`DocOf`: a page's body, a LaTeX file, a work item's
//! description). It opens the server's document, makes what's typed into
//! edits (`page_sync::DocSync`) and sends them once typing pauses, takes in
//! others' edits as they come, keeps what hasn't reached the server on the
//! device (`stored`) to send the next time it's open there, tries again
//! when the server can't be reached, and sends what's left on the way out.
//!
//! Each editor wires it to its own screen with `Hooks`: what to do with new
//! text to show, when an edit lands, when others' edits come in. A page's
//! editor shows `shown` (the `LiveEditor`'s `source`); a LaTeX file's sends
//! it to its own bridge. A new kind of text to edit together needs nothing
//! here, only a `DocOf` variant (and the server's side, `backend::db::docs`).
//!
//! See `docs/guides/co-editing.md`.

use chrono::{DateTime, Utc};
use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::page_sync::DocSync;
use models::collab::{Bytes, DocOf, Pulled};
use crate::{error_text, sleep, stored};

/// How long after the last keystroke typing goes out, in milliseconds.
const PUSH_MS: u32 = 300;
/// How often an open document asks for others' edits when the gateway
/// isn't telling it, in milliseconds.
pub(super) const CHECK_MS: u32 = 4_000;
/// How long before trying again when the server can't be reached.
const RETRY_MS: u32 = 5_000;

/// Where sending is at, for the quiet note by the editor.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum SyncState {
    Idle,
    /// The document is loading, or couldn't be (why), and is being tried
    /// again; it's read only until then.
    Opening(Option<String>),
    Saving,
    Saved,
    /// Others' edits came in.
    Updated,
    /// The server can't be reached: what's typed is kept on the device,
    /// and goes when it can be.
    Offline,
    Failed(String),
}

/// What an editor does with what happens to its text. All optional.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Hooks {
    /// The document came in, reading this: to put in the editor (`shown`
    /// has it too).
    pub opened: Option<Callback<String>>,
    /// New text to show: others' edits, merged with what's typed (`shown`
    /// has it too).
    pub show: Option<Callback<String>>,
    /// An edit landed: when what holds the text was last changed.
    pub saved: Option<Callback<DateTime<Utc>>>,
    /// Others' edits came in.
    pub heard: Option<Callback<()>>,
}

/// One text being edited, and how it stands with the server's. `Copy`, so
/// every handler can hold it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct SharedText {
    board: Uuid,
    /// Which text; `None` while there's none (a LaTeX document between
    /// files).
    of: Signal<Option<DocOf>>,
    /// The document: `None` until it's loaded.
    pub sync: Signal<Option<DocSync>>,
    /// What the editor's given to show: everything known, which it takes
    /// in once you stop typing where it changed.
    pub shown: Signal<String>,
    /// Whether it's loaded, read on its own so typing doesn't re-render.
    pub ready: Signal<bool>,
    pub state: Signal<SyncState>,
    /// Counts keystrokes, so a delayed send can tell it's been overtaken.
    edits: Signal<u64>,
    /// A pull is on its way; and a send is waiting to try again.
    pulling: Signal<bool>,
    retrying: Signal<bool>,
    /// Set once what holds it is gone (deleted), so nothing's sent again.
    closed: Signal<bool>,
    hooks: Hooks,
}

/// `of` on `board`, shown as `text` until its document's in (what the
/// page loaded with). Call `start` once it's on screen.
pub(super) fn use_shared_text(board: Uuid, of: Option<DocOf>, text: &str, hooks: Hooks) -> SharedText {
    let text = text.to_owned();
    SharedText {
        board,
        of: use_signal(|| of),
        sync: use_signal(|| None),
        shown: use_signal(|| text),
        ready: use_signal(|| false),
        state: use_signal(|| if of.is_some() { SyncState::Opening(None) } else { SyncState::Idle }),
        edits: use_signal(|| 0),
        pulling: use_signal(|| false),
        retrying: use_signal(|| false),
        closed: use_signal(|| false),
        hooks,
    }
}

/// Where a text's unsent edits are kept on the device. Pages' as they
/// always were, so none kept before are lost.
fn kept_key(board: Uuid, of: DocOf) -> String {
    match of {
        DocOf::Page(page) => format!("sandhouse.page-edits.{page}"),
        DocOf::LatexFile { file, .. } => format!("sandhouse.latex-edits.{file}"),
        DocOf::WorkItem(number) => format!("sandhouse.item-edits.{board}.{number}"),
    }
}

impl SharedText {
    pub(super) fn of(self) -> Option<DocOf> {
        *self.of.peek()
    }

    /// Typing that hasn't been confirmed yet.
    pub(super) fn unsaved(self) -> bool {
        self.sync.try_peek().is_ok_and(|sync| sync.as_ref().is_some_and(DocSync::unsaved))
    }

    fn set_state(self, next: SyncState) {
        let mut state = self.state;
        if *state.peek() != next {
            state.set(next);
        }
    }

    fn keep(self, of: DocOf, unsent: Option<Vec<u8>>) {
        let unsent = unsent.map(|edit| Bytes(edit).to_base64());
        stored::save(&kept_key(self.board, of), unsent.as_deref());
    }

    /// Shows what the document reads now.
    fn show(self) {
        let mut shown = self.shown;
        let Some(text) = self.sync.peek().as_ref().map(DocSync::text) else {
            return;
        };
        if *shown.peek() != text {
            shown.set(text.clone());
            if let Some(show) = self.hooks.show {
                show.call(text);
            }
        }
    }

    /// Opens the document, in the background: once the editor's on screen
    /// (it reads what's kept on the device, which only the browser and the
    /// apps have).
    pub(super) fn start(self) {
        if self.of().is_some() {
            spawn(async move { self.load().await });
        }
    }

    /// Moves on to another text (or none): what's unsent of this one goes
    /// first.
    pub(super) fn switch(self, to: Option<DocOf>) {
        if self.of() == to {
            return;
        }
        self.leave();
        let mut of = self.of;
        of.set(to);
        self.set_state(if to.is_some() { SyncState::Opening(None) } else { SyncState::Idle });
        self.start();
    }

    /// The server's document, with anything kept on this device that may
    /// not have reached it, which goes out again. Tries until it can,
    /// unless it's moved on to another text meanwhile.
    async fn load(self) {
        let Some(of) = self.of() else {
            return;
        };
        let (mut sync, mut ready) = (self.sync, self.ready);
        let unsent = stored::load(&kept_key(self.board, of)).await.and_then(|text| Bytes::from_base64(&text));
        loop {
            let opened = api::docs::open_doc(self.board, of).await;
            if self.of() != Some(of) || *self.closed.peek() {
                return;
            }
            let opened = match opened {
                Ok(doc) => {
                    DocSync::open(&doc.state.0, of.text_at(), doc.head, unsent.as_ref().map(|edit| edit.0.as_slice())).map_err(|err| err.to_string())
                }
                Err(err) if err.status.is_client_error() => {
                    return self.set_state(SyncState::Failed(error_text(&err)));
                }
                Err(err) => Err(error_text(&err)),
            };
            match opened {
                Ok(opened) => {
                    let unsaved = opened.unsaved();
                    let text = opened.text();
                    sync.set(Some(opened));
                    ready.set(true);
                    self.set_state(SyncState::Idle);
                    let mut shown = self.shown;
                    shown.set(text.clone());
                    if let Some(opened) = self.hooks.opened {
                        opened.call(text);
                    }
                    if unsaved {
                        self.push();
                    } else {
                        self.keep(of, None);
                    }
                    return;
                }
                Err(err) => self.set_state(SyncState::Opening(Some(err))),
            }
            sleep(RETRY_MS).await;
        }
    }

    /// Starts over from the server's document, dropping what it wouldn't
    /// take.
    fn reopen(self) {
        let (mut sync, mut ready) = (self.sync, self.ready);
        sync.set(None);
        ready.set(false);
        if let Some(of) = self.of() {
            self.keep(of, None);
        }
        self.start();
    }

    /// The editor sent what it reads now: made into edits, which go out
    /// once typing pauses. Others' edits come back with it to show.
    pub(super) fn typed(self, text: String) {
        let (mut sync, mut shown) = (self.sync, self.shown);
        let changed = sync.write().as_mut().is_some_and(|sync| sync.typed(&text));
        if !changed {
            return;
        }
        shown.set(text);
        self.show();
        if let Some(of) = self.of() {
            self.keep(of, sync.peek().as_ref().and_then(DocSync::unsent));
        }
        let mut edits = self.edits;
        edits += 1;
        let seen = *edits.peek();
        spawn(async move {
            sleep(PUSH_MS).await;
            if *edits.peek() == seen {
                self.push();
            }
        });
    }

    /// The editor took in what it was given.
    pub(super) fn took(self, text: String) {
        let (mut sync, mut shown) = (self.sync, self.shown);
        let unsaved = sync.write().as_mut().is_some_and(|sync| {
            sync.shown(&text);
            sync.unsaved()
        });
        shown.set(text);
        if unsaved {
            self.push();
        }
    }

    /// Sends what hasn't gone yet, unless something's on its way already
    /// (it goes once that's back).
    pub(super) fn push(self) {
        let (mut sync, mut retrying) = (self.sync, self.retrying);
        let Some(of) = self.of() else {
            return;
        };
        if *self.closed.peek() {
            return;
        }
        // Too long to keep: held here until it's cut, rather than refused.
        let too_long = sync.peek().as_ref().and_then(|sync| of.kind().fits(&sync.text()).err());
        if let Some(why) = too_long {
            return self.set_state(SyncState::Failed(why));
        }
        let Some(edit) = sync.write().as_mut().and_then(DocSync::next_send) else {
            return;
        };
        self.set_state(SyncState::Saving);
        spawn(async move {
            let result = api::docs::push_doc(self.board, of, Bytes(edit)).await;
            // Moved on, or started over, meanwhile: this was the old one's.
            if self.of() != Some(of) || sync.peek().is_none() {
                return;
            }
            match result {
                Ok(pushed) => {
                    let unsaved = sync.write().as_mut().is_some_and(|sync| {
                        sync.sent();
                        sync.unsaved()
                    });
                    self.keep(of, sync.peek().as_ref().and_then(DocSync::unsent));
                    if let Some(saved) = self.hooks.saved {
                        saved.call(pushed.updated_at);
                    }
                    if unsaved {
                        self.push();
                    } else {
                        self.set_state(SyncState::Saved);
                    }
                }
                // Not an edit it'll take: start over from the server's.
                Err(err) if err.status == StatusCode::BAD_REQUEST => {
                    if let Some(sync) = sync.write().as_mut() {
                        sync.refused();
                    }
                    self.set_state(SyncState::Failed(format!(
                        "{}. This is the {} as it's saved now",
                        error_text(&err),
                        of.kind().noun()
                    )));
                    self.reopen();
                }
                // Gone, or no longer yours to edit.
                Err(err) if err.status.is_client_error() => {
                    if let Some(sync) = sync.write().as_mut() {
                        sync.not_sent();
                    }
                    self.set_state(SyncState::Failed(error_text(&err)));
                }
                // Can't reach the server: kept, and tried again.
                Err(_) => {
                    if let Some(sync) = sync.write().as_mut() {
                        sync.not_sent();
                    }
                    self.set_state(SyncState::Offline);
                    if !*retrying.peek() {
                        retrying.set(true);
                        spawn(async move {
                            sleep(RETRY_MS).await;
                            retrying.set(false);
                            self.push();
                        });
                    }
                }
            }
        });
    }

    /// Takes in what's new on the server.
    pub(super) async fn pull(self) {
        let (sync, mut pulling) = (self.sync, self.pulling);
        if *self.closed.peek() || *pulling.peek() {
            return;
        }
        let (Some(of), Some(since)) = (self.of(), sync.peek().as_ref().map(DocSync::head)) else {
            return;
        };
        pulling.set(true);
        let pulled = api::docs::pull_doc(self.board, of, since).await;
        pulling.set(false);
        if let Ok(pulled) = pulled
            && self.of() == Some(of)
        {
            self.heard(of, pulled);
        }
    }

    /// Others' edits (or our own, coming back).
    fn heard(self, of: DocOf, pulled: Pulled) {
        let mut sync = self.sync;
        let Some(heard) = sync.write().as_mut().map(|sync| sync.heard(pulled)) else {
            return;
        };
        match heard {
            Ok(true) => {
                self.show();
                if !matches!(*self.state.peek(), SyncState::Saving | SyncState::Failed(_) | SyncState::Offline) {
                    self.set_state(SyncState::Updated);
                }
                if let Some(heard) = self.hooks.heard {
                    heard.call(());
                }
            }
            Ok(false) => {}
            // Edits that don't fit what's here, which shouldn't happen:
            // what's typed is kept, to go with the server's document.
            Err(_) => {
                self.keep(of, sync.peek().as_ref().and_then(DocSync::unsent));
                let mut ready = self.ready;
                sync.set(None);
                ready.set(false);
                self.start();
            }
        }
    }

    /// What holds the text is going (or, `false`, didn't go after all):
    /// nothing's sent meanwhile.
    pub(super) fn set_closed(self, on: bool) {
        let mut closed = self.closed;
        closed.set(on);
    }

    /// On the way out (closing it, or moving to another text): sends what
    /// hasn't been confirmed yet. On the app's root, since the editor's own
    /// tasks are cancelled as it goes, a send in flight with them. Sending
    /// one again that did land changes nothing; and what doesn't land is
    /// still kept on the device.
    pub(super) fn leave(self) {
        self.leave_then(|_| {});
    }

    /// `leave`, and `then` hears when what was left lands (if anything
    /// was): when what holds the text was last changed. Not a hook, which
    /// would be gone with the editor by then.
    pub(super) fn leave_then(mut self, then: impl FnOnce(DateTime<Utc>) + 'static) {
        let Ok(closed) = self.closed.try_peek().map(|closed| *closed) else {
            return;
        };
        let of = self.of.try_peek().ok().and_then(|of| *of);
        let unsent = self.sync.try_peek().ok().and_then(|sync| sync.as_ref().and_then(DocSync::unsent));
        if let Ok(mut sync) = self.sync.try_write() {
            *sync = None;
        }
        if let Ok(mut ready) = self.ready.try_write() {
            *ready = false;
        }
        let (Some(of), Some(edit), false) = (of, unsent, closed) else {
            return;
        };
        let board = self.board;
        spawn_forever(async move {
            if let Ok(pushed) = api::docs::push_doc(board, of, Bytes(edit)).await {
                stored::save(&kept_key(board, of), None);
                then(pushed.updated_at);
            }
        });
    }
}
