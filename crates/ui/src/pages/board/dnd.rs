//! Dragging and dropping around the board: starting a drag, the places
//! that take a drop (`DropArea`), and where a dropped page or space lands.
//! Work items' own drops are in `work_items/`.
//!
//! A page (or folder) goes before, inside or after another's row in the
//! side panel, or last at the top of a space dropped on the space's row;
//! with the pages under it, never under itself. Its own space, or another
//! that keeps its pages as a tree as its own does (pages spaces and wikis),
//! where you may edit (`takes_page`): into another, it and what's under it
//! move there (`DeviceDocs::place`, then the server's
//! `actions::space_docs::place`), and the open page among them keeps an
//! address of the new space's kind (`moved_route`).

use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::ctx::{BoardCtx, Drag, DropTarget, Zone, use_board};
use crate::{Route, error_text};
use models::{order::insert_before, page::PageSummary, space::SpaceKind, sync::DocPlace};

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
/// inside it (last), or just after it, in `row`'s space: here at once, and
/// on the server with the next push.
pub(super) fn drop_page(ctx: BoardCtx, id: Uuid, row: Uuid, zone: Zone) {
    let pages = ctx.pages.peek().clone();
    if let Some(spot) = drop_spot(&pages, id, row, zone) {
        land_page(ctx, &pages, id, spot);
    }
}

/// Puts page (or folder) `id`, dropped on space `space`'s row, last at the
/// top of it, and opens the space's tree to show it there.
pub(super) fn drop_page_in_space(ctx: BoardCtx, id: Uuid, space: Uuid) {
    let pages = ctx.pages.peek().clone();
    ctx.set_expanded(space, true);
    land_page(ctx, &pages, id, (space, None, None));
}

/// Whether page `dragged` may be dropped in space `to`: its own, or
/// another that takes it (`crosses_to`), as the side panel has them.
pub(super) fn takes_page(ctx: BoardCtx, dragged: &PageSummary, to: Uuid) -> bool {
    if dragged.space_id == to {
        return true;
    }
    let (Some(from), Some(into)) = (ctx.space(dragged.space_id), ctx.space(to)) else {
        return false;
    };
    crosses_to(from.kind, into.kind, ctx.can_change_in(to, false))
}

/// Whether a page (or folder) dragged from a space of kind `from` may go
/// in another of kind `to`, where you `may_edit` (it's dragged, so you may
/// in its own): both keep their pages as a tree (pages spaces and wikis,
/// `SpaceKind::has_page_tree`), so it and the pages under it fit there as
/// they are.
fn crosses_to(from: SpaceKind, to: SpaceKind, may_edit: bool) -> bool {
    may_edit && from.has_page_tree() && to.has_page_tree()
}

/// Where a dropped page goes: its space, the page it'll be in, and the
/// page it'll be just before (`None`s for the top, and last).
type Spot = (Uuid, Option<Uuid>, Option<Uuid>);

/// Moves page `id` to `spot`, unless it's there already; into another
/// space with what's under it.
fn land_page(ctx: BoardCtx, pages: &[PageSummary], id: Uuid, spot: Spot) {
    let Some(from) = pages.iter().find(|page| page.id == id).map(|page| page.space_id) else {
        return;
    };
    if moved_page(pages, id, spot) == pages {
        return;
    }
    let (space, parent, before) = spot;
    let space = (space != from).then_some(space);
    ctx.docs.place(ctx.id(), id, DocPlace { space, parent, before });
    let Some(wiki) = space.and_then(|space| ctx.space(space)).map(|space| space.kind.reads_as_wiki()) else {
        return;
    };
    if let Some(route) = moved_route(&router().current::<Route>(), pages, id, wiki) {
        navigator().replace(route);
    }
}

/// The address to show the open page at (`route`), if it's page `id` or one
/// under it, now they're in a space that reads as a wiki (`wiki`), or one
/// that doesn't, and its address was of the other: a wiki's pages open at
/// the wiki's (`WikiReader`), others in the editor (`PageView`).
fn moved_route(route: &Route, pages: &[PageSummary], id: Uuid, wiki: bool) -> Option<Route> {
    let (board, open) = match *route {
        Route::PageView { id: board, page } if wiki => (board, page),
        Route::WikiReader { id: board, page } if !wiki => (board, page),
        _ => return None,
    };
    if open != id && !is_ancestor(pages, id, open) {
        return None;
    }
    Some(if wiki { Route::WikiReader { id: board, page: open } } else { Route::PageView { id: board, page: open } })
}

/// Where page `id`, dropped on `zone` of page `row`, goes (`Spot`): `row`'s
/// space, beside it or in it.
fn drop_spot(pages: &[PageSummary], id: Uuid, row: Uuid, zone: Zone) -> Option<Spot> {
    let target = pages.iter().find(|page| page.id == row)?;
    let space = target.space_id;
    Some(match zone {
        Zone::Before => (space, target.parent_id, Some(row)),
        Zone::Inside => (space, Some(row), None),
        Zone::After => {
            let mut siblings = pages
                .iter()
                .filter(|page| page.space_id == space && page.parent_id == target.parent_id && page.id != id);
            let next = siblings.by_ref().find(|page| page.id == row).and(siblings.next()).map(|page| page.id);
            (space, target.parent_id, next)
        }
    })
}

