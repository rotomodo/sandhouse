//! Blocking, reporting and the admin review of reports.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::user::PublicUser;

/// What a report is about. `Comment` has no Report button yet (comments have
/// no UI yet) but the server takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "server",
    derive(sqlx::Type),
    sqlx(type_name = "report_target", rename_all = "lowercase")
)]
pub enum ReportTarget {
    User,
    Post,
    Comment,
    Message,
}

impl ReportTarget {
    pub fn label(self) -> &'static str {
        match self {
            Self::User => "Profile",
            Self::Post => "Post",
            Self::Comment => "Comment",
            Self::Message => "Message",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "server",
    derive(sqlx::Type),
    sqlx(type_name = "report_reason", rename_all = "lowercase")
)]
pub enum ReportReason {
    Spam,
    Harassment,
    Inappropriate,
    Impersonation,
    Other,
}

impl ReportReason {
    pub const ALL: [ReportReason; 5] =
        [Self::Spam, Self::Harassment, Self::Inappropriate, Self::Impersonation, Self::Other];

    pub fn label(self) -> &'static str {
        match self {
            Self::Spam => "Spam or scam",
            Self::Harassment => "Harassment or bullying",
            Self::Inappropriate => "Inappropriate or explicit",
            Self::Impersonation => "Pretending to be someone else",
            Self::Other => "Something else",
        }
    }

    /// The value a form's <select> sends.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Spam => "spam",
            Self::Harassment => "harassment",
            Self::Inappropriate => "inappropriate",
            Self::Impersonation => "impersonation",
            Self::Other => "other",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.slug() == slug)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "server",
    derive(sqlx::Type),
    sqlx(type_name = "report_status", rename_all = "lowercase")
)]
pub enum ReportStatus {
    Open,
    Dismissed,
    Actioned,
}

/// The longest note a reporter can add.
pub const REPORT_NOTE_MAX: usize = 1000;
/// Reports one person can file per hour, to keep the queue usable.
pub const REPORTS_PER_HOUR: i64 = 20;

/// Checks a reporter's note; blank becomes `None`.
pub fn clean_note(note: &str) -> Result<Option<String>, String> {
    let note = note.trim();
    if note.chars().count() > REPORT_NOTE_MAX {
        return Err(format!("notes are at most {REPORT_NOTE_MAX} characters"));
    }
    Ok(Some(note.to_owned()).filter(|note| !note.is_empty()))
}

/// One open report, as the admin page lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReportView {
    pub id: Uuid,
    pub target_kind: ReportTarget,
    pub target_id: Uuid,
    pub reason: ReportReason,
    pub note: Option<String>,
    /// The reported text as it was when reported.
    pub excerpt: String,
    pub reporter: PublicUser,
    /// Whose content it is; `None` if that account is gone.
    pub subject: Option<PublicUser>,
    pub subject_suspended: bool,
    /// How many people have reported the same thing, this report included.
    pub same_target_count: i64,
    pub created_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_slugs_round_trip() {
        for reason in ReportReason::ALL {
            assert_eq!(ReportReason::from_slug(reason.slug()), Some(reason));
        }
        assert_eq!(ReportReason::from_slug("<b>"), None);
    }

    #[test]
    fn notes() {
        assert_eq!(clean_note("   "), Ok(None));
        assert_eq!(clean_note(" spam link ").unwrap().as_deref(), Some("spam link"));
        assert!(clean_note(&"x".repeat(REPORT_NOTE_MAX + 1)).is_err());
    }
}
