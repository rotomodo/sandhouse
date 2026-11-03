//! An item's fields as icons and pills: its state's and priority's icons,
//! the pills that open a menu to change them and who's on it, and when
//! it's due. The list, the kanban and the item's page all show them.

use chrono::{NaiveDate, Utc};
use dioxus::prelude::*;

use uuid::Uuid;

use models::{
    user::PublicUser,
    work_item::{Cycle, CycleStatus, Priority, WorkItemState},
};
use crate::components::{
    Avatar, Dropdown, DropdownItem, DropdownLabel,
    icon::{self, Icon},
};

/// A state's icon, Plane's: a dashed ring for Backlog, a ring for Todo, a
/// half-filled one for In Progress, and filled discs with a check or a
/// cross cut out for Done and Cancelled. Colored by `work_items.css`.
#[component]
pub(in crate::pages::board) fn StateIcon(state: WorkItemState, #[props(default = 14)] size: u32) -> Element {
    let class = format!("wi-state-icon wi-state-{}", state.slug());
    let shape = match state {
        WorkItemState::Backlog => rsx! {
            circle { cx: "8", cy: "8", r: "6", fill: "none", stroke: "currentColor", stroke_width: "1.5", stroke_dasharray: "1.4 1.11" }
        },
        WorkItemState::Todo => rsx! {
            circle { cx: "8", cy: "8", r: "6", fill: "none", stroke: "currentColor", stroke_width: "1.5" }
        },
        WorkItemState::InProgress => rsx! {
            circle { cx: "8", cy: "8", r: "6", fill: "none", stroke: "currentColor", stroke_width: "1.5" }
            path { d: "M8 8V4a4 4 0 0 1 0 8Z", fill: "currentColor" }
        },
        WorkItemState::Done => rsx! {
            path { d: "{DISC} {CHECK_CUT}", fill: "currentColor", fill_rule: "evenodd" }
        },
        WorkItemState::Cancelled => rsx! {
            path { d: "{DISC} {CROSS_CUT}", fill: "currentColor", fill_rule: "evenodd" }
        },
    };
    rsx! {
        svg { class, width: "{size}", height: "{size}", view_box: "0 0 16 16", "aria-hidden": "true", {shape} }
    }
}

/// A disc of radius 7 on the 16 grid, for cutting shapes out of.
const DISC: &str = "M8 1a7 7 0 1 1 0 14a7 7 0 1 1 0-14Z";
/// A check, to cut out of `DISC`.
const CHECK_CUT: &str = "M5.37 7.63L7 9.27L10.61 5.26L11.79 6.34L7 11.53L4.23 8.77Z";
/// A cross, to cut out of `DISC`.
const CROSS_CUT: &str =
    "M10.79 6.41L9.2 8L10.79 9.59L9.59 10.79L8 9.2L6.41 10.79L5.21 9.59L6.8 8L5.21 6.41L6.41 5.21L8 6.8L9.59 5.21Z";

/// A priority's icon, Plane's: rising bars, as many lit as it's pressing,
/// an exclamation mark for Urgent and a dash for none.
#[component]
pub(super) fn PriorityIcon(priority: Priority, #[props(default = 14)] size: u32) -> Element {
    let class = format!("wi-priority-icon wi-priority-{}", priority.slug());
    let lit = match priority {
        Priority::High => 3,
        Priority::Medium => 2,
        Priority::Low => 1,
        Priority::Urgent | Priority::None => 0,
    };
    let shape = match priority {
        Priority::Urgent => rsx! {
            path {
                d: "M4.5 1.5h7a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3h-7a3 3 0 0 1-3-3v-7a3 3 0 0 1 3-3Z M7.2 4h1.6v5H7.2Z M7.2 10.4h1.6V12H7.2Z",
                fill: "currentColor",
                fill_rule: "evenodd",
            }
        },
        Priority::None => rsx! {
            rect { x: "3", y: "7.25", width: "10", height: "1.5", rx: "0.75", fill: "currentColor" }
        },
        _ => {
            // Three bars rising left to right, the first `lit` of them lit.
            let bars = [(2.0_f32, 5.0_f32), (6.5, 8.0), (11.0, 11.0)]
                .into_iter()
                .enumerate()
                .map(|(i, (x, height))| (i < lit, x, 13.5 - height, height));
            rsx! {
                for (on, x, y, height) in bars {
                    rect {
                        class: if on { "wi-bar" } else { "wi-bar wi-bar-off" },
                        x: "{x}",
                        y: "{y}",
                        width: "3",
                        height: "{height}",
                        rx: "1",
                        fill: "currentColor",
                    }
                }
            }
        }
    };
    rsx! {
        svg { class, width: "{size}", height: "{size}", view_box: "0 0 16 16", "aria-hidden": "true", {shape} }
    }
}

