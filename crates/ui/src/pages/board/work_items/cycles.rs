//! Cycles (sprints) on a todo board: the header's menu that shows all
//! items, one cycle's, or those in none (`CycleFilter`); the bar under the
//! header for the cycle shown (its dates, how far along it is, days left);
//! and the dialog where editors add, rename, re-date and delete them.
//!
//! Items are put in a cycle with the Cycle pill on their row, card or page;
//! one added while a cycle is shown goes in that cycle. A cycle's counts
//! are worked out here from the items loaded, so they keep up with every
//! change as it's made.

use chrono::{Duration, NaiveDate};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    ItemsCtx,
    fields::{CycleDot, today},
    use_items,
};
use models::work_item::{Cycle, CycleInput, CycleStatus, WorkItem, WorkItemChange};
use crate::{
    components::{
        Dropdown, DropdownAction, DropdownItem, DropdownLabel, DropdownSeparator, ErrorLine, PopoverDialog,
        icon::{self, Icon},
        popover,
    },
    error_text,
};

/// The dialog's id; one per page.
const DIALOG: &str = "wi-cycles";
/// How long a new cycle runs by default: two weeks.
const DEFAULT_DAYS: i64 = 14;

/// Which items the todo board shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CycleFilter {
    #[default]
    All,
    /// Those in no cycle: the backlog left to plan.
    NoCycle,
    Only(Uuid),
}

impl CycleFilter {
    pub(super) fn keeps(self, item: &WorkItem) -> bool {
        match self {
            CycleFilter::All => true,
            CycleFilter::NoCycle => item.cycle_id.is_none(),
            CycleFilter::Only(cycle) => item.cycle_id == Some(cycle),
        }
    }

    /// The cycle a new item goes in.
    pub(super) fn cycle(self) -> Option<Uuid> {
        match self {
            CycleFilter::Only(cycle) => Some(cycle),
            _ => None,
        }
    }
}

/// How many of `items` are in `cycle`, and how many of those are closed.
fn counts(items: &[WorkItem], cycle: Uuid) -> (usize, usize) {
    let inside = items.iter().filter(|item| item.cycle_id == Some(cycle));
    let (mut all, mut closed) = (0, 0);
    for item in inside {
        all += 1;
        if item.state.is_closed() {
            closed += 1;
        }
    }
    (all, closed)
}

/// What the menu's button says for `filter`.
fn filter_name(filter: CycleFilter, cycles: &[Cycle]) -> String {
    match filter {
        CycleFilter::All => "All items".into(),
        CycleFilter::NoCycle => "No cycle".into(),
        CycleFilter::Only(id) => cycles.iter().find(|cycle| cycle.id == id).map_or("All items".into(), |cycle| cycle.name.clone()),
    }
}

/// The header's menu: all items, a cycle's, or those in none; and, for
/// editors, the cycles dialog.
#[component]
pub(super) fn CycleMenu() -> Element {
    let ctx = use_items();
    let mut filter = ctx.filter;
    let cycles = Cycle::sorted(ctx.cycles.read().clone(), today());
    let items = ctx.items.read().clone();
    let shown = filter();
    let today = today();
    let name = filter_name(shown, &cycles);
    if cycles.is_empty() && !ctx.can_edit {
        return rsx! {};
    }

    rsx! {
        Dropdown {
            id: "wi-cycle-filter",
            class: if shown == CycleFilter::All { "wi-cycle-filter" } else { "wi-cycle-filter wi-cycle-filter-on" },
            label: "Cycle: {name}",
            trigger: rsx! {
                Icon { paths: icon::FLIP, size: 14 }
                span { class: "wi-cycle-filter-text", "{name}" }
                Icon { paths: icon::CHEVRON_DOWN, size: 12 }
            },
            DropdownItem { selected: shown == CycleFilter::All, onclick: move |_| filter.set(CycleFilter::All),
                span { class: "dropdown-item-text", "All items" }
            }
            if !cycles.is_empty() {
                DropdownLabel { "Cycles" }
            }
            for cycle in cycles.clone() {
                DropdownItem {
                    key: "{cycle.id}",
                    selected: shown == CycleFilter::Only(cycle.id),
                    onclick: move |_| filter.set(CycleFilter::Only(cycle.id)),
                    CycleDot { status: cycle.status(today) }
                    span { class: "dropdown-item-text", "{cycle.name}" }
                    span { class: "dropdown-item-hint",
                        {
                            let (all, closed) = counts(&items, cycle.id);
                            format!("{closed}/{all}")
                        }
                    }
                }
            }
            DropdownSeparator {}
            DropdownItem { selected: shown == CycleFilter::NoCycle, onclick: move |_| filter.set(CycleFilter::NoCycle),
                span { class: "dropdown-item-text", "Not in a cycle" }
            }
            if ctx.can_edit {
                DropdownSeparator {}
                DropdownAction { onclick: move |_| popover::show(DIALOG),
                    Icon { paths: icon::GEAR, size: 16 }
                    span { class: "dropdown-item-text", if cycles.is_empty() { "Add a cycle…" } else { "Manage cycles…" } }
                }
            }
        }
        if ctx.can_edit {
            CyclesDialog {}
        }
    }
}

