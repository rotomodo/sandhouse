//! The website's copy of what's unsent on a board, in the browser's
//! storage, so a tab closed before its push loses nothing: each document
//! with unsent changes, whole, and the moves and trash not sent yet
//! (`index::Index`, as the apps keep a board on disk). Only those, as
//! `localStorage` holds a few MB: each goes once it's sent, and what
//! doesn't fit isn't kept. Gone on sign-out (`wipe`).
//!
//! Each tab keeps its own, under `sandhouse.unsent.<user>.<board>.<tab>`,
//! and holds a Web Lock of that name from when it opens the board until
//! it closes, so no other tab writes or removes it. A key without its lock
//! was left by a closed tab: the next tab on that board to open it or pull
//! it takes that in (`take_in`), keeps it under its own key, sends it, and
//! only then removes the closed tab's key. Browsers without Web Locks take
//! in every other tab's key, which sends some edits twice, harmlessly.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{Board, DeviceDocs, index::Index};

const PREFIX: &str = "sandhouse.unsent.";

/// This tab (each is its own wasm instance).
static TAB: std::sync::LazyLock<Uuid> = std::sync::LazyLock::new(Uuid::new_v4);

/// Where tabs keep what's unsent on `board` for `user`: this tab's key is
/// this and its id.
fn board_prefix(user: Uuid, board: Uuid) -> String {
    format!("{PREFIX}{user}.{board}.")
}

fn key(user: Uuid, board: Uuid) -> String {
    format!("{}{}", board_prefix(user, board), *TAB)
}

/// Holds this tab's lock first if `hold` (once, when it opens the board),
/// then hands back every other key of the board whose lock isn't held,
/// with what's in it. Through `dioxus.recv()`, so nothing needs escaping.
const TAKE_IN_JS: &str = r#"
const [mine, prefix, hold] = await dioxus.recv();
if (hold) {
  try {
    await new Promise((held) => navigator.locks.request(mine, () => {
      held();
      return new Promise(() => {});
    }));
  } catch (_) {}
}
let locked = [];
try { locked = (await navigator.locks.query()).held.map((lock) => lock.name); } catch (_) {}
const left = [];
try {
  for (const key of Object.keys(localStorage)) {
    if (key.startsWith(prefix) && key !== mine && !locked.includes(key)) {
      left.push([key, localStorage.getItem(key)]);
    }
  }
} catch (_) {}
return left;
"#;

/// Writes this tab's key (or removes it, for `null`), and only if that
/// worked, removes the keys taken in.
const WRITE_JS: &str = r#"
const [mine, value, taken] = await dioxus.recv();
try {
  if (value === null) localStorage.removeItem(mine);
  else localStorage.setItem(mine, value);
  for (const key of taken) localStorage.removeItem(key);
} catch (_) {}
"#;

/// Takes in what tabs closed before their push left of `board`, to be sent
/// from here; with `hold`, first takes this tab's lock on its own key.
pub(super) async fn take_in(docs: DeviceDocs, user: Uuid, board: Uuid, hold: bool) {
    let eval = document::eval(TAKE_IN_JS);
    if eval.send((key(user, board), board_prefix(user, board), hold)).is_err() {
        return;
    }
    let left = eval.join::<Vec<(String, Option<String>)>>().await.unwrap_or_default();
    if left.is_empty() {
        return;
    }
    let mut taken = Vec::new();
    let index = docs.with(board, |into| {
        for (key, text) in left {
            if let Some(index) = text.and_then(|text| serde_json::from_str::<Index>(&text).ok()) {
                into.restore(index, |entry| entry.doc.as_ref().map(|doc| doc.0.clone()));
            }
            taken.push(key);
        }
        into.dirty = true;
        into.index_stale = false;
        into.index(false)
    });
    let Some(index) = index else { return };
    docs.changed();
    write(user, board, &index, &taken);
}

/// Keeps what's unsent on `board` under this tab's key, or with nothing
/// unsent, forgets it.
pub(super) fn save(user: Uuid, board: Uuid, into: &Board) {
    write(user, board, &into.index(false), &[]);
}

fn write(user: Uuid, board: Uuid, index: &Index, taken: &[String]) {
    let empty = index.held.is_empty() && index.pending.is_empty();
    let json = if empty { None } else { serde_json::to_string(index).ok() };
    let _ = document::eval(WRITE_JS).send((key(user, board), json, taken));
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
