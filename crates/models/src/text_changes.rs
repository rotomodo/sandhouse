//! Changes to a text as an editor makes them, so a text being edited
//! crosses between the editor (CodeMirror, in JavaScript) and the app as
//! what changed, never whole: typing goes out as changes, and others'
//! edits come in as changes.
//!
//! Positions are UTF-16 units, as JavaScript counts them. A set of changes
//! is in order and doesn't overlap, each in the coordinates of the text
//! before any of them (CodeMirror's `iterChanges`).
//!
//! See `docs/guides/co-editing.md`.

use std::{borrow::Cow, fmt, ops::Range};

use loro::LoroText;
use serde::{Deserialize, Serialize};

/// One change: the UTF-16 units `.0..1` of the text replaced by `.2`. On
/// the wire, `[from, to, insert]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change(pub usize, pub usize, pub String);

/// Changes that don't fit the text they're for: out of order, past its
/// end, or splitting a character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadChange;

impl fmt::Display for BadChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the editor's changes don't fit the text")
    }
}

impl std::error::Error for BadChange {}

/// Text as editors keep it: `\n` line ends only.
pub fn normalize(text: &str) -> Cow<'_, str> {
    if text.contains('\r') { Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n")) } else { Cow::Borrowed(text) }
}

/// Where each of `units` (ascending UTF-16 positions) is in `text`, in
/// bytes; `None` if one is past the end or inside a character.
fn to_bytes(text: &str, units: impl IntoIterator<Item = usize>) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    let mut chars = text.char_indices();
    let (mut byte, mut unit) = (0, 0);
    for want in units {
        while unit < want {
            let (at, c) = chars.next()?;
            byte = at + c.len_utf8();
            unit += c.len_utf16();
        }
        if unit != want {
            return None;
        }
        out.push(byte);
    }
    Some(out)
}

/// UTF-16 position `unit` in `text` as a count of characters (Unicode
/// scalar values, as Loro counts a text's positions); `None` if it's past
/// the end or inside a character.
pub fn unit_to_char(text: &str, unit: usize) -> Option<usize> {
    let mut units = 0;
    for (count, c) in text.chars().enumerate() {
        if units >= unit {
            return (units == unit).then_some(count);
        }
        units += c.len_utf16();
    }
    (units == unit).then(|| text.chars().count())
}

/// Character position `at` in `text` (`unit_to_char`'s count) in UTF-16
/// units; `None` if it's past the end.
pub fn char_to_unit(text: &str, at: usize) -> Option<usize> {
    let mut chars = text.chars();
    let mut units = 0;
    for _ in 0..at {
        units += chars.next()?.len_utf16();
    }
    Some(units)
}

/// `changes`' ranges in `text`, in bytes, if they fit.
fn byte_ranges(text: &str, changes: &[Change]) -> Result<Vec<Range<usize>>, BadChange> {
    let mut last = 0;
    for Change(from, to, _) in changes {
        if from > to || *from < last {
            return Err(BadChange);
        }
        last = *to;
    }
    let ends = to_bytes(text, changes.iter().flat_map(|Change(from, to, _)| [*from, *to])).ok_or(BadChange)?;
    Ok(ends.chunks(2).map(|pair| pair[0]..pair[1]).collect())
}

/// Makes `changes` to `text`. Nothing changes if they don't fit.
pub fn apply(text: &mut String, changes: &[Change]) -> Result<(), BadChange> {
    let ranges = byte_ranges(text, changes)?;
    // From the end back, so the ranges before each still hold.
    for (range, Change(_, _, insert)) in ranges.into_iter().zip(changes).rev() {
        text.replace_range(range, insert);
    }
    Ok(())
}

/// Makes `changes` to a shared text, uncommitted. `text` is what it reads
/// now (`LoroText::to_string`), to check them against first.
pub fn apply_to(shared: &LoroText, text: &str, changes: &[Change]) -> Result<(), BadChange> {
    byte_ranges(text, changes)?;
    for Change(from, to, insert) in changes.iter().rev() {
        shared.splice_utf16(*from, to - from, insert).map_err(|_| BadChange)?;
    }
    Ok(())
}

/// What turns `old` into `new`, as byte ranges of `old` and what goes in
/// each: lines that are the same on both sides are kept, and within the
/// lines that differ only the characters that change. In order.
pub(crate) fn edits<'a>(old: &str, new: &'a str) -> Vec<(Range<usize>, &'a str)> {
    let mut out = Vec::new();
    for (old_range, new_range) in hunks(old, new) {
        let (was, now) = (&old[old_range.clone()], &new[new_range]);
        let (start, end) = trim_common(was, now);
        let range = old_range.start + start..old_range.end - end;
        let added = &now[start..now.len() - end];
        if !range.is_empty() || !added.is_empty() {
            out.push((range, added));
        }
    }
    out
}

/// What turns `old` into `new`, as changes for an editor showing `old`.
pub fn between(old: &str, new: &str) -> Vec<Change> {
    let edits = edits(old, new);
    let Some(units) = to_units(old, edits.iter().flat_map(|(range, _)| [range.start, range.end])) else {
        return Vec::new();
    };
    edits.iter().zip(units.chunks(2)).map(|((_, added), pair)| Change(pair[0], pair[1], (*added).to_owned())).collect()
}

