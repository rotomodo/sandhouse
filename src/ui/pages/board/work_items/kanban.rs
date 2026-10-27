use chrono::NaiveDate;
use dioxus::prelude::*;

use super::{
    super::{
        ctx::DropTarget,
        dnd::{DropArea, Takes, dragging_item, welcome_drop},
        use_board,
    },
    fields::{StateIcon, today},
    in_state,
    item::{AddHere, DropLine, ItemTile, QuickAdd, aimed_at, drop_item, with_next},
    use_items,
};
use crate::models::work_item::{WorkItem, WorkItemState};

/// The kanban: a column per state, side by side, scrolling sideways when
/// they don't fit. Cards drag up and down and between columns; each also
/// has its state as a pill, for keyboards and phones.
#[component]
pub(super) fn KanbanView(items: Vec<WorkItem>) -> Element {
    let today = today();
    rsx! {
        div { class: "wi-kanban",
            for state in WorkItemState::ALL {
                KanbanColumn { key: "{state.slug()}", state, items: in_state(&items, state), today }
            }
        }
    }
}

#[component]
fn KanbanColumn(state: WorkItemState, items: Vec<WorkItem>, today: NaiveDate) -> Element {
    let ctx = use_items();
    let board = use_board();
    let adding = *ctx.adding.read() == Some(state);
    let count = items.len();
    let label = state.label();
    let first = items.first().map(|item| item.number);
    let aimed = aimed_at(board, state);
    // Anywhere in the column but on a card: last. Over the head: on top.
    let to_end = DropTarget::Item { state, before: None };
    let to_top = DropTarget::Item { state, before: first };

    rsx! {
        section {
            class: if aimed.is_some() { "wi-col wi-col-over" } else { "wi-col" },
            "aria-label": "{label}",
            ondragenter: move |event| {
                if dragging_item(board) {
                    welcome_drop(board, &event, to_end);
                }
            },
            ondragover: move |event| {
                if dragging_item(board) {
                    welcome_drop(board, &event, to_end);
                }
            },
            ondrop: move |event| drop_item(board, &event),
            DropArea { class: "wi-col-head", target: to_top, takes: Takes::Item,
                StateIcon { state }
                span { class: "wi-group-name", "{label}" }
                span { class: "wi-group-count", "{count}" }
                if ctx.can_edit {
                    AddHere { state, class: "wi-icon-button wi-col-add" }
                }
            }
            div { class: "wi-col-body",
                if adding {
                    QuickAdd { state }
                }
                for (item, next) in with_next(items) {
                    ItemTile { key: "{item.id}", item, next, today, card: true }
                }
                if aimed == Some(None) && first.is_some() {
                    DropLine { end: true }
                }
            }
        }
    }
}
