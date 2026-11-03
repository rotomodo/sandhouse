//! Work items, Plane style: something to do on a todo board (a space), with
//! a state, a priority, maybe someone on it and a due date. Numbered per
//! board (#1, #2, …) across its todo boards, never reused. Members who can
//! edit add, change and reorder them; editors trash them. Each state's
//! items are in the order people dragged them into; new ones go on top.
//!
//! An item has a checklist of sub-items (`SubItem`), each ticked off on its
//! own, and can be planned into one of its todo board's cycles (`Cycle`,
//! Plane's name for sprints).

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{post::check_len, slug::slug_enum, user::PublicUser};

slug_enum! {
    /// Plane's default states, one from each of its state groups, in board
    /// order: the list's groups and the kanban's columns. The slug is what
    /// the database and the wire use, and the CSS modifier
    /// (`state-in_progress`) that picks its color.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "work_item_state", rename_all = "snake_case")
    )]
    pub enum WorkItemState {
        Backlog = "backlog" { label: "Backlog" },
        Todo = "todo" { label: "Todo" },
        InProgress = "in_progress" { label: "In Progress" },
        Done = "done" { label: "Done" },
        Cancelled = "cancelled" { label: "Cancelled" },
    }
}

impl WorkItemState {
    /// Done or cancelled: off the list of what's left to do.
    pub fn is_closed(self) -> bool {
        matches!(self, WorkItemState::Done | WorkItemState::Cancelled)
    }
}

slug_enum! {
    /// Most pressing first, as Plane lists them. The slug is what the
    /// database and the wire use, and the CSS modifier (`priority-urgent`)
    /// that picks its color.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "work_item_priority", rename_all = "lowercase")
    )]
    pub enum Priority {
        Urgent = "urgent" { label: "Urgent" },
        High = "high" { label: "High" },
        Medium = "medium" { label: "Medium" },
        Low = "low" { label: "Low" },
        None = "none" { label: "No priority" },
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkItem {
    pub id: Uuid,
    pub board_id: Uuid,
    /// The todo board it's on.
    pub space_id: Uuid,
    /// Shown as `#<number>`; also how its URL finds it.
    pub number: i32,
    pub title: String,
    /// Markdown.
    pub description: String,
    pub state: WorkItemState,
    pub priority: Priority,
    pub assignee: Option<PublicUser>,
    pub due_on: Option<NaiveDate>,
    /// `None` if they've since deleted their account.
    pub created_by: Option<PublicUser>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// When it went in the trash, if it's there. Only an item opened on its
    /// own page can be; lists leave them out.
    pub trashed_at: Option<DateTime<Utc>>,
    /// How far along its checklist is; the sub-items themselves are
    /// fetched on the item's page (`api::work_items::list_subitems`).
    #[serde(default)]
    pub subitems: SubItemCount,
    /// The cycle it's planned for, one of its todo board's.
    #[serde(default)]
    pub cycle_id: Option<Uuid>,
}

/// How many sub-items an item has, and how many of them are done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubItemCount {
    pub done: i32,
    pub total: i32,
}

/// One line of a work item's checklist: a title and whether it's done, in
/// the order people put them in. It can move to another work item on the
/// same board, or become a work item of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SubItem {
    pub id: Uuid,
    pub title: String,
    pub done: bool,
}

impl SubItem {
    pub const MAX_TITLE: usize = WorkItemInput::MAX_TITLE;
    /// The most one item can have.
    pub const MAX_PER_ITEM: usize = 100;

    /// Checks a sub-item's title, trimmed. The browser and the server both
    /// run it.
    pub fn validate_title(title: &str) -> Result<(), String> {
        check_len(title, Self::MAX_TITLE, "a sub-item")
    }
}

/// One change to a sub-item, saved on its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SubItemChange {
    Title(String),
    Done(bool),
}