/// The pill's classes: icon only when `compact`.
fn pill_class(kind: &str, compact: bool) -> String {
    match compact {
        true => format!("wi-pill {kind} wi-pill-compact"),
        false => format!("wi-pill {kind}"),
    }
}

/// What a pill's menu is called: `what`, of item `number` if it's one of
/// many, with what it's set to.
fn select_label(what: &str, number: Option<i32>, value: &str) -> String {
    match number {
        Some(number) => format!("{what} of #{number}: {value}"),
        None => format!("{what}: {value}"),
    }
}

/// The page-unique id of item `number`'s `what` menu.
fn menu_id(what: &str, number: Option<i32>) -> String {
    match number {
        Some(number) => format!("wi-{what}-{number}"),
        None => format!("wi-{what}"),
    }
}

/// A state as a Plane pill (icon, then name) that opens a menu of them.
#[component]
pub(in crate::pages::board) fn StateSelect(
    value: WorkItemState,
    onchange: EventHandler<WorkItemState>,
    /// The item's number, for the menu's name in a list of many.
    number: Option<i32>,
    #[props(default)] compact: bool,
) -> Element {
    rsx! {
        Dropdown {
            id: menu_id("state", number),
            class: pill_class("wi-pill-state", compact),
            label: select_label("State", number, value.label()),
            trigger: rsx! {
                StateIcon { state: value }
                span { class: "wi-pill-text", "{value.label()}" }
            },
            for state in WorkItemState::ALL {
                DropdownItem { key: "{state.slug()}", selected: state == value,
                    onclick: move |_| if state != value { onchange.call(state) },
                    StateIcon { state }
                    span { class: "dropdown-item-text", "{state.label()}" }
                }
            }
        }
    }
}

/// A priority as a pill that opens a menu of them, like `StateSelect`.
#[component]
pub(in crate::pages::board) fn PrioritySelect(
    value: Priority,
    onchange: EventHandler<Priority>,
    number: Option<i32>,
    #[props(default)] compact: bool,
) -> Element {
    let kind = if value == Priority::Urgent { "wi-pill-priority wi-pill-urgent" } else { "wi-pill-priority" };
    rsx! {
        Dropdown {
            id: menu_id("priority", number),
            class: pill_class(kind, compact),
            label: select_label("Priority", number, value.label()),
            trigger: rsx! {
                PriorityIcon { priority: value }
                span { class: "wi-pill-text wi-pill-text-priority", "{value.label()}" }
            },
            for priority in Priority::ALL {
                DropdownItem { key: "{priority.slug()}", selected: priority == value,
                    onclick: move |_| if priority != value { onchange.call(priority) },
                    PriorityIcon { priority }
                    span { class: "dropdown-item-text", "{priority.label()}" }
                }
            }
        }
    }
}

