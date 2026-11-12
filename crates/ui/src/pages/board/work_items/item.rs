//! What the list and the kanban share: an item's row or card
//! (`ItemTile`) with its ⋯ menu (`ItemMenu`), dragging and dropping one, a
//! group's + and its quick add. A card is laid out as Trello's and
//! Linear's are: its number, title and labels, then a footer of pills
//! (state, priority, due date, checklist, comments, cycle) with who's on
//! it at the end.

use chrono::NaiveDate;
use dioxus::prelude::*;

use super::{
    super::{
        ctx::{BoardCtx, Drag, DropTarget},
        dnd::{DropArea, start_drag, welcome_drop},
        use_board,
    },
    fields::{AssigneeSelect, CycleSelect, DuePill, PrioritySelect, StateIcon, StateSelect, is_overdue},
    labels::LabelSelect,
    use_items,
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownSeparator, ErrorLine, TitleField,
        icon::{self, Icon},
        open_menu,
    },
};
use models::{
    board::Permission,
    user::PublicUser,
    work_item::{WorkItem, WorkItemChange, WorkItemInput, WorkItemState},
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
/// handle, its number and title, its pills, its ⋯ (also on right-clicking
/// it), and where a dragged item would land around it. Its priority is
/// icon only on a card. Renaming swaps the title's link for a box.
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
    let labels = ctx.labels.read().clone();
    let mut board_labels = ctx.labels;
    let lined = !lifted && aimed_at(board, state) == Some(Some(number));
    let mut renaming = use_signal(|| false);
    let can_delete = board.can_in(ctx.space, Permission::Delete);
    let has_menu = ctx.can_edit || can_delete;
    let rename = move |next: Option<String>| {
        renaming.set(false);
        if let Some(next) = next {
            ctx.edit(number, WorkItemChange::Title(next), None);
        }
    };
    let oncontextmenu = move |event: MouseEvent| {
        if has_menu && !renaming() {
            event.prevent_default();
            open_menu(&menu_id(number));
        }
    };

    let class = match (card, lifted) {
        (false, false) => "wi-row",
        (false, true) => "wi-row wi-row-lifted",
        (true, false) => "wi-card",
        (true, true) => "wi-card wi-card-lifted",
    };
    // Not while renaming, so selecting the text doesn't drag the item.
    let draggable = if ctx.can_edit && !renaming() { "true" } else { "false" };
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
        if renaming() {
            TitleField {
                title: item.title.clone(),
                label: "Work item title",
                max: WorkItemInput::MAX_TITLE,
                class: "wi-title-input",
                on_done: rename,
            }
        } else {
            // Not draggable itself, so dragging it drags the row or card.
            Link {
                class: if card { "wi-card-title wi-stretch" } else { "wi-row-title wi-stretch" },
                to: Route::WorkItemPage { id, number },
                draggable: "false",
                "{item.title}"
            }
        }
        // On a card, its labels get a line of their own, under the title.
        if card && !item.labels.is_empty() {
            div { class: "wi-card-labels", "inert": if !ctx.can_edit { "true" },
                LabelSelect {
                    board: id,
                    space: ctx.space,
                    value: item.labels.clone(),
                    labels: labels.clone(),
                    number,
                    compact: true,
                    onchange: move |to| ctx.edit(number, WorkItemChange::Labels(to), None),
                    on_labels: move |fresh| board_labels.set(fresh),
                }
            }
        }
        // Viewers see the pills, but can't open them.
        div { class: "wi-props", "inert": if !ctx.can_edit { "true" },
            if !card {
                LabelSelect {
                    board: id,
                    space: ctx.space,
                    value: item.labels.clone(),
                    labels,
                    number,
                    compact: true,
                    onchange: move |to| ctx.edit(number, WorkItemChange::Labels(to), None),
                    on_labels: move |fresh| board_labels.set(fresh),
                }
            }
            StateSelect { value: item.state, number, compact: card, onchange: move |to| ctx.move_to(number, to) }
            PrioritySelect { value: item.priority, number, compact: card,
                onchange: move |to| ctx.edit(number, WorkItemChange::Priority(to), None),
            }
            if let Some(due) = item.due_on {
                DuePill { due, overdue, today }
            }
            if item.subitems.total > 0 {
                SubItemsPill { done: item.subitems.done, total: item.subitems.total }
            }
            if item.comments > 0 {
                CommentsPill { count: item.comments }
            }
            if !cycles.is_empty() {
                CycleSelect { value: item.cycle_id, cycles, number, compact: card || item.cycle_id.is_none(),
                    onchange: move |to| ctx.edit(number, WorkItemChange::Cycle(to), None),
                }
            }
            span { class: "wi-props-end",
                AssigneeSelect { value: item.assignee.clone(), members, number, compact: true,
                    onchange: move |to: Option<PublicUser>| ctx.edit(number, WorkItemChange::Assignee(to.as_ref().map(|user| user.id)), to),
                }
            }
        }
        if has_menu {
            ItemMenu { number, can_edit: ctx.can_edit, can_delete, on_rename: move |_| renaming.set(true) }
        }
        DropHalves { number, state, next }
    };

    if card {
        rsx! {
            article { class, draggable, ondragstart, ondragend, ondragenter: stay, ondragover: stay, oncontextmenu, {inside} }
        }
    } else {
        rsx! {
            div { class, draggable, ondragstart, ondragend, ondragenter: stay, ondragover: stay, oncontextmenu, {inside} }
        }
    }
}