impl SubItemChange {
    /// Trims a title.
    pub fn trimmed(self) -> Self {
        match self {
            SubItemChange::Title(title) => SubItemChange::Title(title.trim().to_owned()),
            other => other,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            SubItemChange::Title(title) => SubItem::validate_title(title),
            SubItemChange::Done(_) => Ok(()),
        }
    }

    pub fn apply_to(&self, subitem: &mut SubItem) {
        match self {
            SubItemChange::Title(title) => subitem.title = title.clone(),
            SubItemChange::Done(done) => subitem.done = *done,
        }
    }
}

/// A cycle (a sprint): a stretch of dates on one todo board, and the work
/// items planned for it. Each item is in at most one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cycle {
    pub id: Uuid,
    /// The todo board it's on.
    pub space_id: Uuid,
    pub name: String,
    pub starts_on: NaiveDate,
    /// The last day in it.
    pub ends_on: NaiveDate,
    /// How many items are in it, and how many of those are closed (done or
    /// cancelled). Items in the trash don't count.
    pub items: i32,
    pub closed: i32,
}

/// Where a cycle is, from today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CycleStatus {
    Upcoming,
    Current,
    Completed,
}

impl CycleStatus {
    pub fn label(self) -> &'static str {
        match self {
            CycleStatus::Upcoming => "Upcoming",
            CycleStatus::Current => "Current",
            CycleStatus::Completed => "Completed",
        }
    }

    /// The CSS modifier (`cycle-current`) that picks its color.
    pub fn slug(self) -> &'static str {
        match self {
            CycleStatus::Upcoming => "upcoming",
            CycleStatus::Current => "current",
            CycleStatus::Completed => "completed",
        }
    }
}

impl Cycle {
    pub fn status(&self, today: NaiveDate) -> CycleStatus {
        if today < self.starts_on {
            CycleStatus::Upcoming
        } else if today > self.ends_on {
            CycleStatus::Completed
        } else {
            CycleStatus::Current
        }
    }

    /// "Nov 3 – Nov 16", with the year on the end only if it isn't `today`'s
    /// (and on both if they differ).
    pub fn dates(&self, today: NaiveDate) -> String {
        use chrono::Datelike;
        let (start, end) = (self.starts_on, self.ends_on);
        if start.year() != end.year() {
            format!("{} – {}", start.format("%b %-d, %Y"), end.format("%b %-d, %Y"))
        } else if end.year() != today.year() {
            format!("{} – {}", start.format("%b %-d"), end.format("%b %-d, %Y"))
        } else {
            format!("{} – {}", start.format("%b %-d"), end.format("%b %-d"))
        }
    }

    /// The cycles in the order the todo board lists them: the current ones,
    /// then upcoming (soonest first), then completed (latest first).
    pub fn sorted(mut cycles: Vec<Cycle>, today: NaiveDate) -> Vec<Cycle> {
        let rank = |cycle: &Cycle| match cycle.status(today) {
            CycleStatus::Current => 0,
            CycleStatus::Upcoming => 1,
            CycleStatus::Completed => 2,
        };
        cycles.sort_by(|a, b| {
            rank(a).cmp(&rank(b)).then_with(|| match a.status(today) {
                CycleStatus::Completed => b.ends_on.cmp(&a.ends_on),
                _ => a.starts_on.cmp(&b.starts_on),
            })
        });
        cycles
    }
}

/// A cycle as written: what adding or changing one sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CycleInput {
    pub name: String,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
}

impl CycleInput {
    pub const MAX_NAME: usize = 80;
    /// The longest a cycle can run, in days.
    pub const MAX_DAYS: i64 = 366;
    /// The most one todo board can have.
    pub const MAX_PER_SPACE: usize = 200;

    pub fn trimmed(mut self) -> Self {
        self.name = self.name.trim().to_owned();
        self
    }

    /// Checks a trimmed input. The browser and the server both run it.
    pub fn validate(&self) -> Result<(), String> {
        check_len(&self.name, Self::MAX_NAME, "the name")?;
        if self.ends_on < self.starts_on {
            return Err("a cycle can't end before it starts".into());
        }
        if (self.ends_on - self.starts_on).num_days() >= Self::MAX_DAYS {
            return Err(format!("a cycle can run for at most {} days", Self::MAX_DAYS));
        }
        Ok(())
    }
}

