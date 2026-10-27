//! Blocking, reporting and the admin review of reports.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::{slug::slug_enum, user::PublicUser};

slug_enum! {
    /// What a report is about. `Comment` has no Report button yet (comments have
    /// no UI yet) but the server takes it. Serde uses the variant names; the
    /// slugs are the database's.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "report_target", rename_all = "lowercase")
    )]
    pub enum ReportTarget {
        User = "user" { label: "Profile" },
        Post = "post" { label: "Post" },
        Comment = "comment" { label: "Comment" },
        Message = "message" { label: "Message" },
    }
}

slug_enum! {
    /// Why something was reported. The slug is the value a form's <select>
    /// sends, and the database's; serde uses the variant names.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "report_reason", rename_all = "lowercase")
    )]
    pub enum ReportReason {
        Spam = "spam" { label: "Spam or scam" },
        Harassment = "harassment" { label: "Harassment or bullying" },
        Inappropriate = "inappropriate" { label: "Inappropriate or explicit" },
        Impersonation = "impersonation" { label: "Pretending to be someone else" },
        Other = "other" { label: "Something else" },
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
    use crate::models::slug::testing::*;

    #[test]
    fn slugs_round_trip() {
        round_trips::<ReportTarget>();
        round_trips::<ReportReason>();
    }

    #[test]
    fn wire_names_are_unchanged() {
        // Both go over the wire by their Rust names.
        serializes_as(ReportTarget::User, "\"User\"");
        serializes_as(ReportReason::Spam, "\"Spam\"");
        serializes_as(ReportReason::Impersonation, "\"Impersonation\"");
    }

    #[test]
    fn notes() {
        assert_eq!(clean_note("   "), Ok(None));
        assert_eq!(clean_note(" spam link ").unwrap().as_deref(), Some("spam link"));
        assert!(clean_note(&"x".repeat(REPORT_NOTE_MAX + 1)).is_err());
    }
}