/// Which `ItemMenu` is whose. An item shows once at a time (the list or
/// the kanban), so its number is enough.
fn menu_id(number: i32) -> String {
    format!("work-item-menu-{number}")
}

/// An item's ⋯: Rename (in place, `on_rename`) for those who can edit,
/// Move to trash for those who can delete. Shown on hovering its row or
/// card, and opened by right-clicking it.
#[component]
fn ItemMenu(number: i32, can_edit: bool, can_delete: bool, on_rename: EventHandler<()>) -> Element {
    let ctx = use_items();
    rsx! {
        span { class: "page-actions wi-actions",
            Dropdown {
                id: menu_id(number),
                class: "page-action",
                label: format!("Rename or trash #{number}"),
                align_end: true,
                trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
                if can_edit {
                    DropdownAction { onclick: move |_| on_rename.call(()),
                        Icon { paths: icon::PENCIL, size: 16 }
                        span { class: "dropdown-item-text", "Rename" }
                    }
                }
                if can_edit && can_delete {
                    DropdownSeparator {}
                }
                if can_delete {
                    DropdownAction { danger: true, onclick: move |_| ctx.trash(number),
                        Icon { paths: icon::TRASH, size: 16 }
                        span { class: "dropdown-item-text", "Move to trash" }
                    }
                }
            }
        }
    }
}

/// How far along an item's checklists are: "2/5", green once they're all
/// done.
#[component]
fn SubItemsPill(done: i32, total: i32) -> Element {
    rsx! {
        span {
            class: if done == total { "wi-pill wi-pill-subs wi-pill-subs-done" } else { "wi-pill wi-pill-subs" },
            title: "Checklists: {done} of {total} done",
            Icon { paths: icon::CHECK, size: 14 }
            span { class: "wi-pill-text", "{done}/{total}" }
        }
    }
}

/// How many comments an item has.
#[component]
fn CommentsPill(count: i32) -> Element {
    rsx! {
        span { class: "wi-pill wi-pill-subs", title: if count == 1 { "1 comment" } else { "{count} comments" },
            Icon { paths: icon::CHAT, size: 14 }
            span { class: "wi-pill-text", "{count}" }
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
                    if event.key() == Key::Named(NamedKey::Escape) && !busy() {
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
