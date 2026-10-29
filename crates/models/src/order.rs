//! Dragging things into place: work items within a state, pages among the
//! pages beside them. The server orders what's stored this way and the
//! browser what it shows, so the two agree without a refetch.

/// Puts `item` into `list` just before the first element `before` picks
/// out, or at the end if none does.
pub fn insert_before<T>(list: &mut Vec<T>, item: T, before: impl Fn(&T) -> bool) {
    match list.iter().position(before) {
        Some(at) => list.insert(at, item),
        None => list.push(item),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_before_its_neighbor_or_last() {
        let mut list = vec![1, 2, 3];
        insert_before(&mut list, 9, |n| *n == 2);
        assert_eq!(list, [1, 9, 2, 3]);
        insert_before(&mut list, 8, |_| false);
        assert_eq!(list, [1, 9, 2, 3, 8]);
        let mut empty = Vec::new();
        insert_before(&mut empty, 1, |n| *n == 5);
        assert_eq!(empty, [1]);
    }
}