/// A work item in the trash, as the board's trash lists it, to put back or
/// delete for good.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrashedWorkItem {
    pub number: i32,
    pub space_id: Uuid,
    pub title: String,
    pub state: WorkItemState,
    pub trashed_at: DateTime<Utc>,
    /// `None` if they've since deleted their account.
    pub trashed_by: Option<PublicUser>,
}

/// A work item as written: what adding one sends, and what saving the
/// whole thing sends (assistants, and apps from before `WorkItemChange`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkItemInput {
    pub title: String,
    pub description: String,
    pub state: WorkItemState,
    pub priority: Priority,
    /// Must be on the board; the server checks.
    pub assignee_id: Option<Uuid>,
    pub due_on: Option<NaiveDate>,
}

impl WorkItemInput {
    pub const MAX_TITLE: usize = 255;
    pub const MAX_DESCRIPTION: usize = 20_000;

    /// A new item in `state`, with only a title.
    pub fn new(title: String, state: WorkItemState) -> Self {
        Self { title, description: String::new(), state, priority: Priority::None, assignee_id: None, due_on: None }
    }

    /// The same item, as an input to save changes from.
    pub fn from_item(item: &WorkItem) -> Self {
        Self {
            title: item.title.clone(),
            description: item.description.clone(),
            state: item.state,
            priority: item.priority,
            assignee_id: item.assignee.as_ref().map(|user| user.id),
            due_on: item.due_on,
        }
    }

    /// Trims the title and description.
    pub fn trimmed(mut self) -> Self {
        self.title = self.title.trim().to_owned();
        self.description = self.description.trim().to_owned();
        self
    }

    /// Checks a trimmed input. The browser and the server both run it.
    pub fn validate(&self) -> Result<(), String> {
        check_len(&self.title, Self::MAX_TITLE, "the title")?;
        if self.description.chars().count() > Self::MAX_DESCRIPTION {
            return Err(format!("descriptions are at most {} characters", Self::MAX_DESCRIPTION));
        }
        Ok(())
    }
}

/// One field of an item changed, saved on its own so it never touches the
/// rest: two people changing different fields both keep theirs. The
/// description isn't one: it's edited together (`collab::DocOf::WorkItem`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum WorkItemChange {
    Title(String),
    /// Puts it on top of the new state's column.
    State(WorkItemState),
    Priority(Priority),
    /// Must be on the board; the server checks.
    Assignee(Option<Uuid>),
    Due(Option<NaiveDate>),
    /// One of its todo board's cycles, or none; the server checks.
    Cycle(Option<Uuid>),
}

impl WorkItemChange {
    /// Trims a title.
    pub fn trimmed(self) -> Self {
        match self {
            WorkItemChange::Title(title) => WorkItemChange::Title(title.trim().to_owned()),
            other => other,
        }
    }

