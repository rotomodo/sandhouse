//! Work items, Plane style: something to do on a todo board (a space), with
//! a state, a priority, maybe someone on it and a due date. Numbered per
//! board (#1, #2, …) across its todo boards, never reused. Members who can
//! edit add, change and reorder them; editors trash them. Each state's
//! items are in the order people dragged them into; new ones go on top.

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
}
