//! Dragging and dropping around the board: starting a drag, the places
//! that take a drop (`DropArea`), and where a dropped page or space lands.
//! Work items' own drops are in `work_items/`.

use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::ctx::{BoardCtx, Drag, DropTarget, Zone, use_board};
use crate::error_text;
use models::{order::insert_before, page::PageSummary};

/// Starts dragging `what`. Browsers want some data on a drag before they'll
/// start it (Firefox), and "move" says it's not a copy.
pub(super) fn start_drag(ctx: BoardCtx, event: &DragEvent, what: Drag, label: &str) {
    let transfer = event.data_transfer();
    let _ = transfer.set_data("text/plain", label);
    transfer.set_effect_allowed("move");
    let mut drag = ctx.drag;
    drag.set(Some(what));
}

/// Says a drop is welcome here (both `dragenter` and `dragover` have to)
/// and where it would land, and keeps the frame from saying otherwise.
pub(super) fn welcome_drop(ctx: BoardCtx, event: &DragEvent, at: DropTarget) {
    event.prevent_default();
    event.stop_propagation();
    ctx.aim(Some(at));
}

/// What a `DropArea` takes, checked as the drag comes over it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Takes {
    /// Whatever's dragged over it: it's only there while something it
    /// takes is being dragged.
    Anything,
    /// Anything dragged from the board (not a file from outside).
    Dragged,
    /// A work item (`dragging_item`).
    Item,
}

/// Somewhere a drag can land, aiming at `target`: says a drop is welcome
/// (`welcome_drop`) on both `dragenter` and `dragover`, when it `takes`
/// what's dragged.
#[component]
pub(super) fn DropArea(
    class: &'static str,
    target: DropTarget,
    #[props(default = Takes::Anything)] takes: Takes,
    ondrop: Option<EventHandler<DragEvent>>,
    children: Element,
) -> Element {
    let ctx = use_board();
    let welcome = move |event: DragEvent| {
        let taken = match takes {
            Takes::Anything => true,
            Takes::Dragged => ctx.drag.peek().is_some(),
            Takes::Item => dragging_item(ctx),
        };
        if taken {
            welcome_drop(ctx, &event, target);
        }
    };
    match ondrop {
        Some(ondrop) => rsx! {
            div { class, ondragenter: welcome, ondragover: welcome, ondrop, {children} }
        },
        None => rsx! {
            div { class, ondragenter: welcome, ondragover: welcome, {children} }
        },
    }
}

/// Whether a work item is being dragged (not a page, or a file from
/// outside), and so whether the list and kanban take a drop.
pub(super) fn dragging_item(board: BoardCtx) -> bool {
    matches!(*board.drag.peek(), Some(Drag::Item { .. }))
}

/// The space after `id` in the side panel, if any.
pub(super) fn next_space(ctx: BoardCtx, id: Uuid) -> Option<Uuid> {
    let nav = ctx.nav.peek();
    let at = nav.spaces.iter().position(|space| space.id == id)?;
    nav.spaces.get(at + 1).map(|space| space.id)
}

/// Lets go of a dragged space where it would land: shown there at once,
/// put back if the move fails.
pub(super) fn drop_space(ctx: BoardCtx, event: &DragEvent, mut error: Signal<Option<String>>) {
    event.prevent_default();
    event.stop_propagation();
    let (dragged, at) = (*ctx.drag.peek(), *ctx.target.peek());
    ctx.end_drag();
    let (Some(Drag::Space(id)), Some(DropTarget::Space { before })) = (dragged, at) else {
        return;
    };
    if before == Some(id) {
        return;
    }
    let mut nav = ctx.nav;
    let mut spaces = nav.peek().spaces.clone();
    let Some(from) = spaces.iter().position(|space| space.id == id) else {
        return;
    };
    let space = spaces.remove(from);
    insert_before(&mut spaces, space, |other| Some(other.id) == before);
    if spaces == nav.peek().spaces {
        return;
    }
    nav.write().spaces = spaces;
    error.set(None);
    let board = ctx.id();
    spawn_forever(async move {
        if let Err(err) = api::spaces::move_space(board, id, before).await {
            error.set(Some(format!("Couldn't move it: {}", error_text(&err))));
        }
        ctx.fetch_nav().await;
    });
}

/// Puts page (or folder) `id` where it was dropped: just before `row`,
/// inside it (last), or just after it: here at once, and on the server
/// with the next push.
pub(super) fn drop_page(ctx: BoardCtx, id: Uuid, row: Uuid, zone: Zone) {
    let before = ctx.pages.peek().clone();
    let Some((parent, next)) = drop_spot(&before, id, row, zone) else {
        return;
    };
    if moved_page(&before, id, parent, next) == before {
        return;
    }
    ctx.docs.place(ctx.id(), id, parent, next);
}

/// Where page `id`, dropped on `zone` of page `row`, goes: the page it'll
/// be in, and the page it'll be just before (`None` for last).
fn drop_spot(pages: &[PageSummary], id: Uuid, row: Uuid, zone: Zone) -> Option<(Option<Uuid>, Option<Uuid>)> {
    let target = pages.iter().find(|page| page.id == row)?;
    Some(match zone {
        Zone::Before => (target.parent_id, Some(row)),
        Zone::Inside => (Some(row), None),
        Zone::After => {
            let mut siblings = pages
                .iter()
                .filter(|page| page.space_id == target.space_id && page.parent_id == target.parent_id && page.id != id);
            let next = siblings.by_ref().find(|page| page.id == row).and(siblings.next()).map(|page| page.id);
            (target.parent_id, next)
        }
    })
}

