//! Filtering a todo board, Linear style: the header's Filter menu (who's
//! on it, priority, labels; each a set to tick), a search box for titles
//! and numbers, and under the header a chip for each filter on, to take it
//! off. They narrow what the list and kanban show, along with the cycle
//! menu (`cycles.rs`), and stay while the todo board is open.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{fields::PriorityIcon, labels::LabelChip, use_items};
use crate::components::{
    Avatar, Dropdown, DropdownAction, DropdownLabel, DropdownSeparator, DropdownToggle,
    icon::{self, Icon},
};
use models::{
    user::PublicUser,
    work_item::{Label, Priority, WorkItem},
};

/// The Filter menu's id, which `F` opens.
pub(super) const MENU: &str = "wi-filter-menu";
/// The search box's id, which `/` focuses.
pub(super) const SEARCH: &str = "wi-search";

/// What the todo board shows, beyond its cycle: each set empty keeps all;
/// otherwise an item is kept if it matches one of the set's.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Filters {
    /// Who's on it; `None` for no one.
    pub(crate) assignees: Vec<Option<Uuid>>,
    pub(crate) priorities: Vec<Priority>,
    /// Any of these labels.
    pub(crate) labels: Vec<Uuid>,
    /// Typed into the search box: part of its title, or its number.
    pub(crate) text: String,
}

/// `value` taken out of `set` if it's there, put in if it isn't.
fn flip<T: PartialEq>(set: &mut Vec<T>, value: T) {
    match set.iter().position(|other| *other == value) {
        Some(at) => {
            set.remove(at);
        }
        None => set.push(value),
    }
}

impl Filters {
    pub(super) fn keeps(&self, item: &WorkItem) -> bool {
        let assignee = item.assignee.as_ref().map(|user| user.id);
        (self.assignees.is_empty() || self.assignees.contains(&assignee))
            && (self.priorities.is_empty() || self.priorities.contains(&item.priority))
            && (self.labels.is_empty() || item.labels.iter().any(|label| self.labels.contains(label)))
            && self.matches_text(item)
    }

    /// `#12` is item 12; anything else, part of its title, or its number.
    fn matches_text(&self, item: &WorkItem) -> bool {
        let text = self.text.trim().to_lowercase();
        if let Some(number) = text.strip_prefix('#') {
            return item.number.to_string() == number.trim();
        }
        text.is_empty() || item.title.to_lowercase().contains(&text) || item.number.to_string() == text
    }

    /// How many filters are on, the search aside.
    pub(super) fn count(&self) -> usize {
        self.assignees.len() + self.priorities.len() + self.labels.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.count() == 0 && self.text.trim().is_empty()
    }
}

/// The header's Filter menu.
#[component]
pub(super) fn FilterMenu(me: Option<Uuid>) -> Element {
    let ctx = use_items();
    let mut filters = ctx.filters;
    let shown = filters.read().clone();
    let members = crate::pages::board::use_board().board.read().members.clone();
    let labels = ctx.labels.read().clone();
    let on = shown.count();
    let others: Vec<PublicUser> = members.into_iter().filter(|user| Some(user.id) != me).collect();

    rsx! {
        Dropdown {
            id: MENU,
            class: if on > 0 { "wi-cycle-filter wi-cycle-filter-on" } else { "wi-cycle-filter" },
            label: if on > 0 { format!("Filter: {on} on (F)") } else { "Filter (F)".to_owned() },
            trigger: rsx! {
                Icon { paths: icon::FILTER, size: 14 }
                span { class: "wi-cycle-filter-text", "Filter" }
                if on > 0 {
                    span { class: "wi-filter-count", "{on}" }
                }
            },
            DropdownLabel { "Assignee" }
            if let Some(me) = me {
                DropdownToggle { on: shown.assignees.contains(&Some(me)), onclick: move |_| flip(&mut filters.write().assignees, Some(me)),
                    Icon { paths: icon::PERSON, size: 16 }
                    span { class: "dropdown-item-text", "Me" }
                }
            }
            DropdownToggle { on: shown.assignees.contains(&None), onclick: move |_| flip(&mut filters.write().assignees, None),
                Icon { paths: icon::PERSON, size: 16 }
                span { class: "dropdown-item-text", "No one" }
            }
            for user in others {
                DropdownToggle {
                    key: "{user.id}",
                    on: shown.assignees.contains(&Some(user.id)),
                    onclick: move |_| flip(&mut filters.write().assignees, Some(user.id)),
                    Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 20 }
                    span { class: "dropdown-item-text", "{user.display_name()}" }
                }
            }
            DropdownSeparator {}
            DropdownLabel { "Priority" }
            for priority in Priority::ALL {
                DropdownToggle {
                    key: "{priority.slug()}",
                    on: shown.priorities.contains(&priority),
                    onclick: move |_| flip(&mut filters.write().priorities, priority),
                    PriorityIcon { priority }
                    span { class: "dropdown-item-text", "{priority.label()}" }
                }
            }
            if !labels.is_empty() {
                DropdownSeparator {}
                DropdownLabel { "Labels" }
                for label in labels {
                    DropdownToggle {
                        key: "{label.id}",
                        on: shown.labels.contains(&label.id),
                        onclick: move |_| flip(&mut filters.write().labels, label.id),
                        span { class: "wi-label-dot wi-label-{label.color.slug()}", "aria-hidden": "true" }
                        span { class: "dropdown-item-text", "{label.name}" }
                    }
                }
            }
            if on > 0 {
                DropdownSeparator {}
                DropdownAction {
                    onclick: move |_| {
                        let mut filters = filters.write();
                        filters.assignees.clear();
                        filters.priorities.clear();
                        filters.labels.clear();
                    },
                    Icon { paths: icon::CLOSE, size: 16 }
                    span { class: "dropdown-item-text", "Clear filters" }
                }
            }
        }
    }
}