    /// Checks a trimmed change. The browser and the server both run it.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            WorkItemChange::Title(title) => check_len(title, WorkItemInput::MAX_TITLE, "the title"),
            _ => Ok(()),
        }
    }

    /// `item` with the change made.
    pub fn apply_to(&self, item: &mut WorkItem, assignee: Option<PublicUser>) {
        match self {
            WorkItemChange::Title(title) => item.title = title.clone(),
            WorkItemChange::State(state) => item.state = *state,
            WorkItemChange::Priority(priority) => item.priority = *priority,
            WorkItemChange::Assignee(_) => item.assignee = assignee,
            WorkItemChange::Due(due) => item.due_on = *due,
            WorkItemChange::Cycle(cycle) => item.cycle_id = *cycle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn slugs_round_trip_and_are_the_wire_names() {
        round_trips::<WorkItemState>();
        round_trips::<Priority>();
        serde_is_slug::<WorkItemState>();
        serde_is_slug::<Priority>();
        serializes_as(WorkItemState::InProgress, "\"in_progress\"");
        serializes_as(Priority::None, "\"none\"");
    }

    #[test]
    fn inputs_need_a_title_that_fits() {
        let input = WorkItemInput::new("  Draw the title screen ".into(), WorkItemState::Todo).trimmed();
        assert_eq!(input.title, "Draw the title screen");
        assert!(input.validate().is_ok());
        assert!(WorkItemInput::new("   ".into(), WorkItemState::Todo).trimmed().validate().is_err());
        let long = WorkItemInput::new("x".repeat(WorkItemInput::MAX_TITLE + 1), WorkItemState::Todo);
        assert!(long.validate().is_err());
    }

    #[test]
    fn subitem_titles_are_trimmed_and_checked() {
        let change = SubItemChange::Title("  Export the sprites ".into()).trimmed();
        assert_eq!(change, SubItemChange::Title("Export the sprites".into()));
        assert!(change.validate().is_ok());
        assert!(SubItemChange::Title("  ".into()).trimmed().validate().is_err());
        assert!(SubItem::validate_title(&"x".repeat(SubItem::MAX_TITLE + 1)).is_err());
        let mut subitem = SubItem { id: Uuid::nil(), title: "a".into(), done: false };
        SubItemChange::Done(true).apply_to(&mut subitem);
        assert!(subitem.done);
    }

    fn day(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    fn cycle(name: &str, starts_on: NaiveDate, ends_on: NaiveDate) -> Cycle {
        Cycle { id: Uuid::nil(), space_id: Uuid::nil(), name: name.into(), starts_on, ends_on, items: 0, closed: 0 }
    }

    #[test]
    fn cycles_need_a_name_and_dates_in_order() {
        let input = |name: &str, start, end| CycleInput { name: name.into(), starts_on: start, ends_on: end }.trimmed();
        assert!(input(" Sprint 1 ", day(11, 2), day(11, 15)).validate().is_ok());
        // A one-day cycle is fine; ending before it starts isn't.
        assert!(input("Launch day", day(11, 2), day(11, 2)).validate().is_ok());
        assert!(input("Backwards", day(11, 15), day(11, 2)).validate().is_err());
        assert!(input("  ", day(11, 2), day(11, 15)).validate().is_err());
        let year = NaiveDate::from_ymd_opt(2027, 12, 1).unwrap();
        assert!(input("Forever", day(11, 2), year).validate().is_err());
    }

    #[test]
    fn cycles_know_where_they_are_and_sort_by_it() {
        let today = day(11, 10);
        let done = cycle("Done", day(10, 1), day(10, 14));
        let older = cycle("Older", day(9, 1), day(9, 14));
        let now = cycle("Now", day(11, 2), day(11, 15));
        let next = cycle("Next", day(11, 16), day(11, 29));
        let later = cycle("Later", day(12, 1), day(12, 14));
        assert_eq!(now.status(today), CycleStatus::Current);
        assert_eq!(now.status(day(11, 15)), CycleStatus::Current);
        assert_eq!(next.status(today), CycleStatus::Upcoming);
        assert_eq!(done.status(today), CycleStatus::Completed);
        let sorted = Cycle::sorted(vec![older, later, done, next, now], today);
        let names: Vec<&str> = sorted.iter().map(|cycle| cycle.name.as_str()).collect();
        assert_eq!(names, ["Now", "Next", "Later", "Done", "Older"]);
    }

    #[test]
    fn cycle_dates_leave_out_this_year() {
        let today = day(11, 10);
        assert_eq!(cycle("a", day(11, 2), day(11, 15)).dates(today), "Nov 2 – Nov 15");
        let next_year = NaiveDate::from_ymd_opt(2027, 1, 10).unwrap();
        assert_eq!(cycle("b", day(12, 28), next_year).dates(today), "Dec 28, 2026 – Jan 10, 2027");
        assert_eq!(cycle("c", day(11, 2), day(11, 15)).dates(next_year), "Nov 2 – Nov 15, 2026");
    }
}
