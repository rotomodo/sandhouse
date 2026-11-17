//! One gateway connection's open documents (docs/plans/doc-stream.md):
//! which it has open (`ToGateway::Docs`), what each was missing when
//! opened, and each edit after as it commits (`Notice::Edit`), queued to go
//! out between the connection's other messages (`pop_outgoing`).
//!
//! Who may see a document is checked when it's opened, the way opening it
//! is (`actions::sync::open`): on the board, in a space they see. And again
//! when the board's side panel changes (`Topic::BoardNav`: members, spaces,
//! who's in them), at most every `RECHECK`: what they no longer see stops.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::{Duration, Instant},
};

use models::{
    collab::Bytes,
    gateway::{DocAt, EDIT_CHUNK_BYTES, FromGateway, MAX_OPEN_DOCS, SeqEdit, Topic},
};
use uuid::Uuid;

use crate::{actions::Actor, bus::Notice, db, state::AppState};

/// The most bytes of edits waiting to go out to one connection; past it,
/// what's waiting is dropped and the connection told to `Resync`.
pub const MAX_QUEUED_BYTES: usize = 8 * 1024 * 1024;
/// The most bytes of edits one document's catch-up sends; past it, the
/// device fetches it as before (`FromGateway::Behind`).
const CATCH_UP_BYTES: i64 = 1024 * 1024;
/// How often who sees what is checked again, at most, per board.
const RECHECK: Duration = Duration::from_secs(30);

/// One connection's open documents. Closes them on the bus when dropped.
pub struct DocStream {
    state: AppState,
    me: Uuid,
    open: HashMap<Uuid, Opened>,
    queue: VecDeque<FromGateway>,
    queued: usize,
    checked: HashMap<Uuid, Instant>,
    /// Whether the client takes others' carets (`ToGateway::HearCarets`).
    carets: bool,
}

/// An open document: its board, and the last edit sent (or that the device
/// had).
#[derive(Clone, Copy)]
struct Opened {
    board: Uuid,
    head: i64,
}

impl DocStream {
    pub fn new(state: AppState, me: Uuid) -> Self {
        DocStream {
            state,
            me,
            open: HashMap::new(),
            queue: VecDeque::new(),
            queued: 0,
            checked: HashMap::new(),
            carets: false,
        }
    }

    /// Whether `doc` is open here, which says they may see it.
    pub fn is_open(&self, doc: Uuid) -> bool {
        self.open.contains_key(&doc)
    }

    /// Others' carets in the documents open here go out from now on.
    pub fn hear_carets(&mut self) {
        self.carets = true;
    }

    /// The documents open now (`ToGateway::Docs`): those newly open are
    /// checked, and what each is missing queued; those no longer open
    /// stop. The answer says which are open.
    pub async fn set(&mut self, wanted: Vec<DocAt>) -> FromGateway {
        let mut seen = HashSet::new();
        let wanted: Vec<DocAt> = wanted.into_iter().filter(|doc| seen.insert(doc.id)).take(MAX_OPEN_DOCS).collect();
        let gone: Vec<Uuid> = self.open.keys().filter(|id| !seen.contains(id)).copied().collect();
        for id in gone {
            self.close(id);
        }
        let new: Vec<DocAt> = wanted.into_iter().filter(|doc| !self.open.contains_key(&doc.id)).collect();
        let mut by_board: HashMap<Uuid, Vec<DocAt>> = HashMap::new();
        for doc in new {
            by_board.entry(doc.board).or_default().push(doc);
        }
        for (board, docs) in by_board {
            let ids: Vec<Uuid> = docs.iter().map(|doc| doc.id).collect();
            let visible = self.visible(board, &ids).await;
            let docs: Vec<DocAt> = docs.into_iter().filter(|doc| visible.contains(&doc.id)).collect();
            // On the bus first, so no edit committed meanwhile is missed;
            // one that's in both the catch-up and the bus goes once (`head`).
            for doc in &docs {
                self.state.bus.open_doc(doc.id);
                self.open.insert(doc.id, Opened { board, head: doc.head });
            }
            self.catch_up(board, &docs).await;
            self.checked.entry(board).or_insert_with(Instant::now);
        }
        FromGateway::Opened { docs: self.open.keys().copied().collect() }
    }

