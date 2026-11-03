//! What the list and the kanban share: an item's row or card
//! (`ItemTile`), dragging and dropping one, a group's + and its quick add.

use chrono::NaiveDate;
use dioxus::prelude::*;

use super::{
    super::{
        ctx::{BoardCtx, Drag, DropTarget},
        dnd::{DropArea, start_drag, welcome_drop},
        use_board,
    },
    fields::{AssigneeSelect, CycleSelect, DuePill, PrioritySelect, StateIcon, StateSelect, is_overdue},
    use_items,
};
use models::{
    user::PublicUser,
    work_item::{WorkItem, WorkItemChange, WorkItemInput, WorkItemState},
};
use crate::{
    Route,
    components::{
        ErrorLine,
        icon::{self, Icon},
    },
};

/// Lets go of a dragged item where it would land (`BoardCtx::target`).
pub(super) fn drop_item(board: BoardCtx, event: &DragEvent) {
    event.prevent_default();
    event.stop_propagation();
    let (dragged, at) = (*board.drag.peek(), *board.target.peek());
    board.end_drag();
    if let (Some(Drag::Item { number, view }), Some(DropTarget::Item { state, before })) = (dragged, at) {
        view.place(number, state, before);
    }
}

/// Where a dragged item would go, if it's into `state`'s.
pub(super) fn aimed_at(board: BoardCtx, state: WorkItemState) -> Option<Option<i32>> {
    match *board.target.read() {
        Some(DropTarget::Item { state: aimed, before }) if aimed == state => Some(before),
        _ => None,
    }
}

/// The number of the item after each one in its state's, for dropping just
/// after it.
pub(super) fn with_next(items: Vec<WorkItem>) -> Vec<(WorkItem, Option<i32>)> {
    let nexts: Vec<Option<i32>> = items.iter().skip(1).map(|item| Some(item.number)).chain([None]).collect();
    items.into_iter().zip(nexts).collect()
}

/// What makes a row or card a drag handle and a drop target. While another
/// item is dragged, its top and bottom halves (laid over it, reaching into
/// the gaps around it) say it would go just before or just after this one.
/// The item being dragged takes it back where it was.
#[component]
fn DropHalves(number: i32, state: WorkItemState, next: Option<i32>) -> Element {
    let board = use_board();
    let item_drag = match *board.drag.read() {
        Some(Drag::Item { number: dragged, .. }) => Some(dragged),
        _ => None,
    };
    // Not over the item being dragged: changing what's under the pointer
    // as a drag starts can cancel it. It catches its own (`DragSource`).
    if item_drag.is_none_or(|dragged| dragged == number) {
        return rsx! {};
    }
    rsx! {
        for (half, before) in [("wi-drop-half wi-drop-top", Some(number)), ("wi-drop-half wi-drop-bottom", next)] {
            DropArea { key: "{half}", class: half, target: DropTarget::Item { state, before } }
        }
    }
}

/// The line showing where a dragged item would land: just before the row
/// or card it's in, or (`end`) after the last of a group or column.
#[component]
pub(super) fn DropLine(#[props(default)] end: bool) -> Element {
    rsx! {
        span { class: if end { "wi-drop-line wi-drop-line-end" } else { "wi-drop-line" }, "aria-hidden": "true" }
    }
}

