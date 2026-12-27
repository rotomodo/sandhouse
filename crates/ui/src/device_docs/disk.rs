//! The apps' copy of each board's documents, in the app's data folder
//! (`docs/<server>/<board>/`): `index.json` (what each is, where, and how
//! far the server has it) and one `<id>.loro` per document, unsent
//! changes and all, and `files/`, the pictures and files seen there
//! (`keep_file`). Gone on sign-out (`wipe`). The boards taken off the
//! device by hand are listed in `docs/<server>/dropped.json`, those with
//! changes not sent yet in `unsent.json`, and where each stood when last
//! pulled in the background in `marks.json`.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use loro::ExportMode;
use models::sync::BoardMark;
use uuid::Uuid;

use super::{Board, index::Index};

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
    into.restore(index, |entry| fs::read(dir.join(format!("{}.loro", entry.id))).ok());
    into.listed = true;
}

/// Writes `into`'s index, and the documents changed since last time.
pub(super) fn save(board: Uuid, into: &mut Board) {
    let Some(dir) = dir(board) else { return };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    for id in std::mem::take(&mut into.on_disk_stale) {
        let path = dir.join(format!("{id}.loro"));
        match into.held.get(&id).and_then(|held| held.doc.export(ExportMode::Snapshot).ok()) {
            Some(bytes) => {
                let _ = fs::write(path, bytes);
            }
            None => {
                let _ = fs::remove_file(path);
            }
        }
    }
    if let Ok(json) = serde_json::to_vec(&into.index(true)) {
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

/// Every board kept on this device for this server, biggest first, its
/// pictures and files (`keep_file`) counted in.
pub(crate) fn kept() -> Vec<Kept> {
    fn size(dir: &Path) -> u64 {
        let Ok(entries) = fs::read_dir(dir) else { return 0 };
        entries
            .flatten()
            .filter_map(|entry| {
                let meta = entry.metadata().ok()?;
                Some(if meta.is_dir() { size(&entry.path()) } else { meta.len() })
            })
            .sum()
    }
    let Some(entries) = server_dir().and_then(|dir| fs::read_dir(dir).ok()) else { return Vec::new() };
    let mut kept: Vec<Kept> = entries
        .flatten()
        .filter_map(|entry| {
            let board = entry.file_name().to_str()?.parse().ok()?;
            Some(Kept { board, bytes: size(&entry.path()) })
        })
        .collect();
    kept.sort_by_key(|kept| Reverse(kept.bytes));
    kept
}

/// Where a picture or file seen on `board` is kept: `files/` in its
/// folder, by a hash of its address on the server.
fn file_path(board: Uuid, url: &str) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let name: String = Sha256::digest(url.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    Some(dir(board)?.join("files").join(name))
}

/// Keeps a picture or file the app fetched from `url` (a path on the
/// server) while `board` was open, to show offline (`kept_file`): its
/// type on the first line, then its bytes. Gone with the board's folder.
pub(crate) fn keep_file(board: Uuid, url: &str, content_type: &str, body: &[u8]) {
    let Some(path) = file_path(board, url) else { return };
    let mut kept = Vec::with_capacity(content_type.len() + 1 + body.len());
    kept.extend_from_slice(content_type.as_bytes());
    kept.push(b'\n');
    kept.extend_from_slice(body);
    if path.parent().is_some_and(|dir| fs::create_dir_all(dir).is_ok()) {
        let _ = fs::write(path, kept);
    }
}

/// What `keep_file` kept of `url`, as its type and bytes: from `board`'s
/// folder, or else any board's (a picture shown on two).
pub(crate) fn kept_file(board: Option<Uuid>, url: &str) -> Option<(String, Vec<u8>)> {
    let read = |board: Uuid| {
        let kept = fs::read(file_path(board, url)?).ok()?;
        let at = kept.iter().position(|byte| *byte == b'\n')?;
        Some((String::from_utf8_lossy(&kept[..at]).into_owned(), kept[at + 1..].to_vec()))
    };
    if let Some(found) = board.and_then(read) {
        return Some(found);
    }
    fs::read_dir(server_dir()?)
        .ok()?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<Uuid>().ok())
        .find_map(read)
}

/// One of this server's small lists (`dropped.json`, `unsent.json`,
/// `marks.json`); empty if there's none yet.
fn read_list<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    server_dir()
        .and_then(|dir| fs::read(dir.join(name)).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_list<T: serde::Serialize>(name: &str, list: &T) {
    let Some(dir) = server_dir() else { return };
    if fs::create_dir_all(&dir).is_ok()
        && let Ok(json) = serde_json::to_vec(list)
    {
        let _ = fs::write(dir.join(name), json);
    }
}

/// The boards taken off this device by hand.
pub(super) fn dropped() -> HashSet<Uuid> {
    read_list("dropped.json")
}

pub(super) fn save_dropped(dropped: &HashSet<Uuid>) {
    write_list("dropped.json", dropped);
}

/// The boards with changes kept here and not sent yet (`unsent`).
pub(super) fn unsent() -> HashSet<Uuid> {
    read_list("unsent.json")
}

pub(super) fn save_unsent(unsent: &HashSet<Uuid>) {
    write_list("unsent.json", unsent);
}

/// Where each board kept here stood when last pulled in the background
/// (`DeviceDocs::check_boards`).
pub(super) fn marks() -> HashMap<Uuid, BoardMark> {
    read_list("marks.json")
}

pub(super) fn save_marks(marks: &HashMap<Uuid, BoardMark>) {
    write_list("marks.json", marks);
}

/// Takes `board`'s folder off this device.
pub(super) fn remove(board: Uuid) {
    if let Some(dir) = dir(board) {
        let _ = fs::remove_dir_all(dir);
    }
}
