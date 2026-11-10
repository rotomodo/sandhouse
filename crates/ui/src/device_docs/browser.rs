//! The website's copy of what's unsent on each board, in the browser's
//! storage (`stored`, under `sandhouse.unsent.<user>.<board>`), so a tab
//! closed before its push loses nothing: each document with unsent changes,
//! whole, with how far the server has it, as `disk` keeps documents in the
//! apps. Only those, as `localStorage` holds a few MB: each goes once it's
//! sent, and what doesn't fit isn't kept. Gone on sign-out (`wipe`).
//!
//! Moves and the trash not sent yet (`Board::pending`) are kept there too,
//! each with the tab that made it.
//!
//! Tabs on the same board share the key, so a tab writing it keeps what
//! another kept (`merge`): it drops an entry only once it knows the server
//! has it, or has answered it.

use dioxus::prelude::*;
use loro::{ExportMode, VersionVector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use models::{
    collab::Bytes,
    space_doc,
    sync::{DocMeta, NewDoc},
};

use super::{Board, DeviceDocs, Held, Pending};
use crate::stored;

const PREFIX: &str = "sandhouse.unsent.";

/// This tab, for its moves among those kept (each tab is its own wasm
/// instance).
static TAB: std::sync::LazyLock<Uuid> = std::sync::LazyLock::new(Uuid::new_v4);

/// What's kept of a board.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Kept {
    #[serde(default)]
    docs: Vec<Unsent>,
    #[serde(default)]
    moves: Vec<Moved>,
}

impl Kept {
    pub(super) fn is_empty(&self) -> bool {
        self.docs.is_empty() && self.moves.is_empty()
    }
}

/// A document's move or trash not sent yet, and the tab that made it (or
/// took it on from a closed one).
#[derive(Serialize, Deserialize)]
struct Moved {
    tab: Uuid,
    id: Uuid,
    pending: Pending,
}

/// One document with unsent changes.
#[derive(Serialize, Deserialize)]
pub(super) struct Unsent {
    id: Uuid,
    kind: String,
    head: Option<i64>,
    /// What the server has of it (`Held::server`), encoded.
    server: Bytes,
    new: Option<NewDoc>,
    /// Its list entry, for one made here (the server doesn't list it yet).
    meta: Option<DocMeta>,
    /// The document, as a Loro snapshot.
    doc: Bytes,
    /// What the snapshot holds (its oplog's version vector), encoded.
    vv: Bytes,
}

fn key(user: Uuid, board: Uuid) -> String {
    format!("{PREFIX}{user}.{board}")
}

