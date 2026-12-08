//! Moves (within a space, or into another with what's under it) and the
//! trash made on this device that the server hasn't taken yet: kept like
//! unsent edits (on disk in the apps), shown in the lists at once and
//! again over every pull until they're taken, and sent with the next push
//! (`models::sync::PushDoc`). One the server turns down is dropped, and
//! its next list shows where the document really is.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use models::{
    space_doc,
    sync::{DocMeta, DocPlace},
};

/// What's to be sent of one document besides its edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Pending {
    /// Moved there.
    pub place: Option<DocPlace>,
    /// Into the trash or out of it.
    pub bin: Option<Bin>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Bin {
    /// Put in the trash then.
    Trashed(DateTime<Utc>),
    Restored,
}

impl Pending {
    pub fn is_empty(&self) -> bool {
        self.place.is_none() && self.bin.is_none()
    }

    /// What the push says of the trash: into it, or out of it.
    pub fn trash(&self) -> Option<bool> {
        self.bin.map(|bin| matches!(bin, Bin::Trashed(_)))
    }

    /// Forgets what of it went in `sent`, which the server has answered;
    /// what changed here since stays.
    pub fn settle(&mut self, sent: &Pending) {
        if sent.place.is_some() && self.place == sent.place {
            self.place = None;
        }
        if sent.bin.is_some() && self.bin == sent.bin {
            self.bin = None;
        }
    }

    /// Shows it in `metas`, the lists' entries.
    pub fn show(&self, metas: &mut [DocMeta], id: Uuid) {
        if let Some(Bin::Restored) = self.bin {
            restore(metas, id);
        }
        if let Some(place) = self.place {
            move_to(metas, id, place);
        }
        if let Some(Bin::Trashed(at)) = self.bin {
            trash(metas, id, at);
        }
    }
}

/// Document `id` and those under it, as far as `with` goes.
fn tree(metas: &[DocMeta], id: Uuid, with: impl Fn(&DocMeta) -> bool) -> Vec<Uuid> {
    let mut found = vec![id];
    let mut at = 0;
    while at < found.len() {
        let parent = found[at];
        found.extend(metas.iter().filter(|meta| meta.parent == Some(parent) && with(meta)).map(|meta| meta.id));
        at += 1;
    }
    found
}

/// Document `id` into `place.space` if that's another, with what's under
/// it, under `place.parent` there, just before `place.before` (or last),
/// as the server puts it (`db::space_docs::place`).
fn move_to(metas: &mut [DocMeta], id: Uuid, place: DocPlace) {
    let Some(from) = metas.iter().find(|meta| meta.id == id).map(|meta| meta.space) else { return };
    let space = place.space.unwrap_or(from);
    if space != from {
        let going = tree(metas, id, |_| true);
        for meta in metas.iter_mut().filter(|meta| going.contains(&meta.id)) {
            meta.space = space;
        }
    }
    let mut siblings: Vec<Uuid> = {
        let mut there: Vec<&DocMeta> =
            metas.iter().filter(|meta| meta.space == space && meta.parent == place.parent && meta.id != id).collect();
        there.sort_by_key(|meta| meta.position);
        there.into_iter().map(|meta| meta.id).collect()
    };
    let at = place.before.and_then(|before| siblings.iter().position(|sibling| *sibling == before));
    siblings.insert(at.unwrap_or(siblings.len()), id);
    for meta in metas.iter_mut() {
        if meta.id == id {
            meta.parent = place.parent;
        }
        if let Some(position) = siblings.iter().position(|sibling| *sibling == meta.id) {
            meta.position = i32::try_from(position).unwrap_or(i32::MAX);
        }
    }
}

/// Document `id` in the trash since `at`, with what's under it and out of
/// the trash (`db::space_docs::trash`).
fn trash(metas: &mut [DocMeta], id: Uuid, at: DateTime<Utc>) {
    if metas.iter().any(|meta| meta.id == id && meta.trashed_at.is_some()) {
        return;
    }
    let going = tree(metas, id, |meta| meta.trashed_at.is_none());
    for meta in metas.iter_mut().filter(|meta| going.contains(&meta.id)) {
        meta.trashed_at = Some(at);
        meta.trashed_by = None;
    }
}

/// Document `id` out of the trash, with what went in with it; at the top
/// of its space if what it was in is still there, unless it's bound to it
/// (`db::space_docs::restore`).
fn restore(metas: &mut [DocMeta], id: Uuid) {
    let Some(at) = metas.iter().find(|meta| meta.id == id).and_then(|meta| meta.trashed_at) else { return };
    let coming = tree(metas, id, |meta| meta.trashed_at == Some(at));
    let parent_trashed = {
        let parent = metas.iter().find(|meta| meta.id == id).and_then(|meta| meta.parent);
        parent.is_some_and(|parent| metas.iter().any(|meta| meta.id == parent && meta.trashed_at.is_some()))
    };
    for meta in metas.iter_mut().filter(|meta| coming.contains(&meta.id)) {
        meta.trashed_at = None;
        meta.trashed_by = None;
        let bound = space_doc::kind(&meta.kind).is_some_and(|kind| kind.parent().is_some());
        if meta.id == id && parent_trashed && !bound {
            meta.parent = None;
        }
    }
}