/// Under the header while a cycle is shown: its dates, a bar of how many of
/// its items are closed, and the days left.
#[component]
pub(super) fn CycleBar() -> Element {
    let ctx = use_items();
    let CycleFilter::Only(id) = (ctx.filter)() else {
        return rsx! {};
    };
    let Some(cycle) = ctx.cycles.read().iter().find(|cycle| cycle.id == id).cloned() else {
        return rsx! {};
    };
    let today = today();
    let (all, closed) = counts(&ctx.items.read(), id);
    let percent = if all == 0 { 0 } else { closed * 100 / all };
    let status = cycle.status(today);
    let when = match status {
        CycleStatus::Upcoming => match (cycle.starts_on - today).num_days() {
            1 => "Starts tomorrow".to_owned(),
            days => format!("Starts in {days} days"),
        },
        CycleStatus::Current => match (cycle.ends_on - today).num_days() {
            0 => "Last day".to_owned(),
            1 => "1 day left".to_owned(),
            days => format!("{days} days left"),
        },
        CycleStatus::Completed => "Completed".to_owned(),
    };

    rsx! {
        div { class: "wi-cycle-bar",
            CycleDot { status }
            span { class: "wi-cycle-bar-name", "{cycle.name}" }
            span { class: "wi-cycle-bar-dates", "{cycle.dates(today)}" }
            span { class: "wi-cycle-bar-when", "{when}" }
            span { class: "wi-cycle-bar-progress",
                div {
                    class: "wi-subs-bar",
                    role: "progressbar",
                    "aria-label": "Items closed",
                    "aria-valuemin": "0",
                    "aria-valuemax": "{all}",
                    "aria-valuenow": "{closed}",
                    span { class: "wi-subs-fill", style: "width: {percent}%" }
                }
                "{closed} of {all} done"
            }
        }
    }
}

/// The day a new cycle starts: the day after the last one ends, or today
/// if that's past.
fn next_start(cycles: &[Cycle], today: NaiveDate) -> NaiveDate {
    cycles.iter().map(|cycle| cycle.ends_on + Duration::days(1)).max().filter(|day| *day > today).unwrap_or(today)
}

/// A date input's value: `YYYY-MM-DD`.
fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()
}

/// What's typed into a cycle's form.
#[derive(Clone, PartialEq)]
struct Draft {
    name: String,
    starts_on: String,
    ends_on: String,
}

impl Draft {
    fn of(cycle: &Cycle) -> Self {
        Draft { name: cycle.name.clone(), starts_on: cycle.starts_on.to_string(), ends_on: cycle.ends_on.to_string() }
    }

    /// A new cycle after the others: "Cycle <n>", two weeks.
    fn new_after(cycles: &[Cycle]) -> Self {
        let start = next_start(cycles, today());
        let end = start + Duration::days(DEFAULT_DAYS - 1);
        Draft { name: format!("Cycle {}", cycles.len() + 1), starts_on: start.to_string(), ends_on: end.to_string() }
    }

    fn input(&self) -> Result<CycleInput, String> {
        let (Some(starts_on), Some(ends_on)) = (parse_date(&self.starts_on), parse_date(&self.ends_on)) else {
            return Err("give it a start and an end date".into());
        };
        let input = CycleInput { name: self.name.clone(), starts_on, ends_on }.trimmed();
        input.validate()?;
        Ok(input)
    }
}

impl ItemsCtx {
    /// Saves a cycle (new if `id` is `None`) and takes in the list the
    /// server sends back.
    async fn save_cycle(mut self, id: Option<Uuid>, input: CycleInput) -> Result<(), String> {
        let saved = match id {
            None => api::work_items::create_cycle(self.board, self.space, input).await,
            Some(id) => api::work_items::update_cycle(self.board, id, input).await,
        };
        self.cycles.set(saved.map_err(|err| error_text(&err))?);
        Ok(())
    }