/// What's kept of `board` for `user`, if anything.
pub(super) async fn load(user: Uuid, board: Uuid) -> Kept {
    let Some(text) = stored::load(&key(user, board)).await else { return Kept::default() };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Takes what was kept back into `board`, to be sent. A document here
/// already (opened in this tab before) takes it in, which changes nothing
/// it had; a move or trash is taken on unless this tab has one of its own
/// for that document.
pub(super) fn restore(board: &mut Board, kept: Kept) {
    for moved in kept.moves {
        if !board.pending.contains_key(&moved.id) && !answered(board, &moved) {
            board.pend(moved.id, |pending| *pending = moved.pending);
        }
    }
    for unsent in kept.docs {
        let Some(kind) = space_doc::kind(&unsent.kind) else { continue };
        match board.held.get_mut(&unsent.id) {
            Some(held) => {
                if held.doc.import(&unsent.doc.0).is_err() {
                    continue;
                }
                held.reread();
            }
            None => {
                let Ok(doc) = space_doc::load(&unsent.doc.0) else { continue };
                let server = VersionVector::decode(&unsent.server.0).unwrap_or_default();
                let mut held = Held { doc, kind, head: unsent.head, server, new: unsent.new, value: Value::Null };
                held.reread();
                board.held.insert(unsent.id, held);
            }
        }
        if let Some(meta) = unsent.meta
            && !board.metas.iter().any(|there| there.id == meta.id)
        {
            board.metas.push(meta);
        }
        board.dirty = true;
    }
}

/// Keeps `board`'s unsent documents for `user`, if anything changed here
/// since last time, merged with what other tabs kept (`merge`); with none
/// left, forgets the key.
pub(super) async fn save(docs: DeviceDocs, user: Uuid, board: Uuid) {
    if docs.with(board, |board| std::mem::take(&mut board.index_stale)) != Some(true) {
        return;
    }
    let stored = load(user, board).await;
    let Some((kept, taken_in)) = docs.with(board, |board| merge(board, *TAB, stored)) else { return };
    if taken_in {
        docs.changed();
    }
    let json = if kept.is_empty() { None } else { serde_json::to_string(&kept).ok() };
    stored::save(&key(user, board), json.as_deref());
}

/// Whether this tab saw the server answer `moved` (taken or not).
fn answered(board: &Board, moved: &Moved) -> bool {
    let wanted = moved.pending;
    board.answered.iter().any(|(id, sent)| {
        *id == moved.id
            && (wanted.place.is_none() || wanted.place == sent.place)
            && (wanted.bin.is_none() || wanted.bin == sent.bin)
    })
}

/// What to keep: this tab's (`tab`) unsent documents and moves, and of
/// what's `stored` (other tabs' too), whatever this tab doesn't know the
/// server has. An entry for a document here is taken into it (so it's sent
/// from here too, and kept as this tab's), unless the server turned that
/// document away; one for a document not here is kept as it is, unless the
/// server's list says it's gone. Other tabs' moves are kept as they are
/// until this tab sees them answered (it sends them only once it takes
/// them on, `restore`). Whether anything was taken in.
pub(super) fn merge(board: &mut Board, tab: Uuid, stored: Kept) -> (Kept, bool) {
    let mut moves: Vec<Moved> =
        board.pending.iter().map(|(id, pending)| Moved { tab, id: *id, pending: *pending }).collect();
    moves.extend(stored.moves.into_iter().filter(|moved| moved.tab != tab && !answered(board, moved)));
    let mut others = Vec::new();
    let mut taken = Vec::new();
    for entry in stored.docs {
        if board.turned_away.contains(&entry.id) {
            continue;
        }
        let Ok(vv) = VersionVector::decode(&entry.vv.0) else { continue };
        match board.held.get_mut(&entry.id) {
            // Sent (by whichever tab), as far as this tab knows.
            Some(held) if held.server.includes_vv(&vv) => {}
            // Here already, with all of it: this tab's entry covers it.
            Some(held) if held.doc.oplog_vv().includes_vv(&vv) => {}
            Some(held) => match held.doc.import(&entry.doc.0) {
                Ok(_) => {
                    held.reread();
                    taken.push(entry.id);
                }
                Err(_) => others.push(entry),
            },
            None => {
                let gone = board.listed && entry.new.is_none() && !board.metas.iter().any(|meta| meta.id == entry.id);
                if !gone {
                    others.push(entry);
                }
            }
        }
    }
    for id in &taken {
        board.after_change(*id);
    }
    let mut docs = unsent(board);
    others.retain(|other| !docs.iter().any(|mine| mine.id == other.id));
    docs.extend(others);
    (Kept { docs, moves }, !taken.is_empty())
}

/// `board`'s documents with unsent changes, as they're kept.
fn unsent(board: &Board) -> Vec<Unsent> {
    board
        .held
        .iter()
        .filter(|(_, held)| held.unsent())
        .filter_map(|(id, held)| {
            Some(Unsent {
                id: *id,
                kind: held.kind.name().to_owned(),
                head: held.head,
                server: Bytes(held.server.encode()),
                new: held.new.clone(),
                meta: held.new.as_ref().and_then(|_| board.metas.iter().find(|meta| meta.id == *id).cloned()),
                doc: Bytes(held.doc.export(ExportMode::Snapshot).ok()?),
                vv: Bytes(held.doc.oplog_vv().encode()),
            })
        })
        .collect()
}

/// Forgets every board's unsent documents (signed out).
pub(crate) fn wipe() {
    // Through `dioxus.recv()`, so nothing needs escaping.
    const WIPE_JS: &str = r#"
const prefix = await dioxus.recv();
try {
  for (const key of Object.keys(localStorage)) {
    if (key.startsWith(prefix)) localStorage.removeItem(key);
  }
} catch (_) {}
"#;
    let _ = document::eval(WIPE_JS).send(PREFIX);
}
