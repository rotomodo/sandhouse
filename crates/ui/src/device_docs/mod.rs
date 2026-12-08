//! The space documents of the boards you open, kept whole on this device
//! as Loro documents (docs/plans/document-store.md, "On the device"), so
//! editors read and write them here and the server hears later: at once
//! when it can be reached, or once it can again.
//!
//! An editor reads a document with `use_device_doc` (or `use_doc_meta`,
//! for its place and title) and changes it with `DeviceDocs::write` (a
//! whole new value, which Loro turns into the smallest edits),
//! `DeviceDocs::change` (the same, on the kind's file type) or
//! `DeviceDocs::edit` (anything else on the Loro document itself: typing
//! into live text, `ui::components::editor::shared_text`). Editors that keep a
//! working copy of their own (diagrams, slides) keep it in step with
//! `use_synced`. Lists read `DeviceDocs::metas`; moving a document and the
//! trash are made here too (`place`, `trash`, kept as `pending` until the
//! server has them). What only the server does (deleting for good,
//! copying) is in `actions`. A document made here
//! (`create`) gets its id here, and goes to the server with its first
//! edits.
//!
//! What's unsent is whatever the document holds past what the server is
//! known to have (`Held::server`: what came from it, and what it took), so
//! there's no separate store of unsent edits; importing what the server
//! sends twice does nothing.
//!
//! Each open board syncs in a loop (`use_board_sync`): it sends what's
//! unsent, fetches what's opened and not here, and pulls the list
//! (`api::sync`) when the gateway says it changed (`Topic::BoardList`), and
//! every `PULL_MS` besides (`OFFLINE_PULL_MS` while the gateway isn't
//! saying). Others' edits of the documents open here come over the
//! gateway as they're made (`use_doc_stream`; docs/plans/doc-stream.md);
//! the rest come with the pull, or when they're opened. The apps keep
//! the boards opened on the device on disk (`disk`), so they open, and can
//! be changed, with no connection, as they were when last open; only the
//! board you're working in is kept in step, and in the shell
//! (`BoardSyncs`) those with changes not sent yet send them. The
//! website keeps the open board's in memory, and what's unsent in the
//! browser's storage (`browser`) until it's sent. Both keep it in one
//! format (`index`), written after each change (`DeviceDocs::keep`).

use std::collections::{HashMap, HashSet};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt;

use dioxus::prelude::*;
use loro::{ExportMode, LoroDoc, VersionVector};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use uuid::Uuid;

use crate::gateway::DocNews;
use models::{
    gateway::{DocAt, MAX_OPEN_DOCS, SeqEdit, Topic},
    space_doc::{self, DocState, Kind},
    sync::{BoardDocs, DocMeta, Known, MAX_OPEN, NewDoc, OpenedDocs, PushDoc, Pushed},
};

mod actions;
#[cfg(not(feature = "native"))]
mod browser;
#[cfg(feature = "native")]
mod disk;
mod index;
mod pending;
mod synced;
#[cfg(test)]
mod tests;

#[cfg(not(feature = "native"))]
pub(crate) use browser::wipe;
#[cfg(feature = "native")]
pub(crate) use disk::{keep_file, kept, kept_file, wipe};
use pending::{Bin, Pending};
pub(crate) use synced::{SaveLine, SaveStatus, use_synced};

/// How long after a change here it's sent, so a burst of typing is one
/// push.
const PUSH_MS: u32 = 300;
/// How often a board's list (and its documents not open) is pulled while
/// the gateway is saying when it changes: a safety net.
const PULL_MS: u32 = 90_000;
/// The same while it isn't (not connected): nothing else would say.
const OFFLINE_PULL_MS: u32 = 15_000;

/// A document kept here.
pub(crate) struct Held {
    pub(crate) doc: LoroDoc,
    pub(crate) kind: &'static dyn Kind,
    /// The server's edit this copy has everything up to; `None` for one
    /// it hasn't sent yet (or one to load whole again).
    head: Option<i64>,
    /// What of the document the server is known to have: what came from
    /// it, and what it took. Past that is unsent, whoever wrote it here
    /// (the device's own writes, or a text editor's).
    server: VersionVector,
    /// Made here, and not yet taken by the server: where it goes.
    new: Option<NewDoc>,
    /// The document as JSON (`space_doc::read`), as of the last change.
    value: Value,
}

impl Held {
    fn fresh(kind: &'static dyn Kind) -> Held {
        let doc = space_doc::new_doc();
        Held { doc, kind, head: None, server: VersionVector::default(), new: None, value: Value::Null }
    }

    fn unsent(&self) -> bool {
        self.new.is_some() || !self.server.includes_vv(&self.doc.oplog_vv())
    }

    /// What the server doesn't have yet.
    fn edit(&self) -> Option<Vec<u8>> {
        self.doc.export(ExportMode::updates(&self.server)).ok()
    }

    /// Takes in `bytes` from the server, which then has what they held:
    /// whether they fit.
    fn import(&mut self, bytes: &[u8]) -> bool {
        let Ok(status) = self.doc.import(bytes) else { return false };
        for (peer, (_, end)) in status.success.iter() {
            if self.server.get(peer).is_none_or(|had| had < end) {
                self.server.insert(*peer, *end);
            }
        }
        true
    }

    fn reread(&mut self) {
        self.value = space_doc::read(&self.doc);
    }

    /// Makes it hold `value`, checked by its kind's rules (and its limits,
    /// as the server judges them: against what it held) first.
    fn write(&mut self, value: &Value) -> Result<(), String> {
        let mut value = value.clone();
        space_doc::fill_ids(self.kind.shape(), &mut value);
        let value = self.kind.parse(value).map_err(|err| err.0)?;
        space_doc::check_limits(self.kind.shape(), Some(&self.value), &value).map_err(|err| err.0)?;
        space_doc::write(&self.doc, self.kind.shape(), &value).map_err(|err| err.0)?;
        self.reread();
        Ok(())
    }
}