    /// Deletes a cycle; its items are left in none, here too.
    async fn delete_cycle(mut self, id: Uuid) -> Result<(), String> {
        let left = api::work_items::delete_cycle(self.board, id).await.map_err(|err| error_text(&err))?;
        self.cycles.set(left);
        for item in self.items.write().iter_mut().filter(|item| item.cycle_id == Some(id)) {
            item.cycle_id = None;
        }
        if *self.filter.peek() == CycleFilter::Only(id) {
            self.filter.set(CycleFilter::All);
        }
        Ok(())
    }

    /// Puts an item just added into the cycle shown, if one is.
    pub(super) fn into_shown_cycle(self, number: i32) {
        if let Some(cycle) = self.filter.peek().cycle() {
            self.edit(number, WorkItemChange::Cycle(Some(cycle)), None);
        }
    }
}

/// Adding, changing and deleting the todo board's cycles.
#[component]
fn CyclesDialog() -> Element {
    let ctx = use_items();
    let cycles = Cycle::sorted(ctx.cycles.read().clone(), today());
    // The one being changed; `None` while none is.
    let mut editing = use_signal(|| None::<Uuid>);
    let mut adding = use_signal(|| None::<Draft>);
    let items = ctx.items.read().clone();
    let today = today();

    rsx! {
        PopoverDialog { id: DIALOG, class: "space-dialog wi-cycles-dialog", title: "Cycles",
            p { class: "wi-cycles-intro",
                "A cycle is a stretch of time, like a two-week sprint, and the work items planned for it. Put an item in one with its Cycle menu."
            }
            if !cycles.is_empty() {
                ul { class: "wi-cycles-list",
                    for cycle in cycles.clone() {
                        if editing() == Some(cycle.id) {
                            li { key: "{cycle.id}", class: "wi-cycles-row wi-cycles-row-editing",
                                CycleForm {
                                    id: Some(cycle.id),
                                    draft: Draft::of(&cycle),
                                    on_done: move |_| editing.set(None),
                                }
                            }
                        } else {
                            CycleRow { key: "{cycle.id}", cycle: cycle.clone(), counts: counts(&items, cycle.id), today,
                                on_edit: move |_| {
                                    adding.set(None);
                                    editing.set(Some(cycle.id));
                                },
                            }
                        }
                    }
                }
            }
            match adding() {
                Some(draft) => rsx! {
                    CycleForm { id: None, draft, on_done: move |_| adding.set(None) }
                },
                None => rsx! {
                    button {
                        class: "button button-primary button-small wi-cycles-add",
                        r#type: "button",
                        onclick: move |_| {
                            editing.set(None);
                            adding.set(Some(Draft::new_after(&ctx.cycles.peek())));
                        },
                        Icon { paths: icon::PLUS, size: 16 }
                        "New cycle"
                    }
                },
            }
        }
    }
}

/// A cycle in the dialog: its name, dates and progress, then Edit and
/// Delete (which asks first).
#[component]
fn CycleRow(cycle: Cycle, counts: (usize, usize), today: NaiveDate, on_edit: EventHandler<()>) -> Element {
    let ctx = use_items();
    let mut asking = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let (all, closed) = counts;
    let id = cycle.id;
    let status = cycle.status(today);

    rsx! {
        li { class: "wi-cycles-row",
            div { class: "wi-cycles-main",
                CycleDot { status }
                span { class: "wi-cycles-name", "{cycle.name}" }
                span { class: "wi-cycles-status", "{status.label()}" }
            }
            div { class: "wi-cycles-meta",
                span { "{cycle.dates(today)}" }
                span { "{closed} of {all} done" }
            }
            div { class: "wi-cycles-actions",
                if asking() {
                    span { class: "wk-confirm", "Delete “{cycle.name}”? Its items stay, in no cycle." }
                    button {
                        class: "button button-danger button-small",
                        r#type: "button",
                        disabled: busy(),
                        onclick: move |_| {
                            busy.set(true);
                            spawn(async move {
                                if let Err(err) = ctx.delete_cycle(id).await {
                                    error.set(Some(err));
                                    asking.set(false);
                                }
                                busy.set(false);
                            });
                        },
                        if busy() { "Deleting…" } else { "Delete" }
                    }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| asking.set(false), "Cancel" }
                } else {
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_edit.call(()),
                        Icon { paths: icon::PENCIL, size: 14 }
                        "Edit"
                    }
                    button { class: "button button-ghost button-small wi-delete", r#type: "button", onclick: move |_| asking.set(true),
                        Icon { paths: icon::TRASH, size: 14 }
                        "Delete"
                    }
                }
            }
            ErrorLine { error: error(), class: "wi-quick-error" }
        }
    }
}