/// Who's on an item, as a pill that opens a menu of the board's members and
/// "No one": their avatar, or an outline of a person.
#[component]
pub(in crate::pages::board) fn AssigneeSelect(
    value: Option<PublicUser>,
    members: Vec<PublicUser>,
    onchange: EventHandler<Option<PublicUser>>,
    number: Option<i32>,
    #[props(default)] compact: bool,
) -> Element {
    let choices = assignee_choices(&members, value.as_ref());
    let current = value.as_ref().map(|user| user.id);
    let name = value.as_ref().map_or("No one", |user| user.display_name()).to_owned();

    rsx! {
        Dropdown {
            id: menu_id("assignee", number),
            class: pill_class("wi-pill-assignee", compact),
            label: select_label("Assignee", number, &name),
            align_end: compact,
            trigger: rsx! {
                if let Some(user) = &value {
                    Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 16 }
                } else {
                    Icon { paths: icon::PERSON, size: 14 }
                }
                span { class: "wi-pill-text", "{name}" }
            },
            DropdownItem { selected: current.is_none(),
                onclick: move |_| if current.is_some() { onchange.call(None) },
                Icon { paths: icon::PERSON, size: 16 }
                span { class: "dropdown-item-text", "No one" }
            }
            if !choices.is_empty() {
                DropdownLabel { "Members" }
            }
            for user in choices {
                DropdownItem { key: "{user.id}", selected: current == Some(user.id),
                    onclick: {
                        let user = user.clone();
                        move |_| if current != Some(user.id) { onchange.call(Some(user.clone())) }
                    },
                    Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 20 }
                    span { class: "dropdown-item-text", "{user.display_name()}" }
                }
            }
        }
    }
}

/// Who an item can be given to: the board's members, plus whoever has it
/// now if they've since left, so the menu can still show them.
fn assignee_choices(members: &[PublicUser], current: Option<&PublicUser>) -> Vec<PublicUser> {
    let mut choices = members.to_vec();
    if let Some(current) = current
        && !choices.iter().any(|user| user.id == current.id)
    {
        choices.push(current.clone());
    }
    choices
}

/// The cycle an item's planned for, as a pill that opens a menu of its todo
/// board's (current and upcoming first; completed ones too, under their
/// own heading) and "No cycle".
#[component]
pub(in crate::pages::board) fn CycleSelect(
    value: Option<Uuid>,
    cycles: Vec<Cycle>,
    onchange: EventHandler<Option<Uuid>>,
    number: Option<i32>,
    #[props(default)] compact: bool,
) -> Element {
    let today = today();
    let cycles = Cycle::sorted(cycles, today);
    let current = cycles.iter().find(|cycle| Some(cycle.id) == value);
    let name = current.map_or("No cycle", |cycle| cycle.name.as_str()).to_owned();
    let (open, completed): (Vec<Cycle>, Vec<Cycle>) =
        cycles.iter().cloned().partition(|cycle| cycle.status(today) != CycleStatus::Completed);
    let class = match current {
        Some(_) => pill_class("wi-pill-cycle wi-pill-cycle-set", compact),
        None => pill_class("wi-pill-cycle", compact),
    };

    rsx! {
        Dropdown {
            id: menu_id("cycle", number),
            class,
            label: select_label("Cycle", number, &name),
            align_end: compact,
            trigger: rsx! {
                Icon { paths: icon::FLIP, size: 14 }
                span { class: "wi-pill-text", "{name}" }
            },
            DropdownItem { selected: value.is_none(),
                onclick: move |_| if value.is_some() { onchange.call(None) },
                Icon { paths: icon::FLIP, size: 16 }
                span { class: "dropdown-item-text", "No cycle" }
            }
            for (heading, group) in [("Current and upcoming", open), ("Completed", completed)] {
                if !group.is_empty() {
                    DropdownLabel { key: "{heading}", "{heading}" }
                }
                for cycle in group {
                    DropdownItem { key: "{cycle.id}", selected: value == Some(cycle.id),
                        onclick: move |_| if value != Some(cycle.id) { onchange.call(Some(cycle.id)) },
                        CycleDot { status: cycle.status(today) }
                        span { class: "dropdown-item-text", "{cycle.name}" }
                        span { class: "dropdown-item-hint", "{cycle.dates(today)}" }
                    }
                }
            }
        }
    }
}