    /// What `docs` (just opened, on `board`) are missing since the edit
    /// each has: their edits, or `Behind` for one too far behind for that
    /// (folded away, or more than `CATCH_UP_BYTES`).
    async fn catch_up(&mut self, board: Uuid, docs: &[DocAt]) {
        if docs.is_empty() {
            return;
        }
        let asked: Vec<(Uuid, Option<i64>)> = docs.iter().map(|doc| (doc.id, Some(doc.head))).collect();
        let budget = CATCH_UP_BYTES.saturating_mul(i64::try_from(docs.len()).unwrap_or(i64::MAX));
        let states = match db::space_docs::states(&self.state.db, board, &asked, budget).await {
            Ok((states, _)) => states,
            Err(err) => {
                tracing::warn!(%board, "reading open documents' edits: {err}");
                Vec::new()
            }
        };
        for doc in docs {
            let state = states.iter().find(|(id, _)| *id == doc.id).map(|(_, state)| state);
            let edits = match state {
                // Edits after the device's, numbered on from it.
                Some(state)
                    if state.snapshot.is_none()
                        && i64::try_from(state.edits.len()).ok() == Some(state.head - doc.head) =>
                {
                    state.edits.iter().zip(doc.head + 1..).map(|(edit, seq)| (seq, edit.0.as_slice())).collect()
                }
                _ => {
                    self.push(FromGateway::Behind { board, doc: doc.id }, 0);
                    if let (Some(state), Some(opened)) = (state, self.open.get_mut(&doc.id)) {
                        opened.head = state.head;
                    }
                    continue;
                }
            };
            self.send_edits(board, doc.id, edits);
        }
    }

    /// A notice from the bus: an open document's edit queued, or what's no
    /// longer visible closed. False if this connection fell too far behind:
    /// it's to `Resync`, and what was waiting is dropped.
    pub async fn heard(&mut self, notice: &Notice) -> bool {
        match notice {
            Notice::Edit { doc, seq, edit } => {
                let Some(opened) = self.open.get(doc).copied() else { return true };
                if *seq > opened.head {
                    self.send_edits(opened.board, *doc, vec![(*seq, edit.as_ref())]);
                }
            }
            Notice::Missed { doc } => {
                if let Some(opened) = self.open.get(doc).copied() {
                    self.push(FromGateway::Behind { board: opened.board, doc: *doc }, 0);
                }
            }
            Notice::Caret(notice) => {
                if self.carets
                    && notice.user != self.me
                    && let Some(opened) = self.open.get(&notice.doc).copied()
                {
                    let (doc, user, caret) = (notice.doc, notice.user, notice.caret.clone());
                    self.push(FromGateway::Caret { board: opened.board, doc, user, caret }, 0);
                }
            }
            Notice::Changed(Topic::BoardNav(board)) => self.recheck(*board).await,
            Notice::Changed(_) | Notice::Resync => {}
        }
        if self.queued > MAX_QUEUED_BYTES {
            self.queue.clear();
            self.queued = 0;
            return false;
        }
        true
    }

    /// The next message waiting to go out, oldest first.
    pub fn pop_outgoing(&mut self) -> Option<FromGateway> {
        let msg = self.queue.pop_front()?;
        self.queued = self.queued.saturating_sub(message_bytes(&msg));
        Some(msg)
    }

