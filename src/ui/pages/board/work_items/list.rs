use chrono::NaiveDate;
use dioxus::prelude::*;

use super::{
    super::{
        ctx::DropTarget,
        dnd::{DropArea, Takes},
        use_board,
    },
    fields::{StateIcon, today},
    in_state,
    item::{AddHere, DropLine, ItemTile, QuickAdd, aimed_at, drop_item, with_next},
    use_items,
};
use crate::{
    models::work_item::{WorkItem, WorkItemState},
    ui::components::icon::{self, Icon},
};

/// The list: a foldable group per state, in board order.
#[component]
pub(super) fn ListView(items: Vec<WorkItem>) -> Element {
    let today = today();
    rsx! {
        div { class: "bw-scroll wi-list",
            for state in WorkItemState::ALL {
                ListGroup { key: "{state.slug()}", state, items: in_state(&items, state), today }
            }
        }
    }
}

#[component]
fn ListGroup(state: WorkItemState, items: Vec<WorkItem>, today: NaiveDate) -> Element {
    let ctx = use_items();
    let board = use_board();
    let mut collapsed = ctx.collapsed;
    let folded = collapsed.read().contains(&state);
    let adding = *ctx.adding.read() == Some(state);
    let count = items.len();
    let label = state.label();
    let toggle_label = if folded { format!("Show {label}") } else { format!("Hide {label}") };
    let first = items.first().map(|item| item.number);
    let aimed = aimed_at(board, state);
    // Over the head: on top (or into the group, folded).
    let to_top = DropTarget::Item { state, before: first };
    let head_class =
        if aimed.is_some() && (folded || aimed == Some(first)) { "wi-group-head wi-group-head-over" } else { "wi-group-head" };

    rsx! {
        section {
            class: "wi-group",
            "aria-label": "{label}",
            ondrop: move |event| drop_item(board, &event),
            DropArea {
                class: head_class,
                target: to_top,
                takes: Takes::Item,
                button {
                    class: if folded { "wi-group-toggle" } else { "wi-group-toggle wi-group-toggle-open" },
                    r#type: "button",
                    "aria-expanded": !folded,
                    "aria-label": toggle_label,
                    onclick: move |_| {
                        let mut folds = collapsed.write();
                        match folds.iter().position(|folded| *folded == state) {
                            Some(at) => {
                                folds.remove(at);
                            }
                            None => folds.push(state),
                        }
                    },
                    span { class: "wi-chevron", Icon { paths: icon::CHEVRON_RIGHT, size: 14 } }
                    StateIcon { state }
                    span { class: "wi-group-name", "{label}" }
                    span { class: "wi-group-count", "{count}" }
                }
                if ctx.can_edit {
                    AddHere { state, class: "wi-icon-button" }
                }
            }
            if !folded {
                if adding {
                    QuickAdd { state }
                }
                for (item, next) in with_next(items) {
                    ItemTile { key: "{item.id}", item, next, today, card: false }
                }
                if aimed == Some(None) && first.is_some() {
                    DropLine { end: true }
                }
            }
        }
    }
}