/// The search box: narrows to items whose title has what's typed, or whose
/// number it is. Esc empties it.
#[component]
pub(super) fn SearchItems() -> Element {
    let ctx = use_items();
    let mut filters = ctx.filters;
    let text = filters.read().text.clone();
    rsx! {
        label { class: "wi-search",
            Icon { paths: icon::SEARCH, size: 14 }
            input {
                id: SEARCH,
                class: "wi-search-input",
                r#type: "search",
                value: "{text}",
                placeholder: "Search",
                title: "Search (/)",
                "aria-label": "Search work items",
                oninput: move |event| filters.write().text = event.value(),
                onkeydown: move |event| {
                    if event.key() == Key::Named(NamedKey::Escape) {
                        filters.write().text.clear();
                        document::eval("document.activeElement?.blur()");
                    }
                },
            }
        }
    }
}

/// Under the header while any filter's on: a chip for each, to take it
/// off, and Clear.
#[component]
pub(super) fn FilterBar(shown: usize, of: usize) -> Element {
    let ctx = use_items();
    let mut filters = ctx.filters;
    let current = filters.read().clone();
    if current.is_empty() {
        return rsx! {};
    }
    let members = crate::pages::board::use_board().board.read().members.clone();
    let labels: Vec<Label> = ctx.labels.read().clone();
    let name_of = |id: Option<Uuid>| match id {
        None => "No one".to_owned(),
        Some(id) => members
            .iter()
            .find(|user| user.id == id)
            .map_or("Someone".to_owned(), |user| user.display_name().to_owned()),
    };

    rsx! {
        div { class: "wi-filter-bar", role: "status",
            for assignee in current.assignees.clone() {
                FilterChip { key: "a-{assignee:?}", on_remove: move |_| flip(&mut filters.write().assignees, assignee),
                    Icon { paths: icon::PERSON, size: 12 }
                    "{name_of(assignee)}"
                }
            }
            for priority in current.priorities.clone() {
                FilterChip { key: "p-{priority.slug()}", on_remove: move |_| flip(&mut filters.write().priorities, priority),
                    PriorityIcon { priority, size: 12 }
                    "{priority.label()}"
                }
            }
            for label in labels.into_iter().filter(|label| current.labels.contains(&label.id)) {
                FilterChip { key: "l-{label.id}", on_remove: move |_| flip(&mut filters.write().labels, label.id),
                    LabelChip { label: label.clone() }
                }
            }
            span { class: "wi-filter-shown", "{shown} of {of}" }
            button {
                class: "button button-ghost button-small",
                r#type: "button",
                onclick: move |_| filters.set(Filters::default()),
                "Clear"
            }
        }
    }
}

#[component]
fn FilterChip(on_remove: EventHandler<()>, children: Element) -> Element {
    rsx! {
        span { class: "wi-filter-chip",
            {children}
            button {
                class: "wi-filter-chip-x",
                r#type: "button",
                title: "Remove filter",
                "aria-label": "Remove filter",
                onclick: move |_| on_remove.call(()),
                Icon { paths: icon::CLOSE, size: 12 }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use models::work_item::WorkItemState;

    fn item(number: i32) -> WorkItem {
        super::super::tests::item(number, WorkItemState::Todo)
    }

    #[test]
    fn empty_filters_keep_everything() {
        assert!(Filters::default().keeps(&item(1)));
        assert!(Filters::default().is_empty());
    }

    #[test]
    fn each_set_keeps_any_of_its_own() {
        let ada = PublicUser { id: Uuid::from_u128(5), username: Some("ada".into()), avatar_url: None };
        let mine = WorkItem { assignee: Some(ada.clone()), priority: Priority::High, ..item(1) };
        let filters = Filters { assignees: vec![Some(ada.id)], ..Default::default() };
        assert!(filters.keeps(&mine));
        assert!(!filters.keeps(&item(2)));
        let nobody = Filters { assignees: vec![None], ..Default::default() };
        assert!(nobody.keeps(&item(2)) && !nobody.keeps(&mine));
        let high = Filters { priorities: vec![Priority::Urgent, Priority::High], ..Default::default() };
        assert!(high.keeps(&mine) && !high.keeps(&item(2)));
        let bug = Uuid::from_u128(9);
        let labelled = WorkItem { labels: vec![bug], ..item(3) };
        let bugs = Filters { labels: vec![bug], ..Default::default() };
        assert!(bugs.keeps(&labelled) && !bugs.keeps(&item(3)));
        assert_eq!(Filters { assignees: vec![None], labels: vec![bug], ..Default::default() }.count(), 2);
    }

    #[test]
    fn search_finds_titles_and_numbers() {
        let text = |text: &str| Filters { text: text.into(), ..Default::default() };
        assert!(text("item 1").keeps(&item(12)));
        assert!(text("#12").keeps(&item(12)));
        assert!(text("12").keeps(&item(12)));
        assert!(!text("#1").keeps(&item(12)));
        assert!(!text("nothing like it").keeps(&item(12)));
        assert!(text("  ").is_empty());
    }

    #[test]
    fn flipping_adds_then_takes_away() {
        let mut set = vec![1];
        flip(&mut set, 2);
        assert_eq!(set, [1, 2]);
        flip(&mut set, 1);
        assert_eq!(set, [2]);
    }
}