/// One board's documents here.
#[derive(Default)]
struct Board {
    metas: Vec<DocMeta>,
    held: HashMap<Uuid, Held>,
    /// Moves and the trash made here, not yet taken by the server: shown
    /// in `metas` all along (`pending`).
    pending: HashMap<Uuid, Pending>,
    /// How many screens have each document open: their contents are
    /// pulled even from the trash.
    open: HashMap<Uuid, usize>,
    /// Changed here since the loop last sent.
    dirty: bool,
    /// A document was opened that isn't here yet (or is `behind`): fetch
    /// it (alone) at once.
    wanted: bool,
    /// Open documents whose edits the gateway couldn't bring in order (one
    /// missed, or folded away): fetched again.
    behind: HashSet<Uuid>,
    /// Being fetched ahead of opening (`DeviceDocs::warm`): opening one
    /// waits for that rather than asking again.
    warming: HashSet<Uuid>,
    /// Something changed on the server that lists show: pull the list at
    /// once.
    relist: bool,
    /// Wakes the board's sync loop (`use_board_sync`) from its wait, to
    /// pull what's `wanted` now rather than at its next turn.
    wake: Option<UnboundedSender<()>>,
    /// What's in `metas` came from the server (now or before, kept on
    /// disk): a document not in it isn't on the board.
    listed: bool,
    /// The last push or pull didn't reach the server.
    offline: bool,
    /// Read from disk already (the apps), or on the website, this tab's
    /// key for it locked and what closed tabs left taken in (`browser`).
    loaded: bool,
    /// What's kept (`index`) is to be written again (`DeviceDocs::keep`),
    /// and in the apps, which documents' files too (or removed).
    index_stale: bool,
    #[cfg(feature = "native")]
    on_disk_stale: std::collections::HashSet<Uuid>,
}

impl Board {
    /// Whether anything here is still to go to the server: edits, documents
    /// made here, moves or the trash.
    fn unsent(&self) -> bool {
        self.held.values().any(Held::unsent) || !self.pending.is_empty()
    }

    /// Notes for the disk that document `id` changed (or, for `None`, only
    /// what the index holds).
    fn touch(&mut self, id: Option<Uuid>) {
        self.index_stale = true;
        #[cfg(feature = "native")]
        self.on_disk_stale.extend(id);
        #[cfg(not(feature = "native"))]
        let _ = id;
    }

    /// A screen opened document `id`.
    fn open(&mut self, id: Uuid) {
        *self.open.entry(id).or_default() += 1;
        if !self.held.contains_key(&id) {
            self.want();
        }
    }

    /// Fetches what's open and not here, at once: `wanted`, and the sync
    /// loop woken for it.
    fn want(&mut self) {
        self.wanted = true;
        self.wake();
    }

    /// Pulls the list at once: `relist`, and the sync loop woken for it.
    fn relist(&mut self) {
        self.relist = true;
        self.wake();
    }

    fn wake(&self) {
        if let Some(wake) = &self.wake {
            // Gone with its loop: the next one pulls on its first turn.
            let _ = wake.unbounded_send(());
        }
    }

    fn close(&mut self, id: Uuid) {
        if let Some(count) = self.open.get_mut(&id) {
            *count -= 1;
            if *count == 0 {
                self.open.remove(&id);
            }
        }
    }

    /// Makes document `id` hold `value`; its list entry follows.
    fn write(&mut self, id: Uuid, value: &Value) -> Result<(), String> {
        let held = self.held.get_mut(&id).ok_or("that isn't on this device yet")?;
        held.write(value)?;
        self.after_change(id);
        Ok(())
    }

    /// Makes a document of `kind` holding `value`, as `DeviceDocs::create`.
    fn create(&mut self, id: Uuid, new: NewDoc, kind: &'static dyn Kind, value: &Value) -> Result<(), String> {
        let mut held = Held::fresh(kind);
        held.write(value)?;
        let position = self.metas.iter().filter(|meta| meta.space == new.space && meta.parent == new.parent).count();
        self.metas.push(DocMeta {
            id,
            space: new.space,
            parent: new.parent,
            kind: kind.name().to_owned(),
            title: kind.title(&held.value),
            summary: kind.summary(&held.value),
            size: kind.size(&held.value),
            position: i32::try_from(position).unwrap_or(i32::MAX),
            trashed_at: None,
            head: 0,
            updated_at: chrono::Utc::now(),
            // The server's list says, once it's gone up; till then it's
            // yours alone.
            created_by: None,
            updated_by: None,
            trashed_by: None,
            others_edited: false,
            number: None,
        });
        held.new = Some(new);
        self.held.insert(id, held);
        self.dirty = true;
        self.touch(Some(id));
        Ok(())
    }

    /// After a change here to document `id`: its list entry again, and the
    /// board to send.
    fn after_change(&mut self, id: Uuid) {
        self.list_again(id);
        self.dirty = true;
        self.touch(Some(id));
    }

    /// Document `id`'s list entry (title, size, summary) from what it holds.
    fn list_again(&mut self, id: Uuid) {
        let Some(held) = self.held.get(&id) else { return };
        if let Some(meta) = self.metas.iter_mut().find(|meta| meta.id == id) {
            meta.title = held.kind.title(&held.value);
            meta.summary = held.kind.summary(&held.value);
            meta.size = held.kind.size(&held.value);
            meta.updated_at = chrono::Utc::now();
        }
    }

    /// Takes in others' edits of document `id` from the gateway, in order,
    /// each the one after the last it has; those it has are skipped. One
    /// past that (some went missing) and it's fetched instead (`behind`).
    /// Whether anything here changed.
    fn take_edits(&mut self, id: Uuid, edits: Vec<SeqEdit>) -> bool {
        // Not here yet, or not sent yet: it comes whole.
        let Some(held) = self.held.get_mut(&id) else { return false };
        let Some(mut head) = held.head else { return false };
        let mut took = false;
        let mut gap = false;
        for SeqEdit { seq, edit } in edits {
            if seq <= head {
                continue;
            }
            if seq > head + 1 || !held.import(&edit.0) {
                gap = true;
                break;
            }
            head = seq;
            took = true;
        }
        held.head = Some(head);
        if took {
            held.reread();
            self.list_again(id);
            self.touch(Some(id));
        }
        if gap {
            self.fall_behind(id);
        }
        took
    }

    /// Document `id`'s edits can't come from the gateway now: fetched.
    fn fall_behind(&mut self, id: Uuid) {
        if self.open.contains_key(&id) {
            self.behind.insert(id);
            self.want();
        }
    }