/// A dot in a cycle's status color: current, upcoming, completed.
#[component]
pub(in crate::pages::board) fn CycleDot(status: CycleStatus) -> Element {
    rsx! {
        span { class: "wi-cycle-dot wi-cycle-{status.slug()}", title: "{status.label()}", "aria-hidden": "true" }
    }
}

/// When an item is due, red once it's past and the item's still open.
#[component]
pub(super) fn DuePill(due: NaiveDate, overdue: bool, today: NaiveDate) -> Element {
    let when = due_label(due, today);
    let full = due.format("%A, %B %-d, %Y");
    rsx! {
        span {
            class: if overdue { "wi-pill wi-pill-due wi-pill-overdue" } else { "wi-pill wi-pill-due" },
            title: if overdue { "Overdue: due {full}" } else { "Due {full}" },
            Icon { paths: icon::CALENDAR, size: 14 }
            span { class: "wi-pill-text", "{when}" }
        }
    }
}

/// Today's date, the same on the server and in the browser so the first
/// render matches (UTC, so it can be a day out near midnight).
pub(in crate::pages::board) fn today() -> NaiveDate {
    Utc::now().date_naive()
}

/// Past its due date and not done or cancelled.
pub(in crate::pages::board) fn is_overdue(due: Option<NaiveDate>, state: WorkItemState, today: NaiveDate) -> bool {
    due.is_some_and(|due| due < today) && !state.is_closed()
}

/// "Oct 14", with the year when it isn't this one.
fn due_label(due: NaiveDate, today: NaiveDate) -> String {
    use chrono::Datelike;
    match due.year() == today.year() {
        true => due.format("%b %-d").to_string(),
        false => due.format("%b %-d, %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn user(id: u128) -> PublicUser {
        PublicUser { id: Uuid::from_u128(id), username: Some(format!("user{id}")), avatar_url: None }
    }

    #[test]
    fn overdue_is_past_due_and_still_open() {
        let today = date(2026, 10, 13);
        assert!(is_overdue(Some(date(2026, 10, 12)), WorkItemState::Todo, today));
        assert!(is_overdue(Some(date(2025, 1, 1)), WorkItemState::InProgress, today));
        assert!(!is_overdue(Some(today), WorkItemState::Todo, today));
        assert!(!is_overdue(Some(date(2026, 10, 14)), WorkItemState::Backlog, today));
        assert!(!is_overdue(None, WorkItemState::Todo, today));
        assert!(!is_overdue(Some(date(2026, 10, 1)), WorkItemState::Done, today));
        assert!(!is_overdue(Some(date(2026, 10, 1)), WorkItemState::Cancelled, today));
    }

    #[test]
    fn due_dates_show_the_year_only_when_its_another() {
        let today = date(2026, 10, 13);
        assert_eq!(due_label(date(2026, 10, 4), today), "Oct 4");
        assert_eq!(due_label(date(2027, 1, 14), today), "Jan 14, 2027");
    }

    #[test]
    fn a_departed_assignee_stays_a_choice() {
        let members = [user(1), user(2)];
        assert_eq!(assignee_choices(&members, Some(&user(2))).len(), 2);
        assert_eq!(assignee_choices(&members, None).len(), 2);
        let choices = assignee_choices(&members, Some(&user(9)));
        assert_eq!(choices.len(), 3);
        assert_eq!(choices[2].id, Uuid::from_u128(9));
    }

    #[test]
    fn menus_name_their_item() {
        assert_eq!(select_label("State", Some(12), "Todo"), "State of #12: Todo");
        assert_eq!(select_label("State", None, "Todo"), "State: Todo");
        assert_ne!(menu_id("state", Some(12)), menu_id("state", None));
        assert_ne!(menu_id("state", Some(12)), menu_id("priority", Some(12)));
    }
}