/// Each of `bytes` (ascending, on character boundaries) as a UTF-16
/// position in `text`.
fn to_units(text: &str, bytes: impl IntoIterator<Item = usize>) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    let (mut at, mut unit) = (0, 0);
    for want in bytes {
        let part = text.get(at..want)?;
        unit += part.encode_utf16().count();
        at = want;
        out.push(unit);
    }
    Some(out)
}

/// Where `old` and `new` differ, as pairs of byte ranges: runs of lines
/// that don't match up (a longest common run of lines, as `merge_text`
/// finds them).
fn hunks(old: &str, new: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let found = crate::merge::matches(&a, &b);
    let offsets = |lines: &[&str]| -> Vec<usize> {
        let mut at = vec![0];
        for line in lines {
            at.push(at.last().copied().unwrap_or(0) + line.len());
        }
        at
    };
    let (in_a, in_b) = (offsets(&a), offsets(&b));
    let mut out = Vec::new();
    let (mut i0, mut j0) = (0, 0);
    let anchors =
        found.iter().enumerate().filter_map(|(i, j)| j.map(|j| (i, j))).chain(std::iter::once((a.len(), b.len())));
    for (i, j) in anchors {
        if i > i0 || j > j0 {
            out.push((in_a[i0]..in_a[i], in_b[j0]..in_b[j]));
        }
        (i0, j0) = (i + 1, j + 1);
    }
    out
}

/// How many bytes `a` and `b` share at the start and, after that, at the
/// end, at character boundaries.
fn trim_common(a: &str, b: &str) -> (usize, usize) {
    let start: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    let end: usize = a[start..]
        .chars()
        .rev()
        .zip(b[start..].chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum();
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(from: usize, to: usize, insert: &str) -> Change {
        Change(from, to, insert.to_owned())
    }

    #[test]
    fn changes_apply_in_utf16_units() {
        // "é" is one unit, "🌊" two.
        let mut text = "é🌊 sea\n".to_owned();
        apply(&mut text, &[change(0, 1, "e"), change(3, 4, "_"), change(7, 7, "s")]).unwrap();
        assert_eq!(text, "e🌊_seas\n");
    }

    #[test]
    fn positions_cross_between_units_and_characters() {
        // "🌊" is one character, two units.
        let text = "a🌊b";
        assert_eq!(unit_to_char(text, 0), Some(0));
        assert_eq!(unit_to_char(text, 1), Some(1));
        assert_eq!(unit_to_char(text, 2), None);
        assert_eq!(unit_to_char(text, 3), Some(2));
        assert_eq!(unit_to_char(text, 4), Some(3));
        assert_eq!(unit_to_char(text, 5), None);
        for (at, unit) in [(0, 0), (1, 1), (2, 3), (3, 4)] {
            assert_eq!(char_to_unit(text, at), Some(unit));
        }
        assert_eq!(char_to_unit(text, 4), None);
    }

    #[test]
    fn changes_that_dont_fit_change_nothing() {
        let mut text = "🌊ab".to_owned();
        for bad in [vec![change(1, 1, "x")], vec![change(0, 9, "")], vec![change(3, 4, ""), change(0, 1, "")]] {
            assert_eq!(apply(&mut text, &bad), Err(BadChange));
            assert_eq!(text, "🌊ab");
        }
    }

    #[test]
    fn between_is_the_smallest_change_and_applies_back() {
        let cases = [
            ("One\nTwo\nThree\n", "One\nTwo, too\nThree\n"),
            ("🌊 waves\nsand\n", "🌊🌊 waves\n"),
            ("", "new\n"),
            ("gone\n", ""),
            ("a\nb\nc\n", "c\nb\na\n"),
        ];
        for (old, new) in cases {
            let changes = between(old, new);
            let mut text = old.to_owned();
            apply(&mut text, &changes).unwrap();
            assert_eq!(text, new, "{old:?} -> {new:?}");
        }
        assert_eq!(between("One\nTwo\n", "One\nTwo!\n"), vec![change(7, 7, "!")]);
        assert!(between("same", "same").is_empty());
    }

    #[test]
    fn changes_go_into_a_shared_text() {
        let doc = loro::LoroDoc::new();
        let shared = doc.get_text("t");
        shared.insert(0, "🌊 one\n").unwrap();
        apply_to(&shared, &shared.to_string(), &[change(3, 6, "two"), change(7, 7, "three\n")]).unwrap();
        assert_eq!(shared.to_string(), "🌊 two\nthree\n");
        assert_eq!(apply_to(&shared, &shared.to_string(), &[change(1, 1, "x")]), Err(BadChange));
    }

    #[test]
    fn line_ends_become_newlines() {
        assert_eq!(normalize("a\r\nb\rc\n"), "a\nb\nc\n");
        assert!(matches!(normalize("plain\n"), Cow::Borrowed(_)));
    }
}