/// The pages with `id` moved to `spot`, the way the server will put them
/// (what's under it, if it changes space, not shown going along).
fn moved_page(pages: &[PageSummary], id: Uuid, (space, parent, before): Spot) -> Vec<PageSummary> {
    let mut pages = pages.to_vec();
    let Some(at) = pages.iter().position(|page| page.id == id) else {
        return pages;
    };
    let mut page = pages.remove(at);
    page.space_id = space;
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
        let here = Uuid::nil();
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(1)), page(4, None)];
        assert_eq!(drop_spot(&pages, id(4), id(2), Zone::Before), Some((here, Some(id(1)), Some(id(2)))));
        assert_eq!(drop_spot(&pages, id(4), id(2), Zone::After), Some((here, Some(id(1)), Some(id(3)))));
        assert_eq!(drop_spot(&pages, id(4), id(3), Zone::After), Some((here, Some(id(1)), None)));
        assert_eq!(drop_spot(&pages, id(4), id(2), Zone::Inside), Some((here, Some(id(2)), None)));
        // Dragging 1 below 4 at the top: nothing after 4 but 1 itself.
        assert_eq!(drop_spot(&pages, id(1), id(4), Zone::After), Some((here, None, None)));
        assert_eq!(drop_spot(&pages, id(4), id(9), Zone::Before), None);
    }

    #[test]
    fn pages_dropped_on_another_spaces_rows_go_there() {
        let id = Uuid::from_u128;
        let there = Uuid::from_u128(77);
        let mut pages = vec![page(1, None), page(2, Some(1)), page(5, None), page(6, None)];
        pages[2].space_id = there;
        pages[3].space_id = there;
        // After 5, before 6 there: siblings counted in its space, not 1's.
        assert_eq!(drop_spot(&pages, id(1), id(5), Zone::After), Some((there, None, Some(id(6)))));
        assert_eq!(drop_spot(&pages, id(1), id(6), Zone::After), Some((there, None, None)));
        assert_eq!(drop_spot(&pages, id(2), id(5), Zone::Inside), Some((there, Some(id(5)), None)));
        // Last at the top of another space, where it would sit last at the
        // top of its own: still a move.
        let moved = moved_page(&pages, id(1), (there, None, None));
        assert_ne!(moved, pages);
        assert_eq!(moved.last().map(|page| (page.id, page.space_id)), Some((id(1), there)));
    }

    #[test]
    fn pages_cross_only_between_spaces_with_page_trees() {
        use SpaceKind::*;
        for from in SpaceKind::ALL {
            for to in SpaceKind::ALL {
                let both = matches!(from, Pages | Wiki) && matches!(to, Pages | Wiki);
                assert_eq!(crosses_to(from, to, true), both, "{from:?} to {to:?}");
                assert!(!crosses_to(from, to, false), "not where you can't edit: {from:?} to {to:?}");
            }
        }
    }

    #[test]
    fn the_open_page_keeps_an_address_of_its_new_spaces_kind() {
        let id = Uuid::from_u128;
        let board = Uuid::from_u128(99);
        let pages = [page(1, None), page(2, Some(1)), page(3, None)];
        let editor = |page| Route::PageView { id: board, page: id(page) };
        let reader = |page| Route::WikiReader { id: board, page: id(page) };
        // Into a wiki: it, or one under it, opens at the wiki's address.
        assert_eq!(moved_route(&editor(1), &pages, id(1), true), Some(reader(1)));
        assert_eq!(moved_route(&editor(2), &pages, id(1), true), Some(reader(2)));
        // Out of one: in the editor.
        assert_eq!(moved_route(&reader(2), &pages, id(1), false), Some(editor(2)));
        // Already right, or another page open: left be.
        assert_eq!(moved_route(&reader(1), &pages, id(1), true), None);
        assert_eq!(moved_route(&editor(1), &pages, id(1), false), None);
        assert_eq!(moved_route(&editor(3), &pages, id(1), true), None);
        assert_eq!(moved_route(&Route::BoardPage { id: board }, &pages, id(1), true), None);
    }

    #[test]
    fn moved_pages_land_where_dropped() {
        let id = Uuid::from_u128;
        let here = Uuid::nil();
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(1)), page(4, None)];
        let moved = moved_page(&pages, id(4), (here, Some(id(1)), Some(id(3))));
        assert_eq!(order(&moved), [(1, None), (2, Some(1)), (4, Some(1)), (3, Some(1))]);
        let moved = moved_page(&pages, id(2), (here, None, None));
        assert_eq!(order(&moved), [(1, None), (3, Some(1)), (4, None), (2, None)]);
        // Back where it was: no change.
        assert_eq!(moved_page(&pages, id(2), (here, Some(id(1)), Some(id(3)))), pages.to_vec());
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
