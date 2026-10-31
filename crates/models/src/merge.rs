//! Merging two people's changes, both made from the same starting point:
//! to a list of things with ids, diagrams' shapes and arrows
//! (`DiagramDoc::merge`) and presentations' slides (`SlideDoc::merge`);
//! and to text, line by line, pages' bodies (`merge_text`).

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

/// What `merge_text` made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedText {
    pub text: String,
    /// Places where both changed the same lines differently. Both versions
    /// are kept there, theirs first, so nothing either wrote is lost; it's
    /// for the person to tidy.
    pub conflicts: usize,
}

/// `mine` and `theirs`, both edited from `base`, put together line by line
/// (a three-way merge, like git's): lines only one of us changed go that
/// way; where we both changed the same lines alike, it's taken once; where
/// we changed them differently, both are kept.
pub fn merge_text(base: &str, mine: &str, theirs: &str) -> MergedText {
    let whole = |text: &str| MergedText { text: text.to_owned(), conflicts: 0 };
    if mine == theirs || theirs == base {
        return whole(mine);
    }
    if mine == base {
        return whole(theirs);
    }
    // Split on '\n' alone, so joining again gives back exactly what was
    // there (trailing newline and '\r's included).
    let base: Vec<&str> = base.split('\n').collect();
    let mine: Vec<&str> = mine.split('\n').collect();
    let theirs: Vec<&str> = theirs.split('\n').collect();
    let in_mine = matches(&base, &mine);
    let in_theirs = matches(&base, &theirs);

    let mut out: Vec<&str> = Vec::new();
    let mut conflicts = 0;
    // Where the run since the last line we both kept starts, in each.
    let (mut b, mut m, mut t) = (0, 0, 0);
    // Lines both of us kept as they were anchor the merge: what's between
    // two of them is one stretch to settle. The end is the last anchor.
    let anchors = (0..base.len())
        .filter_map(|i| Some((i, in_mine[i]?, in_theirs[i]?)))
        .chain(std::iter::once((base.len(), mine.len(), theirs.len())));
    for (bi, mi, ti) in anchors {
        let (was, my, their) = (&base[b..bi], &mine[m..mi], &theirs[t..ti]);
        if my == was || my == their {
            out.extend_from_slice(their);
        } else if their == was {
            out.extend_from_slice(my);
        } else {
            out.extend_from_slice(their);
            out.extend_from_slice(my);
            conflicts += 1;
        }
        if bi < base.len() {
            out.push(base[bi]);
        }
        (b, m, t) = (bi + 1, mi + 1, ti + 1);
    }
    MergedText { text: out.join("\n"), conflicts }
}

/// For each line of `a`, the line of `b` it's matched with, if any: a
/// longest common subsequence once the shared start and end are set
/// aside. Past `MAX_CELLS` the middle is left unmatched, so a merge treats
/// it as one change rather than taking long.
pub(crate) fn matches(a: &[&str], b: &[&str]) -> Vec<Option<usize>> {
    const MAX_CELLS: usize = 1_000_000;
    let mut found = vec![None; a.len()];
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    for (i, slot) in found.iter_mut().enumerate().take(start) {
        *slot = Some(i);
    }
    for k in 0..end {
        found[a.len() - 1 - k] = Some(b.len() - 1 - k);
    }
    let (x, y) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    if x.is_empty() || y.is_empty() || x.len() * y.len() > MAX_CELLS {
        return found;
    }
    // lcs[i][j]: the longest common run of x[i..] and y[j..].
    let mut lcs = vec![vec![0u32; y.len() + 1]; x.len() + 1];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            lcs[i][j] = if x[i] == y[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i] == y[j] {
            found[start + i] = Some(start + j);
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(base: &str, mine: &str, theirs: &str) -> (String, usize) {
        let out = merge_text(base, mine, theirs);
        (out.text, out.conflicts)
    }

    #[test]
    fn one_side_changed_takes_that_side() {
        assert_eq!(merged("a\nb", "a\nb", "a\nB"), ("a\nB".into(), 0));
        assert_eq!(merged("a\nb", "A\nb", "a\nb"), ("A\nb".into(), 0));
    }

    #[test]
    fn changes_to_different_lines_both_land() {
        let base = "# Plan\n\nOne\n\nTwo\n\nThree";
        let mine = "# Plan\n\nOne, done\n\nTwo\n\nThree";
        let theirs = "# Plan\n\nOne\n\nTwo\n\nThree, later\n\nFour";
        assert_eq!(merged(base, mine, theirs), ("# Plan\n\nOne, done\n\nTwo\n\nThree, later\n\nFour".into(), 0));
    }

    #[test]
    fn both_adding_at_the_end_keeps_both() {
        let (text, conflicts) = merged("a", "a\n\nmine", "a\n\ntheirs");
        assert_eq!(text, "a\n\ntheirs\n\nmine");
        // The blank line both added is shared; only the new lines differ.
        assert_eq!(conflicts, 1);
    }

    #[test]
    fn the_same_change_on_both_sides_is_taken_once() {
        assert_eq!(merged("a\nb\nc", "a\nB\nc", "a\nB\nc"), ("a\nB\nc".into(), 0));
        assert_eq!(merged("a\nb\nc\nd", "a\nB\nc\nd", "a\nB\nc\nD"), ("a\nB\nc\nD".into(), 0));
    }

    #[test]
    fn the_same_line_changed_differently_keeps_both() {
        let (text, conflicts) = merged("a\nb\nc", "a\nmine\nc", "a\ntheirs\nc");
        assert_eq!(text, "a\ntheirs\nmine\nc");
        assert_eq!(conflicts, 1);
    }

    #[test]
    fn deleting_what_the_other_left_alone_deletes_it() {
        assert_eq!(merged("a\nb\nc\nd", "a\nc\nd", "a\nb\nc\nD"), ("a\nc\nD".into(), 0));
    }

    #[test]
    fn nothing_typed_on_either_side_is_ever_dropped() {
        let base = "intro\n\nmiddle\n\nend";
        let mine = "intro, by me\n\nmiddle\n\nnew part\n\nend";
        let theirs = "intro, by them\n\nmiddle changed\n\nend";
        let text = merge_text(base, mine, theirs).text;
        for part in ["intro, by me", "intro, by them", "middle changed", "new part", "end"] {
            assert!(text.contains(part), "{part:?} missing from {text:?}");
        }
    }

    #[test]
    fn line_endings_and_empty_texts_come_back_as_they_were() {
        assert_eq!(merged("a\r\nb\n", "a\r\nb\nc\n", "a\r\nb\n"), ("a\r\nb\nc\n".into(), 0));
        assert_eq!(merged("", "mine", ""), ("mine".into(), 0));
        assert_eq!(merged("", "", "theirs"), ("theirs".into(), 0));
    }

    #[test]
    fn deleting_beside_what_they_added_keeps_theirs() {
        // Like git, changes that touch are one conflict: their lines stay
        // rather than going with mine.
        let (text, conflicts) = merged("x", "", "x\ny");
        assert!(text.starts_with("x\ny"), "{text:?}");
        assert_eq!(conflicts, 1);
    }
}