    pub fn has_outgoing(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Queues `edits` of `doc` (in order, after its `head`): together while
    /// they fit in a message, one too big in `EditChunk`s. Moves `head`.
    fn send_edits(&mut self, board: Uuid, doc: Uuid, edits: Vec<(i64, &[u8])>) {
        let mut batch: Vec<SeqEdit> = Vec::new();
        let mut batch_bytes = 0;
        for (seq, edit) in edits {
            if edit.len() > EDIT_CHUNK_BYTES {
                self.flush(board, doc, &mut batch, &mut batch_bytes);
                let parts = edit.len().div_ceil(EDIT_CHUNK_BYTES);
                let parts_u32 = u32::try_from(parts).unwrap_or(u32::MAX);
                for (part, bytes) in (0u32..).zip(edit.chunks(EDIT_CHUNK_BYTES)) {
                    let bytes = Bytes(bytes.to_vec());
                    let size = bytes.0.len();
                    self.push(FromGateway::EditChunk { board, doc, seq, part, parts: parts_u32, bytes }, size);
                }
            } else {
                if batch_bytes + edit.len() > EDIT_CHUNK_BYTES {
                    self.flush(board, doc, &mut batch, &mut batch_bytes);
                }
                batch_bytes += edit.len();
                batch.push(SeqEdit { seq, edit: Bytes(edit.to_vec()) });
            }
            if let Some(opened) = self.open.get_mut(&doc) {
                opened.head = opened.head.max(seq);
            }
        }
        self.flush(board, doc, &mut batch, &mut batch_bytes);
    }

    fn flush(&mut self, board: Uuid, doc: Uuid, batch: &mut Vec<SeqEdit>, bytes: &mut usize) {
        if batch.is_empty() {
            return;
        }
        let edits = std::mem::take(batch);
        self.push(FromGateway::Edits { board, doc, edits }, *bytes);
        *bytes = 0;
    }

    fn push(&mut self, msg: FromGateway, bytes: usize) {
        self.queued += bytes;
        self.queue.push_back(msg);
    }

    fn close(&mut self, id: Uuid) {
        if self.open.remove(&id).is_some() {
            self.state.bus.close_doc(id);
        }
    }

    /// Who sees what on `board` may have changed: what's open there that
    /// they no longer see stops (at most every `RECHECK`).
    async fn recheck(&mut self, board: Uuid) {
        let ids: Vec<Uuid> = self.open.iter().filter(|(_, opened)| opened.board == board).map(|(id, _)| *id).collect();
        if ids.is_empty() || self.checked.get(&board).is_some_and(|at| at.elapsed() < RECHECK) {
            return;
        }
        self.checked.insert(board, Instant::now());
        let visible = self.visible(board, &ids).await;
        let gone: Vec<Uuid> = ids.into_iter().filter(|id| !visible.contains(id)).collect();
        if gone.is_empty() {
            return;
        }
        for id in gone {
            self.close(id);
        }
        self.push(FromGateway::Opened { docs: self.open.keys().copied().collect() }, 0);
    }

    /// Those of `ids` on `board` they may open: on the board, in a space
    /// they see (in the trash too, as opening allows).
    async fn visible(&self, board: Uuid, ids: &[Uuid]) -> HashSet<Uuid> {
        let found: Result<Vec<Uuid>, crate::actions::ActionError> = async {
            Actor::checking(&self.state, self.me).reach(board).await?;
            let spaces = db::spaces::visible_ids(&self.state.db, board, self.me).await?;
            let metas = db::sync::metas(&self.state.db, board, &spaces, Some(ids)).await?;
            Ok(metas.into_iter().map(|meta| meta.id).collect())
        }
        .await;
        found.map(|ids| ids.into_iter().collect()).unwrap_or_default()
    }
}

impl Drop for DocStream {
    fn drop(&mut self) {
        for id in self.open.keys() {
            self.state.bus.close_doc(*id);
        }
    }
}

/// About how many bytes of edits a message carries, for the budget.
fn message_bytes(msg: &FromGateway) -> usize {
    match msg {
        FromGateway::Edits { edits, .. } => edits.iter().map(|edit| edit.edit.0.len()).sum(),
        FromGateway::EditChunk { bytes, .. } => bytes.0.len(),
        _ => 0,
    }
}