    /// What to push: each unsent document's edits, how far they go, and
    /// its move or trash (`Pending`). One made here under another made here
    /// waits for that one to go first, as the server wants its parent there
    /// already; so does a move into one made here, and the move or trash of
    /// one made here waits for the push after its first. Across spaces,
    /// whichever the server's parent is waited for: one made here in the
    /// space something above it is moving to waits for that move, and the
    /// move waits for those made here under it before it (`crossing`).
    fn outgoing(&mut self) -> Vec<(PushDoc, VersionVector, Pending)> {
        self.dirty = false;
        let made_here = |id: Uuid| self.held.get(&id).is_some_and(|held| held.new.is_some());
        let (into_moved, past_made) = self.crossing();
        let mut ids: Vec<Uuid> = self.held.iter().filter(|(_, held)| held.unsent()).map(|(id, _)| *id).collect();
        ids.extend(self.pending.keys().filter(|id| !self.held.get(id).is_some_and(Held::unsent)));
        ids.into_iter()
            .filter_map(|id| {
                let held = self.held.get(&id);
                let new = held.and_then(|held| held.new.clone());
                if new.as_ref().and_then(|new| new.parent).is_some_and(made_here) || into_moved.contains(&id) {
                    return None;
                }
                let edit = match held {
                    Some(held) if held.unsent() => held.edit()?,
                    _ => Vec::new(),
                };
                let mut sent = match new {
                    Some(_) => Pending::default(),
                    None => self.pending.get(&id).copied().unwrap_or_default(),
                };
                if sent.place.and_then(|place| place.parent).is_some_and(made_here) || past_made.contains(&id) {
                    sent.place = None;
                }
                if new.is_none() && edit.is_empty() && sent.is_empty() {
                    return None;
                }
                let doc =
                    PushDoc { id, new, edit: models::collab::Bytes(edit), place: sent.place, trash: sent.trash() };
                Some((doc, held.map(|held| held.doc.oplog_vv()).unwrap_or_default(), sent))
            })
            .take(models::sync::MAX_PUSH)
            .collect()
    }

    /// What waits on a move into another space not sent yet (`outgoing`):
    /// documents made here in the space something above them is moving to
    /// (made there after the move: the server has their parent where it
    /// was until the move's taken), and the moves with documents made here
    /// under them in the space they're leaving (made before the move:
    /// they're to be made there first, then go along).
    fn crossing(&self) -> (HashSet<Uuid>, HashSet<Uuid>) {
        let moves: Vec<(Uuid, Uuid)> =
            self.pending.iter().filter_map(|(id, pending)| Some((*id, pending.place?.space?))).collect();
        let mut into_moved = HashSet::new();
        let mut past_made = HashSet::new();
        if moves.is_empty() {
            return (into_moved, past_made);
        }
        for (id, new) in self.held.iter().filter_map(|(id, held)| Some((*id, held.new.as_ref()?))) {
            for (moved, to) in &moves {
                if !self.under(id, *moved) {
                    continue;
                }
                if new.space == *to {
                    into_moved.insert(id);
                } else {
                    past_made.insert(*moved);
                }
            }
        }
        (into_moved, past_made)
    }

    /// Whether document `id` is somewhere under `above`, as listed here.
    fn under(&self, id: Uuid, above: Uuid) -> bool {
        let mut at = id;
        // Bounded, in case of a cycle.
        for _ in 0..self.metas.len() {
            let Some(parent) = self.metas.iter().find(|meta| meta.id == at).and_then(|meta| meta.parent) else {
                return false;
            };
            if parent == above {
                return true;
            }
            at = parent;
        }
        false
    }

    /// Takes in what became of a push (`outgoing`, in order).
    fn pushed(&mut self, outgoing: &[(PushDoc, VersionVector, Pending)], outcomes: Vec<Pushed>) {
        for ((doc, sent, moves), outcome) in outgoing.iter().zip(outcomes) {
            match outcome {
                Pushed::Kept { .. } | Pushed::Unmoved { .. } => {
                    if let Some(held) = self.held.get_mut(&doc.id) {
                        held.server.merge(sent);
                        held.new = None;
                    }
                    if let Some(pending) = self.pending.get_mut(&doc.id) {
                        pending.settle(moves);
                        if pending.is_empty() {
                            self.pending.remove(&doc.id);
                        }
                    }
                    // Not moved after all: the server's list says where it is.
                    if let Pushed::Unmoved { why, .. } = &outcome {
                        dioxus::logger::tracing::warn!(doc = %doc.id, why, "a document's move or trash wasn't taken");
                        self.relist();
                    }
                    self.touch(None);
                }
                // Its space went, or it can't be written: what the server
                // has is what's kept, loaded again on the next pull.
                Pushed::Gone | Pushed::Refused(_) => {
                    dioxus::logger::tracing::warn!(doc = %doc.id, ?outcome, "a document's changes weren't taken");
                    self.held.remove(&doc.id);
                    self.pending.remove(&doc.id);
                    self.touch(Some(doc.id));
                    if doc.new.is_some() {
                        self.metas.retain(|meta| meta.id != doc.id);
                    }
                    self.relist();
                }
            }
        }
    }

