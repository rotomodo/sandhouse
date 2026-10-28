//! Merging two people's changes to a list of things with ids, both made
//! from the same starting point: diagrams' shapes and arrows
//! (`DiagramDoc::merge`), presentations' slides (`SlideDoc::merge`).

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

/// `theirs` as they have it, but with what I touched since `base` (added,
/// changed or removed, by id) my way. The order is theirs, with what only I
/// have slotted in after what it followed in mine.
pub(crate) fn merge_list<T: Clone + PartialEq>(base: &[T], mine: &[T], theirs: &[T], id: impl Fn(&T) -> Uuid) -> Vec<T> {
    let base_by: HashMap<Uuid, &T> = base.iter().map(|item| (id(item), item)).collect();
    let mine_by: HashMap<Uuid, &T> = mine.iter().map(|item| (id(item), item)).collect();
    // What I touched: added or changed (mine differs from base), or
    // removed (in base, not in mine).
    let touched = |key: Uuid| -> bool {
        match (base_by.get(&key), mine_by.get(&key)) {
            (Some(was), Some(now)) => was != now,
            (None, Some(_)) | (Some(_), None) => true,
            (None, None) => false,
        }
    };
    let mut out: Vec<T> = Vec::new();
    let mut placed: HashSet<Uuid> = HashSet::new();
    for item in theirs {
        let key = id(item);
        let kept = if touched(key) { mine_by.get(&key).map(|mine| (*mine).clone()) } else { Some(item.clone()) };
        if let Some(kept) = kept {
            out.push(kept);
            placed.insert(key);
        }
    }
    // What I have that they don't: mine where I touched it (they removed
    // what I changed, or I added it); otherwise they removed it, and it
    // stays removed.
    let mut after: Option<Uuid> = None;
    for item in mine {
        let key = id(item);
        if !placed.contains(&key) && touched(key) {
            let at = after.and_then(|prev| out.iter().position(|other| id(other) == prev)).map_or(out.len(), |i| i + 1);
            let at = if after.is_none() { 0 } else { at };
            out.insert(at, item.clone());
            placed.insert(key);
        }
        if placed.contains(&key) {
            after = Some(key);
        }
    }
    out
}
