//! What's kept of a board between visits, in one format for both: the
//! apps keep all of it on disk (`disk`, each document's bytes in a file
//! of its own), the website only what's unsent, bytes and all, in the
//! browser's storage (`browser`).

use std::collections::{HashMap, hash_map};

use loro::{ExportMode, VersionVector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use models::{
    collab::Bytes,
    space_doc,
    sync::{DocMeta, NewDoc},
};

use super::{Board, Held, Pending};

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Index {
    /// List entries: every document's in the apps; on the website, those
    /// made here (the server doesn't list them yet).
    pub metas: Vec<DocMeta>,
    pub held: Vec<Entry>,
    /// Moves and the trash not sent yet (`Board::pending`).
    #[serde(default)]
    pub pending: HashMap<Uuid, Pending>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Entry {
    pub id: Uuid,
    kind: String,
    head: Option<i64>,
    /// What the server has of it (`Held::server`), encoded. Missing from
    /// copies kept before it: then everything goes again, which changes
    /// nothing the server has.
    #[serde(default)]
    server: Bytes,
    new: Option<NewDoc>,
    /// The document as a Loro snapshot, on the website (the apps keep it
    /// in a file of its own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<Bytes>,
}

impl Board {
    /// What's kept of it: with `everything` (the apps), every document,
    /// their bytes left out; else (the website) only what's unsent, bytes
    /// and all.
    pub(super) fn index(&self, everything: bool) -> Index {
        let held = self
            .held
            .iter()
            .filter(|(_, held)| everything || held.unsent())
            .filter_map(|(id, held)| {
                let doc = match everything {
                    true => None,
                    false => Some(Bytes(held.doc.export(ExportMode::Snapshot).ok()?)),
                };
                Some(Entry {
                    id: *id,
                    kind: held.kind.name().to_owned(),
                    head: held.head,
                    server: Bytes(held.server.encode()),
                    new: held.new.clone(),
                    doc,
                })
            })
            .collect();
        let metas = self
            .metas
            .iter()
            .filter(|meta| everything || self.held.get(&meta.id).is_some_and(|held| held.new.is_some()))
            .cloned()
            .collect();
        Index { metas, held, pending: self.pending.clone() }
    }

    /// Takes in what was kept, each document's bytes from `bytes`. A
    /// document here already takes them in (which changes nothing it had);
    /// a list entry, move or trash is taken only if there's none here for
    /// that document.
    pub(super) fn restore(&mut self, index: Index, bytes: impl Fn(&Entry) -> Option<Vec<u8>>) {
        for meta in index.metas {
            if !self.metas.iter().any(|there| there.id == meta.id) {
                self.metas.push(meta);
            }
        }
        for entry in index.held {
            let (Some(kind), Some(bytes)) = (space_doc::kind(&entry.kind), bytes(&entry)) else { continue };
            match self.held.get_mut(&entry.id) {
                Some(held) => {
                    if held.doc.import(&bytes).is_ok() {
                        held.reread();
                        self.after_change(entry.id);
                    }
                }
                None => {
                    let Ok(doc) = space_doc::load(&bytes) else { continue };
                    let server = VersionVector::decode(&entry.server.0).unwrap_or_default();
                    let mut held = Held { doc, kind, head: entry.head, server, new: entry.new, value: Value::Null };
                    held.reread();
                    self.held.insert(entry.id, held);
                }
            }
        }
        for (id, pending) in index.pending {
            if let hash_map::Entry::Vacant(here) = self.pending.entry(id) {
                here.insert(pending);
                pending.show(&mut self.metas, id);
            }
        }
    }
}