/// An item as a row of the list or (`card`) a card of the kanban: a drag
/// handle, its number and title, its pills, and where a dragged item would
/// land around it. Its priority is icon only on a card.
#[component]
pub(super) fn ItemTile(item: WorkItem, next: Option<i32>, today: NaiveDate, card: bool) -> Element {
    let ctx = use_items();
    let board = use_board();
    let id = ctx.board;
    let number = item.number;
    let state = item.state;
    let members = board.board.read().members.clone();
    let overdue = is_overdue(item.due_on, item.state, today);
    let lifted = matches!(*board.drag.read(), Some(Drag::Item { number: dragged, .. }) if dragged == number);
    let cycles = ctx.cycles.read().clone();
    let lined = !lifted && aimed_at(board, state) == Some(Some(number));

    let class = match (card, lifted) {
        (false, false) => "wi-row",
        (false, true) => "wi-row wi-row-lifted",
        (true, false) => "wi-card",
        (true, true) => "wi-card wi-card-lifted",
    };
    let draggable = if ctx.can_edit { "true" } else { "false" };
    let ondragstart = move |event: DragEvent| {
        if ctx.can_edit {
            start_drag(board, &event, Drag::Item { number, view: ctx }, &format!("#{number}"));
        }
    };
    let ondragend = move |_: DragEvent| board.end_drag();
    // The row or card being dragged, over itself: stays put.
    let stay = move |event: DragEvent| {
        if lifted {
            welcome_drop(board, &event, DropTarget::Item { state, before: Some(number) });
        }
    };
    let inside = rsx! {
        if lined {
            DropLine {}
        }
        span { class: "wi-id", "#{number}" }
        // Not draggable itself, so dragging it drags the row or card.
        Link {
            class: if card { "wi-card-title wi-stretch" } else { "wi-row-title wi-stretch" },
            to: Route::WorkItemPage { id, number },
            draggable: "false",
            "{item.title}"
        }
        // Viewers see the pills, but can't open them.
        div { class: "wi-props", "inert": if !ctx.can_edit { "true" },
            StateSelect { value: item.state, number, onchange: move |to| ctx.move_to(number, to) }
            PrioritySelect { value: item.priority, number, compact: card,
                onchange: move |to| ctx.edit(number, WorkItemChange::Priority(to), None),
            }
            if let Some(due) = item.due_on {
                DuePill { due, overdue, today }
            }
            if item.subitems.total > 0 {
                SubItemsPill { done: item.subitems.done, total: item.subitems.total }
            }
            if !cycles.is_empty() {
                CycleSelect { value: item.cycle_id, cycles, number, compact: item.cycle_id.is_none(),
                    onchange: move |to| ctx.edit(number, WorkItemChange::Cycle(to), None),
                }
            }
            AssigneeSelect { value: item.assignee.clone(), members, number, compact: true,
                onchange: move |to: Option<PublicUser>| ctx.edit(number, WorkItemChange::Assignee(to.as_ref().map(|user| user.id)), to),
            }
        }
        DropHalves { number, state, next }
    };

    if card {
        rsx! {
            article { class, draggable, ondragstart, ondragend, ondragenter: stay, ondragover: stay, {inside} }
        }
    } else {
        rsx! {
            div { class, draggable, ondragstart, ondragend, ondragenter: stay, ondragover: stay, {inside} }
        }
    }
}

/// How far along an item's sub-items are: "2/5", green once they're all
/// done.
#[component]
fn SubItemsPill(done: i32, total: i32) -> Element {
    rsx! {
        span {
            class: if done == total { "wi-pill wi-pill-subs wi-pill-subs-done" } else { "wi-pill wi-pill-subs" },
            title: "{done} of {total} sub-items done",
            Icon { paths: icon::CHECK, size: 14 }
            span { class: "wi-pill-text", "{done}/{total}" }
        }
    }
}

/// The + on a group's or column's head, opening its quick add.
#[component]
pub(super) fn AddHere(state: WorkItemState, class: &'static str) -> Element {
    let ctx = use_items();
    let label = state.label();
    rsx! {
        button {
            class,
            r#type: "button",
            title: "Add to {label}",
            "aria-label": "Add a work item to {label}",
            onclick: move |_| ctx.open_add(state),
            Icon { paths: icon::PLUS, size: 14 }
        }
    }
}

/// A title box at the top of a group or column: Enter adds the item there
/// and leaves the box open for the next; Esc (or leaving it empty) closes it.
#[component]
pub(super) fn QuickAdd(state: WorkItemState) -> Element {
    let ctx = use_items();
    let mut adding = ctx.adding;
    let mut draft = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let label = format!("New work item in {}", state.label());

    let add = move |event: FormEvent| {
        event.prevent_default();
        // Not disabled while busy: that would take the focus away.
        if busy() {
            return;
        }
        let title = draft.read().clone();
        busy.set(true);
        spawn(async move {
            match ctx.create(title, state).await {
                Ok(()) => {
                    draft.set(String::new());
                    error.set(None);
                }
                Err(err) => error.set(Some(err)),
            }
            busy.set(false);
        });
    };

    rsx! {
        form { class: "wi-quick", onsubmit: add,
            StateIcon { state }
            input {
                class: "wi-quick-input",
                r#type: "text",
                value: "{draft}",
                placeholder: "Work item title",
                maxlength: WorkItemInput::MAX_TITLE as i64,
                "aria-label": "{label}",
                onmounted: move |event| async move {
                    let _ = event.set_focus(true).await;
                },
                oninput: move |event| draft.set(event.value()),
                onkeydown: move |event| {
                    // Not while adding: closing would drop the item on
                    // its way in.
                    if event.key() == Key::Escape && !busy() {
                        adding.set(None);
                    }
                },
                onblur: move |_| {
                    if draft.read().trim().is_empty() && !busy() {
                        adding.set(None);
                    }
                },
            }
            span { class: "wi-quick-hint", if busy() { "Adding…" } else { "Enter to add" } }
            ErrorLine { error: error(), class: "wi-quick-error" }
        }
    }
}
