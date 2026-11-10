//! The apps' copy of each board's documents, in the app's data folder
//! (`docs/<server>/<board>/`): `index.json` (what each is, where, and how
//! far the server has it) and one `<id>.loro` per document, unsent
//! changes and all. Gone on sign-out (`wipe`). The boards taken off the
//! device by hand are listed in `docs/<server>/dropped.json`.

use std::{collections::HashSet, fs, path::PathBuf};

use loro::{ExportMode, VersionVector};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use models::{
    collab::Bytes,
    space_doc,
    sync::{DocMeta, NewDoc},
};

use super::{Board, Held};

#[derive(Serialize, Deserialize)]
struct Index {
    metas: Vec<DocMeta>,
    held: Vec<HeldEntry>,
}

#[derive(Serialize, Deserialize)]
struct HeldEntry {
    id: Uuid,
    kind: String,
    head: Option<i64>,
    /// What the server has of it (`Held::server`), encoded. Missing from
    /// copies kept before it: then everything goes again, which changes
    /// nothing the server has.
    #[serde(default)]
    server: Bytes,
    new: Option<NewDoc>,
}

fn root() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("sandhouse").join("docs"))
}

/// This server's boards.
fn server_dir() -> Option<PathBuf> {
    let server: String = crate::native::server_url()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    Some(root()?.join(server))
}

fn dir(board: Uuid) -> Option<PathBuf> {
    Some(server_dir()?.join(board.to_string()))
}

/// Reads what's kept of `board` into `into`.
pub(super) fn load(board: Uuid, into: &mut Board) {
    let Some(dir) = dir(board) else { return };
    let Some(index) =
        fs::read(dir.join("index.json")).ok().and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok())
    else {
        return;
    };
    into.metas = index.metas;
    into.listed = true;
    for entry in index.held {
        let Some(kind) = space_doc::kind(&entry.kind) else { continue };
        let Ok(bytes) = fs::read(dir.join(format!("{}.loro", entry.id))) else { continue };
        let Ok(doc) = space_doc::load(&bytes) else { continue };
        let server = VersionVector::decode(&entry.server.0).unwrap_or_default();
        let mut held = Held { doc, kind, head: entry.head, server, new: entry.new, value: Default::default() };
        held.reread();
        into.held.insert(entry.id, held);
    }
}

/// Writes `board`'s index, and the documents changed since last time.
pub(super) fn save(board: &mut Board) {
    if !std::mem::take(&mut board.index_stale) {
        return;
    }
    let Some(dir) = dir(board.id) else { return };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    for id in std::mem::take(&mut board.on_disk_stale) {
        let path = dir.join(format!("{id}.loro"));
        match board.held.get(&id).and_then(|held| held.doc.export(ExportMode::Snapshot).ok()) {
            Some(bytes) => {
                let _ = fs::write(path, bytes);
            }
            None => {
                let _ = fs::remove_file(path);
            }
        }
    }
    let index = Index {
        metas: board.metas.clone(),
        held: board
            .held
            .iter()
            .map(|(id, held)| HeldEntry {
                id: *id,
                kind: held.kind.name().to_owned(),
                head: held.head,
                server: Bytes(held.server.encode()),
                new: held.new.clone(),
            })
            .collect(),
    };
    if let Ok(json) = serde_json::to_vec(&index) {
        let _ = fs::write(dir.join("index.json"), json);
    }
}

/// Forgets every board's documents (signing out).
pub(crate) fn wipe() {
    if let Some(root) = root() {
        let _ = fs::remove_dir_all(root);
    }
}

/// A board kept on this device, and how much room it takes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Kept {
    pub board: Uuid,
    pub bytes: u64,
}

/// Every board kept on this device for this server, biggest first.
pub(crate) fn kept() -> Vec<Kept> {
    let Some(entries) = server_dir().and_then(|dir| fs::read_dir(dir).ok()) else { return Vec::new() };
    let mut kept: Vec<Kept> = entries
        .flatten()
        .filter_map(|entry| {
            let board = entry.file_name().to_str()?.parse().ok()?;
            let bytes = fs::read_dir(entry.path())
                .ok()?
                .flatten()
                .filter_map(|file| file.metadata().ok())
                .map(|meta| meta.len())
                .sum();
            Some(Kept { board, bytes })
        })
        .collect();
    kept.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    kept
}

/// The boards taken off this device by hand.
pub(super) fn dropped() -> HashSet<Uuid> {
    server_dir()
        .and_then(|dir| fs::read(dir.join("dropped.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(super) fn save_dropped(dropped: &HashSet<Uuid>) {
    let Some(dir) = server_dir() else { return };
    if fs::create_dir_all(&dir).is_ok()
        && let Ok(json) = serde_json::to_vec(dropped)
    {
        let _ = fs::write(dir.join("dropped.json"), json);
    }
}

/// Takes `board`'s folder off this device, noting it as dropped.
pub(super) fn remove(board: Uuid, dropped: Option<&HashSet<Uuid>>) {
    if let Some(dir) = dir(board) {
        let _ = fs::remove_dir_all(dir);
    }
    if let Some(dropped) = dropped {
        save_dropped(dropped);
    }
}
