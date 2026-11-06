//! Board history: snapshots of what's in a board's spaces, which its owner
//! can bring the board back to (`api::history`, `backend::history`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::user::PublicUser;

/// How far back an owner sees and restores. Older snapshots are kept
/// (daily ones for good); a paid plan will reach further.
pub const HISTORY_DAYS: i64 = 7;

/// Restores one board may have in an hour.
pub const RESTORES_PER_HOUR: i64 = 10;

/// Why a snapshot was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotKind {
    /// After changes, at most every 15 minutes; kept two weeks.
    Recent,
    /// The first of each day; kept for good.
    Daily,
    /// What a restore replaced, so the restore can be undone; kept like a
    /// daily one.
    BeforeRestore,
}

impl SnapshotKind {
    pub fn slug(self) -> &'static str {
        match self {
            SnapshotKind::Recent => "recent",
            SnapshotKind::Daily => "daily",
            SnapshotKind::BeforeRestore => "before_restore",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "recent" => Some(SnapshotKind::Recent),
            "daily" => Some(SnapshotKind::Daily),
            "before_restore" => Some(SnapshotKind::BeforeRestore),
            _ => None,
        }
    }

    /// Kept for good, rather than two weeks.
    pub fn kept_for_good(self) -> bool {
        match self {
            SnapshotKind::Recent => false,
            SnapshotKind::Daily | SnapshotKind::BeforeRestore => true,
        }
    }
}

/// A snapshot, as the board's history lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardSnapshot {
    pub id: Uuid,
    pub kind: SnapshotKind,
    pub taken_at: DateTime<Utc>,
    /// How many things (rows: pages, cards, work items, …) it holds.
    pub row_count: i32,
    /// For `BeforeRestore`: who restored, and the time they went back to.
    pub by: Option<PublicUser>,
    pub restored_to_at: Option<DateTime<Utc>>,
}