/// A cycle's name and dates, to add one (`id` `None`) or change one.
/// `on_done` once it's saved, or on Cancel.
#[component]
fn CycleForm(id: Option<Uuid>, draft: Draft, on_done: EventHandler<()>) -> Element {
    let ctx = use_items();
    let mut form = use_signal(|| draft.clone());
    let save_label = if id.is_some() { "Save" } else { "Add cycle" };
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let submit = move |event: FormEvent| {
        event.prevent_default();
        if busy() {
            return;
        }
        let input = match form.read().input() {
            Ok(input) => input,
            Err(err) => return error.set(Some(err)),
        };
        busy.set(true);
        spawn(async move {
            let saved = ctx.save_cycle(id, input).await;
            busy.set(false);
            match saved {
                Ok(()) => on_done.call(()),
                Err(err) => error.set(Some(err)),
            }
        });
    };

    rsx! {
        form { class: "wi-cycle-form", onsubmit: submit,
            label { class: "wi-cycle-field wi-cycle-field-name",
                span { "Name" }
                input {
                    class: "input",
                    r#type: "text",
                    value: "{form.read().name}",
                    maxlength: CycleInput::MAX_NAME as i64,
                    onmounted: move |event| async move {
                        let _ = event.set_focus(true).await;
                    },
                    oninput: move |event| form.write().name = event.value(),
                }
            }
            label { class: "wi-cycle-field",
                span { "Starts" }
                input {
                    class: "input",
                    r#type: "date",
                    value: "{form.read().starts_on}",
                    oninput: move |event| form.write().starts_on = event.value(),
                }
            }
            label { class: "wi-cycle-field",
                span { "Ends" }
                input {
                    class: "input",
                    r#type: "date",
                    value: "{form.read().ends_on}",
                    oninput: move |event| form.write().ends_on = event.value(),
                }
            }
            div { class: "wi-cycle-form-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy(),
                    if busy() { "Saving…" } else { "{save_label}" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_done.call(()), "Cancel" }
            }
            ErrorLine { error: error(), class: "wi-quick-error" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    fn cycle(starts_on: NaiveDate, ends_on: NaiveDate) -> Cycle {
        Cycle { id: Uuid::new_v4(), space_id: Uuid::nil(), name: "c".into(), starts_on, ends_on, items: 0, closed: 0 }
    }

    #[test]
    fn new_cycles_start_after_the_last_or_today() {
        let today = day(11, 10);
        assert_eq!(next_start(&[], today), today);
        assert_eq!(next_start(&[cycle(day(11, 2), day(11, 15))], today), day(11, 16));
        // The last one long over: today.
        assert_eq!(next_start(&[cycle(day(9, 1), day(9, 14))], today), today);
    }

    #[test]
    fn filters_keep_what_they_say() {
        let id = Uuid::from_u128(7);
        let item = |cycle_id| WorkItem { cycle_id, ..super::super::tests::item(1, models::work_item::WorkItemState::Todo) };
        assert!(CycleFilter::All.keeps(&item(None)));
        assert!(CycleFilter::NoCycle.keeps(&item(None)));
        assert!(!CycleFilter::NoCycle.keeps(&item(Some(id))));
        assert!(CycleFilter::Only(id).keeps(&item(Some(id))));
        assert!(!CycleFilter::Only(id).keeps(&item(Some(Uuid::from_u128(8)))));
        assert_eq!(CycleFilter::Only(id).cycle(), Some(id));
        assert_eq!(CycleFilter::All.cycle(), None);
    }

    #[test]
    fn drafts_check_their_dates() {
        let draft = Draft { name: " Sprint 1 ".into(), starts_on: "2026-11-02".into(), ends_on: "2026-11-15".into() };
        assert_eq!(draft.input().unwrap().name, "Sprint 1");
        assert!(Draft { ends_on: String::new(), ..draft.clone() }.input().is_err());
        assert!(Draft { ends_on: "2026-11-01".into(), ..draft }.input().is_err());
    }
}