    /// Takes in what a pull brought: whether anything here changed.
    fn apply(&mut self, pulled: BoardDocs) -> bool {
        let mut changed = !self.listed || !pulled.states.is_empty();
        self.listed = true;
        // Made here and not sent yet: the server doesn't list it.
        let made_here: Vec<DocMeta> = self
            .metas
            .iter()
            .filter(|meta| self.held.get(&meta.id).is_some_and(|held| held.new.is_some()))
            .filter(|made| !pulled.docs.iter().any(|meta| meta.id == made.id))
            .cloned()
            .collect();
        // Gone from the server (deleted, or out of sight), and not made here.
        let gone: Vec<Uuid> = self
            .held
            .iter()
            .filter(|(id, held)| held.new.is_none() && !pulled.docs.iter().any(|meta| meta.id == **id))
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.held.remove(&id);
            self.touch(Some(id));
            changed = true;
        }
        let mut metas = pulled.docs;
        metas.extend(made_here);
        // What's moved or trashed here shows so until the server has it.
        self.pending.retain(|id, _| metas.iter().any(|meta| meta.id == *id));
        for (id, pending) in &self.pending {
            pending.show(&mut metas, *id);
        }
        if metas != self.metas {
            self.metas = metas;
            self.touch(None);
            changed = true;
        }
        self.take_states(pulled.states);
        changed
    }

    /// Takes in documents opened here that weren't (`OpenedDocs`): their
    /// list entries beside the others, and their contents. Whether
    /// anything here changed.
    fn take_opened(&mut self, opened: OpenedDocs) -> bool {
        let changed = !opened.docs.is_empty();
        for meta in opened.docs {
            let id = meta.id;
            match self.metas.iter_mut().find(|had| had.id == id) {
                Some(had) => *had = meta,
                None => self.metas.push(meta),
            }
            // Moved or trashed here: shows so until the server has it.
            if let Some(pending) = self.pending.get(&id) {
                pending.show(&mut self.metas, id);
            }
        }
        if changed {
            self.touch(None);
        }
        self.take_states(opened.states);
        changed
    }

    /// Takes in documents' contents from the server, each by its list
    /// entry's kind.
    fn take_states(&mut self, states: Vec<(Uuid, DocState)>) {
        for (id, state) in states {
            let Some(kind) = self.metas.iter().find(|meta| meta.id == id).and_then(|meta| space_doc::kind(&meta.kind))
            else {
                continue;
            };
            let held = self.held.entry(id).or_insert_with(|| Held::fresh(kind));
            let mut taken = true;
            if let Some(snapshot) = &state.snapshot {
                taken &= held.import(&snapshot.0);
            }
            for edit in &state.edits {
                taken &= held.import(&edit.0);
            }
            if taken {
                held.head = Some(state.head);
                held.reread();
            } else {
                // Start over from the server's next time.
                dioxus::logger::tracing::warn!(doc = %id, "a document from the server didn't load");
                self.held.remove(&id);
            }
            self.touch(Some(id));
        }
    }

    /// Moves document `id` or puts it in the trash or out (`change`), here
    /// at once, and on the server with the next push.
    fn pend(&mut self, id: Uuid, change: impl FnOnce(&mut Pending)) {
        let pending = self.pending.entry(id).or_default();
        change(pending);
        let pending = *pending;
        pending.show(&mut self.metas, id);
        self.dirty = true;
        self.touch(None);
    }
}

#[derive(Default)]
struct Store {
    boards: HashMap<Uuid, Board>,
    /// Boards taken off this device by hand (the apps' settings), not kept
    /// in step until they're opened again.
    #[cfg(feature = "native")]
    dropped: Option<std::collections::HashSet<Uuid>>,
    /// Boards with changes kept on disk and not sent yet (`disk::unsent`),
    /// read the first time.
    #[cfg(feature = "native")]
    unsent: Option<std::collections::HashSet<Uuid>>,
    /// Where each board kept here stood when last pulled in the background
    /// (`disk::marks`), read the first time.
    #[cfg(feature = "native")]
    marks: Option<HashMap<Uuid, models::sync::BoardMark>>,
}

/// The session's documents. `Copy`; without a shell (server rendering)
/// it holds nothing.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct DeviceDocs {
    store: Option<CopyValue<Store>>,
    /// Bumped on every change, so what reads documents reads again.
    revision: Signal<u64>,
}

/// Makes the session's store, for the shell.
pub(crate) fn provide() -> DeviceDocs {
    use_context_provider(|| DeviceDocs { store: Some(CopyValue::new(Store::default())), revision: Signal::new(0) })
}

/// The session's store (an empty one outside the shell, made once per
/// component rather than on every render).
pub(crate) fn use_device_docs() -> DeviceDocs {
    use_hook(|| {
        try_consume_context::<DeviceDocs>().unwrap_or_else(|| DeviceDocs { store: None, revision: Signal::new(0) })
    })
}

/// Where a document stands here, for a screen that opens it. Made as a
/// screen renders, never kept in bulk, so its size doesn't matter.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum DocHere {
    /// Not here yet: on its way, or the board's list hasn't come.
    Waiting,
    /// Not on the board (or not one you see).
    Gone,
    /// Here, contents and all: where it is and what it's called.
    Here(DocMeta),
}

impl DeviceDocs {
    fn with<R>(self, board: Uuid, f: impl FnOnce(&mut Board) -> R) -> Option<R> {
        let mut store = self.store?;
        let mut store = store.try_write().ok()?;
        let board_docs = store.boards.entry(board).or_default();
        // The website's comes with its sync loop (`use_board_sync`), as the
        // browser's storage is read asynchronously.
        #[cfg(feature = "native")]
        if !board_docs.loaded {
            disk::load(board, board_docs);
            board_docs.loaded = true;
        }
        Some(f(board_docs))
    }

    /// Re-renders (or re-runs the effect) on every change here.
    pub(crate) fn track(self) {
        let _ = self.revision.read();
    }

    fn changed(self) {
        let mut revision = self.revision;
        *revision.write() += 1;
    }

    /// Keeps what's changed on `board` since last time: on disk in the
    /// apps, and on the website what's unsent, in the browser's storage,
    /// for `user`.
    fn keep(self, board: Uuid, user: Option<Uuid>) {
        let unsent = self.with(board, |into| {
            if !std::mem::take(&mut into.index_stale) {
                return None;
            }
            #[cfg(feature = "native")]
            {
                let _ = user;
                disk::save(board, into);
            }
            #[cfg(not(feature = "native"))]
            if let Some(user) = user {
                browser::save(user, board, into);
            }
            Some(into.unsent())
        });
        // The apps send what's left once you've gone (`BoardSyncs`).
        #[cfg(feature = "native")]
        if let Some(Some(unsent)) = unsent {
            self.note_unsent(board, unsent);
        }
        #[cfg(not(feature = "native"))]
        let _ = unsent;
    }

    /// Every document on `board` you see, trashed ones too, with those made
    /// here: what lists show. Read in a component, it re-renders when they
    /// change.
    pub fn metas(self, board: Uuid) -> Vec<DocMeta> {
        self.track();
        self.with(board, |board| board.metas.clone()).unwrap_or_default()
    }

    /// Whether `board`'s list of documents has come (now or before): until
    /// then, `metas` is empty for want of it.
    pub fn listed(self, board: Uuid) -> bool {
        self.track();
        self.with(board, |board| board.listed).unwrap_or(false)
    }

    /// Document `id`'s place and title, if it's listed.
    pub fn meta(self, board: Uuid, id: Uuid) -> Option<DocMeta> {
        self.track();
        self.with(board, |board| board.metas.iter().find(|meta| meta.id == id).cloned()).flatten()
    }

    /// Document `id` on `board` as `T`: its kind's file type (a deck's
    /// `DeckFile`), or `Value` for its JSON. `None` until it's here, or if
    /// it isn't a `T`.
    pub fn value<T: DeserializeOwned>(self, board: Uuid, id: Uuid) -> Option<T> {
        self.track();
        self.peek_value(board, id)
    }

