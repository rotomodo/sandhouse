//! Work items, Plane style: something to do on a todo board (a space), with
//! a state, a priority, maybe someone on it and a due date. Numbered per
//! board (#1, #2, …) across its todo boards, never reused. Members who can
//! edit add, change and reorder them; editors trash them. Each state's
//! items are in the order people dragged them into; new ones go on top.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{post::check_len, user::PublicUser};

/// Plane's default states, one from each of its state groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(
    feature = "server",
    derive(sqlx::Type),
    sqlx(type_name = "work_item_state", rename_all = "snake_case")
)]
pub enum WorkItemState {
    Backlog,
    Todo,
    InProgress,
    Done,
    Cancelled,
}

impl WorkItemState {
    /// In board order: the list's groups and the kanban's columns.
    pub const ALL: [WorkItemState; 5] = [
        WorkItemState::Backlog,
        WorkItemState::Todo,
        WorkItemState::InProgress,
        WorkItemState::Done,
        WorkItemState::Cancelled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WorkItemState::Backlog => "Backlog",
            WorkItemState::Todo => "Todo",
            WorkItemState::InProgress => "In Progress",
            WorkItemState::Done => "Done",
            WorkItemState::Cancelled => "Cancelled",
        }
    }

    /// What the database and the wire use; also the CSS modifier
    /// (`state-in_progress`) that picks its color.
    pub fn slug(self) -> &'static str {
        match self {
            WorkItemState::Backlog => "backlog",
            WorkItemState::Todo => "todo",
            WorkItemState::InProgress => "in_progress",
            WorkItemState::Done => "done",
            WorkItemState::Cancelled => "cancelled",
        }
    }

    pub fn from_slug(slug: &str) -> Option<WorkItemState> {
        WorkItemState::ALL.into_iter().find(|state| state.slug() == slug)
    }

    /// Done or cancelled: off the list of what's left to do.
    pub fn is_closed(self) -> bool {
        matches!(self, WorkItemState::Done | WorkItemState::Cancelled)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(
    feature = "server",
    derive(sqlx::Type),
    sqlx(type_name = "work_item_priority", rename_all = "lowercase")
)]
pub enum Priority {
    Urgent,
    High,
    Medium,
    Low,
    None,
}

impl Priority {
    /// Most pressing first, as Plane lists them.
    pub const ALL: [Priority; 5] = [Priority::Urgent, Priority::High, Priority::Medium, Priority::Low, Priority::None];

    pub fn label(self) -> &'static str {
        match self {
            Priority::Urgent => "Urgent",
            Priority::High => "High",
            Priority::Medium => "Medium",
            Priority::Low => "Low",
            Priority::None => "No priority",
        }
    }

    /// What the database and the wire use; also the CSS modifier
    /// (`priority-urgent`) that picks its color.
    pub fn slug(self) -> &'static str {
        match self {
            Priority::Urgent => "urgent",
            Priority::High => "high",
            Priority::Medium => "medium",
            Priority::Low => "low",
            Priority::None => "none",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Priority> {
        Priority::ALL.into_iter().find(|priority| priority.slug() == slug)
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

/// A work item as written: what adding one sends, and what saving a change
/// sends (the whole thing, as changed).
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_round_trip() {
        for state in WorkItemState::ALL {
            assert_eq!(WorkItemState::from_slug(state.slug()), Some(state));
        }
        for priority in Priority::ALL {
            assert_eq!(Priority::from_slug(priority.slug()), Some(priority));
        }
        assert_eq!(WorkItemState::from_slug("nope"), None);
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