/// The pages with `id` moved under `parent`, just before page `before` (or
/// last), the way the server will put them.
fn moved_page(pages: &[PageSummary], id: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> Vec<PageSummary> {
    let mut pages = pages.to_vec();
    let Some(at) = pages.iter().position(|page| page.id == id) else {
        return pages;
    };
    let mut page = pages.remove(at);
    page.parent_id = parent;
    insert_before(&mut pages, page, |other| Some(other.id) == before);
    pages
}

/// Whether `ancestor` is somewhere above `page` in the tree.
pub(super) fn is_ancestor(pages: &[PageSummary], ancestor: Uuid, page: Uuid) -> bool {
    let mut at = page;
    // Bounded, in case of a cycle (the schema doesn't rule one out).
    for _ in 0..pages.len() {
        let Some(parent) = pages.iter().find(|p| p.id == at).and_then(|p| p.parent_id) else {
            return false;
        };
        if parent == ancestor {
            return true;
        }
        at = parent;
    }
    false
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn page(id: u128, parent: Option<u128>) -> PageSummary {
        PageSummary {
            id: Uuid::from_u128(id),
            space_id: Uuid::nil(),
            parent_id: parent.map(Uuid::from_u128),
            title: String::new(),
            emoji: None,
            is_template: false,
            updated_at: Utc::now(),
            folder: false,
        }
    }

    #[test]
    fn ancestors_are_found_up_the_tree() {
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(2)), page(4, None)];
        let id = Uuid::from_u128;
        assert!(is_ancestor(&pages, id(1), id(3)));
        assert!(is_ancestor(&pages, id(2), id(3)));
        assert!(!is_ancestor(&pages, id(3), id(1)));
        assert!(!is_ancestor(&pages, id(4), id(3)));
        assert!(!is_ancestor(&pages, id(1), id(1)));
    }

    fn order(pages: &[PageSummary]) -> Vec<(u128, Option<u128>)> {
        pages.iter().map(|page| (page.id.as_u128(), page.parent_id.map(|id| id.as_u128()))).collect()
    }

    #[test]
    fn pages_drop_before_inside_or_after_a_row() {
        let id = Uuid::from_u128;
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(1)), page(4, None)];
        assert_eq!(drop_spot(&pages, id(4), id(2), Zone::Before), Some((Some(id(1)), Some(id(2)))));
        assert_eq!(drop_spot(&pages, id(4), id(2), Zone::After), Some((Some(id(1)), Some(id(3)))));
        assert_eq!(drop_spot(&pages, id(4), id(3), Zone::After), Some((Some(id(1)), None)));
        assert_eq!(drop_spot(&pages, id(4), id(2), Zone::Inside), Some((Some(id(2)), None)));
        // Dragging 1 below 4 at the top: nothing after 4 but 1 itself.
        assert_eq!(drop_spot(&pages, id(1), id(4), Zone::After), Some((None, None)));
        assert_eq!(drop_spot(&pages, id(4), id(9), Zone::Before), None);
    }

    #[test]
    fn moved_pages_land_where_dropped() {
        let id = Uuid::from_u128;
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(1)), page(4, None)];
        let moved = moved_page(&pages, id(4), Some(id(1)), Some(id(3)));
        assert_eq!(order(&moved), [(1, None), (2, Some(1)), (4, Some(1)), (3, Some(1))]);
        let moved = moved_page(&pages, id(2), None, None);
        assert_eq!(order(&moved), [(1, None), (3, Some(1)), (4, None), (2, None)]);
        // Back where it was: no change.
        assert_eq!(moved_page(&pages, id(2), Some(id(1)), Some(id(3))), pages.to_vec());
    }

    #[test]
    fn a_cycle_doesnt_hang() {
        let pages = [page(1, Some(2)), page(2, Some(1))];
        assert!(!is_ancestor(&pages, Uuid::from_u128(9), Uuid::from_u128(1)));
        let tree = super::super::ctx::PageTree::new(&pages);
        assert!(!tree.is_ancestor(Uuid::from_u128(9), Uuid::from_u128(1)));
    }

    #[test]
    fn the_page_tree_agrees_with_the_list() {
        let id = Uuid::from_u128;
        let pages = [page(1, None), page(3, Some(1)), page(2, Some(1)), page(4, Some(3)), page(5, None)];
        let tree = super::super::ctx::PageTree::new(&pages);
        let children = |parent| tree.children(id(parent)).map(|page| page.id.as_u128()).collect::<Vec<_>>();
        assert_eq!(children(1), [3, 2]);
        assert_eq!(children(3), [4]);
        assert!(children(5).is_empty());
        for a in 1..=5 {
            for b in 1..=5 {
                assert_eq!(tree.is_ancestor(id(a), id(b)), is_ancestor(&pages, id(a), id(b)), "{a} over {b}");
            }
        }
        assert_eq!(tree.get(id(4)).and_then(|page| page.parent_id), Some(id(3)));
    }
}