    /// `value`, without re-rendering on changes (for handlers and loops).
    pub fn peek_value<T: DeserializeOwned>(self, board: Uuid, id: Uuid) -> Option<T> {
        // Read in place: the document's JSON isn't copied first.
        self.with(board, |board| board.held.get(&id).and_then(|held| T::deserialize(&held.value).ok())).flatten()
    }

    /// Makes document `id` hold `value` (checked by its kind's rules
    /// first), as the smallest edits from what it holds.
    pub fn write(self, board: Uuid, id: Uuid, value: &Value) -> Result<(), String> {
        let written = self.with(board, |board| board.write(id, value));
        let written = written.unwrap_or_else(|| Err("nothing's kept here".to_owned()));
        if written.is_ok() {
            self.changed();
        }
        written
    }

    /// `write`, as a change to document `id` read as its kind's file type
    /// `T` (a deck's `DeckFile`): what `f` returns.
    pub fn change<T: Serialize + DeserializeOwned, R>(
        self,
        board: Uuid,
        id: Uuid,
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, String> {
        let value: Value = self.peek_value(board, id).ok_or("that isn't on this device yet")?;
        let mut file: T = serde_json::from_value(value).map_err(|err| err.to_string())?;
        let done = f(&mut file);
        let value = serde_json::to_value(&file).map_err(|err| err.to_string())?;
        self.write(board, id, &value)?;
        Ok(done)
    }

    /// Changes document `id` with `f`, on the Loro document itself (live
    /// text: `models::collab`); what `f` returns, if it's here. Nothing
    /// checks it after: `f` keeps to the kind's limits.
    pub fn edit<R>(self, board: Uuid, id: Uuid, f: impl FnOnce(&LoroDoc) -> R) -> Option<R> {
        let done = self.with(board, |board| {
            let held = board.held.get_mut(&id)?;
            let done = f(&held.doc);
            held.doc.commit();
            held.reread();
            board.after_change(id);
            Some(done)
        });
        self.changed();
        done.flatten()
    }

    /// Reads document `id`'s Loro document, if it's here, without
    /// re-rendering on changes.
    pub fn peek_doc<R>(self, board: Uuid, id: Uuid, f: impl FnOnce(&LoroDoc) -> R) -> Option<R> {
        self.with(board, |board| board.held.get(&id).map(|held| f(&held.doc))).flatten()
    }

    /// Moves document `id` (with what's under it) where `to` says: into
    /// another space, if it names one, under a parent there, just before a
    /// sibling (or last); here at once and on the server with the next
    /// push.
    pub fn place(self, board: Uuid, id: Uuid, to: models::sync::DocPlace) {
        self.with(board, |board| board.pend(id, |pending| pending.place = Some(to)));
        self.changed();
    }

    /// Puts document `id` (with what's under it) in the trash, or with
    /// `false` takes it out, here at once and on the server with the next
    /// push.
    pub fn trash(self, board: Uuid, id: Uuid, trash: bool) {
        let bin = if trash { Bin::Trashed(chrono::Utc::now()) } else { Bin::Restored };
        self.with(board, |board| board.pend(id, |pending| pending.bin = Some(bin)));
        self.changed();
    }

    /// Makes a document of `kind` holding `value` in `space` (under
    /// `parent`: a folder, or a quiz's deck), here: its id. It goes to the
    /// server with the next push.
    pub fn create(
        self,
        board: Uuid,
        space: Uuid,
        parent: Option<Uuid>,
        kind: &'static dyn Kind,
        value: &Value,
    ) -> Result<Uuid, String> {
        let id = Uuid::new_v4();
        let new = NewDoc { space, parent, kind: kind.name().to_owned() };
        self.with(board, |board| board.create(id, new, kind, value)).ok_or("nothing's kept here")??;
        self.changed();
        Ok(id)
    }

    /// Waits until the server has document `id`'s changes (to export or
    /// compile what's there), for `give_up_ms` at most.
    pub async fn until_sent(self, board: Uuid, id: Uuid, give_up_ms: u32) {
        let unsent = || self.with(board, |board| board.held.get(&id).is_some_and(Held::unsent)) == Some(true);
        let mut waited = 0;
        while unsent() && waited < give_up_ms {
            crate::sleep(100).await;
            waited += 100;
        }
    }

    /// How document `id`'s changes here are getting on, for an editor's
    /// status line.
    pub fn status(self, board: Uuid, id: Uuid) -> SaveStatus {
        self.track();
        let (unsent, offline) = self
            .with(board, |board| (board.held.get(&id).is_some_and(Held::unsent), board.offline))
            .unwrap_or_default();
        match (unsent, offline) {
            (false, _) => SaveStatus::Saved,
            (true, true) => SaveStatus::NotSent,
            (true, false) => SaveStatus::Saving,
        }
    }

    /// Pulls `board` at once: after something changed on the server that
    /// lists show (moved, trashed, copied into).
    pub fn refresh(self, board: Uuid) {
        self.with(board, Board::relist);
    }

    /// Takes `board`'s documents off this device (the apps' settings): it
    /// isn't kept in step again until it's opened.
    #[cfg(feature = "native")]
    pub fn drop_board(self, board: Uuid) {
        self.with_dropped(|boards, dropped| {
            boards.remove(&board);
            dropped.insert(board);
            disk::save_dropped(dropped);
            disk::remove(board);
        });
        self.changed();
    }

    /// Keeps `board` in step again (it's been opened), if it was dropped.
    #[cfg(feature = "native")]
    fn undrop(self, board: Uuid) {
        self.with_dropped(|_, dropped| {
            if dropped.remove(&board) {
                disk::save_dropped(dropped);
            }
        });
    }

    /// Whether `board` was taken off this device and hasn't been opened
    /// since.
    #[cfg(feature = "native")]
    fn is_dropped(self, board: Uuid) -> bool {
        self.with_dropped(|_, dropped| dropped.contains(&board)).unwrap_or(false)
    }

    /// The boards here and those dropped, read from disk the first time.
    #[cfg(feature = "native")]
    fn with_dropped<R>(
        self,
        f: impl FnOnce(&mut HashMap<Uuid, Board>, &mut std::collections::HashSet<Uuid>) -> R,
    ) -> Option<R> {
        let mut store = self.store?;
        let mut store = store.try_write().ok()?;
        let Store { boards, dropped, .. } = &mut *store;
        Some(f(boards, dropped.get_or_insert_with(disk::dropped)))
    }

    /// Notes whether `board` has changes not sent yet, on disk too.
    #[cfg(feature = "native")]
    fn note_unsent(self, board: Uuid, unsent: bool) {
        let Some(mut store) = self.store else { return };
        let flipped = {
            let Ok(mut store) = store.try_write() else { return };
            let boards = store.unsent.get_or_insert_with(disk::unsent);
            let flipped = if unsent { boards.insert(board) } else { boards.remove(&board) };
            if flipped {
                disk::save_unsent(boards);
            }
            flipped
        };
        if flipped {
            self.changed();
        }
    }

    /// Pulls those of `boards` (kept here, not open) that changed since they
    /// were last pulled here, one at a time, after asking where all of them
    /// stand in one small request (`api::sync::board_marks`). Each is let
    /// go of after, unless it's been opened meanwhile. Stops at the first
    /// that can't be reached: the next check tries again. Gives back those
    /// it pulled, or `None` if the server couldn't be asked.
    #[cfg(feature = "native")]
    async fn check_boards(self, boards: Vec<Uuid>) -> Option<Vec<Uuid>> {
        let mut pulled = Vec::new();
        if boards.is_empty() {
            return Some(pulled);
        }
        let marks = api::sync::board_marks(boards).await.ok()?;
        for (board, mark) in marks {
            let had = self.with_marks(|marks| marks.get(&board).copied()).flatten();
            if had == Some(mark) {
                continue;
            }
            if !self.pull(board).await {
                return Some(pulled);
            }
            pulled.push(board);
            self.keep(board, None);
            self.with_marks(|marks| {
                marks.insert(board, mark);
                disk::save_marks(marks);
            });
            self.release(board);
        }
        Some(pulled)
    }

    #[cfg(feature = "native")]
    fn with_marks<R>(self, f: impl FnOnce(&mut HashMap<Uuid, models::sync::BoardMark>) -> R) -> Option<R> {
        let mut store = self.store?;
        let mut store = store.try_write().ok()?;
        Some(f(store.marks.get_or_insert_with(disk::marks)))
    }

    /// Takes `board` out of memory (it stays on disk), if nothing's using
    /// it: not open, no sync loop, nothing to send or write.
    #[cfg(feature = "native")]
    fn release(self, board: Uuid) {
        let Some(mut store) = self.store else { return };
        let Ok(mut store) = store.try_write() else { return };
        let idle = store.boards.get(&board).is_some_and(|docs| {
            docs.open.is_empty()
                && docs.wake.as_ref().is_none_or(UnboundedSender::is_closed)
                && !docs.unsent()
                && !docs.index_stale
        });
        if idle {
            store.boards.remove(&board);
        }
    }

    /// The boards with changes kept here and not sent yet.
    #[cfg(feature = "native")]
    fn unsent_boards(self) -> Vec<Uuid> {
        self.track();
        let Some(mut store) = self.store else { return Vec::new() };
        let Ok(mut store) = store.try_write() else { return Vec::new() };
        store.unsent.get_or_insert_with(disk::unsent).iter().copied().collect()
    }

    fn open(self, board: Uuid, id: Uuid) {
        self.with(board, |board| board.open(id));
    }

    /// Fetches document `id` on `board` ahead of its being opened (a link
    /// to it pointed at: `pages::board::warm`), if it isn't here or on its
    /// way: so it opens at once. Opening it meanwhile waits for this; if
    /// this fails, opening asks again.
    pub(crate) fn warm(self, board: Uuid, id: Uuid) {
        let start = self.with(board, |board| {
            if board.held.contains_key(&id) || board.warming.contains(&id) {
                return false;
            }
            board.warming.insert(id)
        });
        if start != Some(true) {
            return;
        }
        spawn(async move {
            let opened = api::sync::open_docs(board, vec![id]).await;
            let changed = self.with(board, |board| {
                board.warming.remove(&id);
                let changed = opened.map(|opened| board.take_opened(opened)).unwrap_or(false);
                // Opened meanwhile and still not here: ask again.
                if board.open.contains_key(&id) && !board.held.contains_key(&id) {
                    board.want();
                }
                changed
            });
            if changed == Some(true) {
                self.changed();
            }
        });
    }

    /// The documents open here, on every board, that the server has: each
    /// at the edit it has, for the gateway to send what comes after.
    fn open_docs(self) -> Vec<DocAt> {
        let Some(store) = self.store else { return Vec::new() };
        let Ok(store) = store.try_read() else { return Vec::new() };
        let mut docs: Vec<DocAt> = store
            .boards
            .iter()
            .flat_map(|(board, docs)| {
                docs.open.keys().filter_map(|id| {
                    let head = docs.held.get(id)?.head?;
                    Some(DocAt { board: *board, id: *id, head })
                })
            })
            .collect();
        // The same order each time, so the same set reads as unchanged.
        docs.sort_by_key(|doc| doc.id);
        docs.truncate(MAX_OPEN_DOCS);
        docs
    }

    /// Takes in what the gateway says about a document open here.
    fn hear(self, news: DocNews) {
        let changed = match news {
            DocNews::Edits { board, doc, edits } => self.with(board, |board| board.take_edits(doc, edits)),
            DocNews::Behind { board, doc } => self.with(board, |board| {
                board.fall_behind(doc);
                false
            }),
        };
        if changed == Some(true) {
            self.changed();
        }
    }

    fn close(self, board: Uuid, id: Uuid) {
        self.with(board, |board| board.close(id));
    }

    /// Notes whether the server was reached.
    fn reached(self, board: Uuid, reached: bool) {
        let flipped = self.with(board, |board| std::mem::replace(&mut board.offline, !reached) == reached);
        if flipped == Some(true) {
            self.changed();
        }
    }

    /// Sends what's unsent on `board`: whether it was reached (or there
    /// was nothing to send).
    async fn push(self, board: Uuid) -> bool {
        let Some(outgoing) = self.with(board, Board::outgoing) else { return true };
        if outgoing.is_empty() {
            return true;
        }
        let docs: Vec<PushDoc> = outgoing.iter().map(|(doc, _, _)| doc.clone()).collect();
        let Ok(outcomes) = api::sync::push_board(board, docs).await else {
            self.reached(board, false);
            return false;
        };
        self.reached(board, true);
        self.with(board, |board| board.pushed(&outgoing, outcomes));
        self.changed();
        true
    }

    /// Pulls what's new on `board`: every document's place and title, and
    /// the contents of those out of the trash and those open. Whether it
    /// heard back.
    async fn pull(self, board: Uuid) -> bool {
        loop {
            let Some((known, open)) = self.with(board, |board| {
                board.relist = false;
                let known: Vec<Known> =
                    board.held.iter().filter_map(|(id, held)| Some(Known { id: *id, head: held.head? })).collect();
                (known, board.open.keys().copied().collect::<Vec<_>>())
            }) else {
                return false;
            };
            // The apps keep every document for offline; the website only
            // those opened.
            let all = cfg!(feature = "native");
            let Ok(pulled) = api::sync::pull_board(board, known, open, Some(all)).await else {
                self.reached(board, false);
                return false;
            };
            self.reached(board, true);
            let more = pulled.more;
            if self.with(board, |board| board.apply(pulled)) == Some(true) {
                self.changed();
            }
            if !more {
                return true;
            }
        }
    }

    /// Fetches the documents open on `board` that aren't here, those alone
    /// (`api::sync::open_docs`), not the board's list: whether it heard
    /// back (or there was nothing to fetch).
    async fn fetch_open(self, board: Uuid) -> bool {
        let Some(missing) = self.with(board, |board| {
            board.wanted = false;
            let behind = std::mem::take(&mut board.behind);
            board
                .open
                .keys()
                .filter(|id| (!board.held.contains_key(id) && !board.warming.contains(id)) || behind.contains(id))
                .copied()
                .take(MAX_OPEN)
                .collect::<Vec<_>>()
        }) else {
            return false;
        };
        if missing.is_empty() {
            return true;
        }
        let Ok(opened) = api::sync::open_docs(board, missing).await else {
            self.reached(board, false);
            return false;
        };
        self.reached(board, true);
        if self.with(board, |board| board.take_opened(opened)) == Some(true) {
            self.changed();
        }
        true
    }
}

/// Reads document `id` on `board` as `T` (`DeviceDocs::value`), keeping
/// it pulled while the component is there.
pub(crate) fn use_device_doc<T: DeserializeOwned>(board: Uuid, id: Uuid) -> Option<T> {
    let docs = use_opened(board, id);
    docs.value(board, id)
}

/// Document `id` on `board` as its kind's file type `T` (a deck's
/// `DeckFile`), with its place and title, keeping it pulled while the
/// component is there: `None` while it comes, `Err` with whether it's not
/// there (or not of `kind`) and why not.
pub(crate) fn use_doc<T: DeserializeOwned>(
    board: Uuid,
    id: Uuid,
    kind: &dyn Kind,
) -> Option<Result<(DocMeta, T), (bool, String)>> {
    let here = use_doc_meta(board, id);
    let docs = use_device_docs();
    let missing = || Some(Err((true, format!("no such {}", kind.name()))));
    match here {
        DocHere::Waiting => None,
        DocHere::Gone => missing(),
        DocHere::Here(meta) if meta.kind != kind.name() => missing(),
        DocHere::Here(meta) => {
            let value: Value = docs.value(board, id)?;
            Some(serde_json::from_value(value).map(|file| (meta, file)).map_err(|err| (false, err.to_string())))
        }
    }
}

/// Opens document `id` on `board` (keeping it pulled while the component
/// is there) and says where it stands, without reading its contents.
pub(crate) fn use_doc_meta(board: Uuid, id: Uuid) -> DocHere {
    let docs = use_opened(board, id);
    let meta = docs.meta(board, id);
    let held = docs.with(board, |board| board.held.contains_key(&id)).unwrap_or(false);
    match meta {
        Some(meta) if held => DocHere::Here(meta),
        None if docs.listed(board) => DocHere::Gone,
        _ => DocHere::Waiting,
    }
}

/// Keeps document `id` open while the component is there, following it
/// if the component is given another.
fn use_opened(board: Uuid, id: Uuid) -> DeviceDocs {
    let docs = use_device_docs();
    let mut opened = use_hook(|| CopyValue::new(None::<(Uuid, Uuid)>));
    if *opened.peek() != Some((board, id)) {
        if let Some((board, id)) = opened.take() {
            docs.close(board, id);
        }
        docs.open(board, id);
        opened.set(Some((board, id)));
    }
    use_drop(move || {
        if let Some((board, id)) = *opened.peek() {
            docs.close(board, id);
        }
    });
    docs
}

/// Keeps `board`'s documents in step with the server while the component
/// is there (the open board's frame): the apps keep them all on disk, the
/// website those opened in memory, with what's unsent in the browser's
/// storage. What's left unsent on the way out goes then (and in the apps,
/// if it can't, later: `BoardSyncs`).
pub(crate) fn use_board_sync(board: Uuid) {
    let docs = use_device_docs();
    let watch = crate::gateway::use_topic(Some(Topic::BoardList(board)));
    #[cfg(feature = "native")]
    use_hook(move || docs.undrop(board));
    // Whose unsent changes the website keeps (the apps keep them on disk,
    // gone on sign-out).
    #[cfg(not(feature = "native"))]
    let user = crate::shell::use_me().map(|me| me.id);
    #[cfg(feature = "native")]
    let user = None;
    use_drop(move || {
        dioxus::core::spawn_forever(async move {
            docs.push(board).await;
            docs.keep(board, user);
        });
    });
    use_future(move || async move {
        // On the website, the first time here: this tab's own key, and what
        // tabs closed before their push left.
        #[cfg(not(feature = "native"))]
        if let Some(user) = user
            && docs.with(board, |board| !std::mem::replace(&mut board.loaded, true)) == Some(true)
        {
            browser::take_in(docs, user, board, true).await;
        }
        let (wake, mut woken) = unbounded();
        docs.with(board, |board| board.wake = Some(wake));
        let mut since_pull = PULL_MS;
        loop {
            // Taken off this device meanwhile (the apps' settings).
            #[cfg(feature = "native")]
            if docs.is_dropped(board) {
                return;
            }
            let (dirty, wanted, relist) = docs
                .with(board, |board| (board.dirty || board.unsent(), board.wanted, board.relist))
                .unwrap_or_default();
            // A page opened: just its documents, before anything else.
            if wanted {
                docs.fetch_open(board).await;
            }
            if dirty {
                // Kept first, in case the app or tab closes meanwhile.
                docs.keep(board, user);
                docs.push(board).await;
            }
            // The list: on the first turn, every `PULL_MS` (or
            // `OFFLINE_PULL_MS`), and when the server says it changed;
            // never just for a page, or for typing.
            let every = if watch.heard() { PULL_MS } else { OFFLINE_PULL_MS };
            // Asked first, so a change heard is taken by this pull.
            let moved = watch.moved();
            let due = relist || since_pull >= every || moved;
            if due {
                watch.fetching();
            }
            if due && docs.pull(board).await {
                since_pull = 0;
                // What tabs closed since left.
                #[cfg(not(feature = "native"))]
                if let Some(user) = user {
                    browser::take_in(docs, user, board, false).await;
                }
            }
            docs.keep(board, user);
            nap(PUSH_MS, &mut woken).await;
            since_pull += PUSH_MS;
        }
    });
}

/// Keeps the gateway told which documents are open here, and takes in
/// their edits as it brings them (docs/plans/doc-stream.md). Once, in the
/// shell, beside the gateway.
pub(crate) fn use_doc_stream() {
    let docs = use_device_docs();
    let gateway = crate::gateway::try_use_gateway();
    use_future(move || async move {
        let Some(gateway) = gateway else { return };
        let Some(mut news) = gateway.take_news() else { return };
        loop {
            gateway.open_docs(docs.open_docs());
            // A document opened or fetched shows up on the next turn; its
            // edits since then come with it (`ToGateway::Docs`).
            let tick = std::pin::pin!(crate::sleep(PUSH_MS));
            match futures_util::future::select(news.next(), tick).await {
                futures_util::future::Either::Left((Some(heard), _)) => {
                    docs.hear(heard);
                    while let Ok(heard) = news.try_recv() {
                        docs.hear(heard);
                    }
                }
                futures_util::future::Either::Left((None, _)) => return,
                futures_util::future::Either::Right(_) => {}
            }
        }
    });
}

/// Waits `ms`, or less if woken (`Board::want`).
async fn nap(ms: u32, woken: &mut UnboundedReceiver<()>) {
    let sleep = std::pin::pin!(crate::sleep(ms));
    futures_util::future::select(sleep, woken.next()).await;
    // However many wakes came, one pull answers them.
    while woken.try_recv().is_ok() {}
}

/// The apps' shell: sends what's left unsent on boards you've left (made
/// offline, say), each until it's gone, but on the board open, which its
/// frame keeps in step, and those taken off the device by hand. Only that
/// board is kept in step: others show what they had when last open, and
/// catch up when opened.
#[cfg(feature = "native")]
#[component]
pub(crate) fn BoardSyncs(boards: Vec<Uuid>, open: Option<Uuid>) -> Element {
    let docs = use_device_docs();
    let unsent = docs.unsent_boards();
    let left: Vec<Uuid> = boards
        .into_iter()
        .filter(|board| Some(*board) != open && unsent.contains(board) && !docs.is_dropped(*board))
        .collect();
    rsx! {
        for board in left {
            SendUnsent { key: "{board}", board }
        }
    }
}

/// Sends `board`'s unsent changes until there are none, then stops: no
/// pulls, no gateway, for a board nobody's looking at.
#[cfg(feature = "native")]
#[component]
fn SendUnsent(board: Uuid) -> Element {
    let docs = use_device_docs();
    use_future(move || async move {
        loop {
            if docs.with(board, |board| board.unsent()) != Some(true) {
                docs.note_unsent(board, false);
                return;
            }
            let reached = docs.push(board).await;
            docs.keep(board, None);
            crate::sleep(if reached { PUSH_MS } else { OFFLINE_PULL_MS }).await;
        }
    });
    rsx! {}
}

/// How often, in the apps, the boards kept here but not open are checked
/// for changes (`DeviceDocs::check_boards`): every `CHECK_MS` and up to as
/// long again, spread so devices don't ask at once; the first a minute or
/// so after starting.
#[cfg(feature = "native")]
const CHECK_MS: u32 = 5 * 60_000;
#[cfg(feature = "native")]
const FIRST_CHECK_MS: u32 = 60_000;

/// The apps' shell: keeps the boards you're on but don't have open close
/// to the server's, as a file sync would, so switching to one offline
/// shows it nearly as it is: a check every 5 to 10 minutes, and a pull of
/// those that changed. No gateway, no list pulls in between. A board
/// pulled, or never opened here, also gets its side panel kept
/// (`Key::Board`, as `BoardLoader` keeps it), or it couldn't open offline.
#[cfg(feature = "native")]
#[component]
pub(crate) fn BackgroundBoards(boards: Vec<Uuid>, open: Option<Uuid>) -> Element {
    let docs = use_device_docs();
    let cache = crate::cache::use_cache();
    // The loop reads the latest, not what it started with.
    let mut latest = use_hook(|| CopyValue::new((Vec::<Uuid>::new(), None::<Uuid>)));
    latest.set((boards, open));
    use_future(move || async move {
        crate::sleep(FIRST_CHECK_MS / 2 + spread(FIRST_CHECK_MS)).await;
        loop {
            let (boards, open) = latest.peek().clone();
            let kept: Vec<Uuid> = boards
                .into_iter()
                .filter(|board| Some(*board) != open && !docs.is_dropped(*board))
                .take(models::sync::MAX_MARKS)
                .collect();
            if let Some(pulled) = docs.check_boards(kept.clone()).await {
                for board in kept {
                    let key = crate::cache::Key::Board(board);
                    let kept_here = cache.get::<(models::board::Board, Option<models::board::BoardNav>)>(&key);
                    if (pulled.contains(&board) || kept_here.is_none())
                        && let Ok((found, nav)) = api::boards::kept_board(board).await
                    {
                        cache.put(key, (found, Some(nav)));
                    }
                }
            }
            crate::sleep(CHECK_MS + spread(CHECK_MS)).await;
        }
    });
    rsx! {}
}

/// Somewhere from nothing to `ms`, different each time: enough to keep
/// devices that started together from asking together.
#[cfg(feature = "native")]
fn spread(ms: u32) -> u32 {
    let nanos = u64::from(chrono::Utc::now().timestamp_subsec_nanos());
    u32::try_from(nanos.wrapping_mul(2_654_435_761) % u64::from(ms.max(1))).unwrap_or(0)
}
