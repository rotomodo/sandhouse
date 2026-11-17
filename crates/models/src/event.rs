//! Activity events: what people are shown and what they do with it, for
//! recommendations to learn from. See migrations/*_events.sql.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::text::Invalid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "event_kind", rename_all = "lowercase"))]
pub enum EventKind {
    /// A post or person was shown.
    Impression,
    /// And clicked into.
    Open,
    Like,
    Respond,
    /// A post's author accepted a response; the subject is the responder.
    Accept,
    Decline,
}

impl EventKind {
    /// What the browser may report. The rest are logged by the server where
    /// they happen, so they can't be made up.
    pub fn reportable_by_browser(self) -> bool {
        matches!(self, Self::Impression | Self::Open)
    }
}

/// Where on the site an event happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "event_surface", rename_all = "lowercase"))]
pub enum Surface {
    Feed,
    Search,
    Similar,
    Recommended,
    People,
    Responses,
}

/// One event as the browser reports it; the server adds who and when.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventInput {
    pub kind: EventKind,
    pub post_id: Option<Uuid>,
    /// A person shown or opened, on the people surfaces.
    pub subject_id: Option<Uuid>,
    pub surface: Surface,
    /// 0-based rank in the list it was shown in.
    pub position: Option<i16>,
}

impl EventInput {
    /// Events per `log_events` call; the browser batches up to this.
    pub const MAX_BATCH: usize = 100;

    pub fn validate(&self) -> Result<(), Invalid> {
        if !self.kind.reportable_by_browser() {
            return Err("only impressions and opens are reported by the browser".into());
        }
        if self.post_id.is_none() && self.subject_id.is_none() {
            return Err("an event needs a post or a person".into());
        }
        if self.position.is_some_and(|p| p < 0) {
            return Err("positions start at 0".into());
        }
        Ok(())
    }

    /// Checks a batch for `log_events`: not too many, each valid.
    pub fn validate_batch(events: &[EventInput]) -> Result<(), Invalid> {
        if events.len() > Self::MAX_BATCH {
            return Err(Invalid(format!("at most {} events at a time", Self::MAX_BATCH)));
        }
        events.iter().try_for_each(EventInput::validate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: EventKind) -> EventInput {
        EventInput { kind, post_id: Some(Uuid::nil()), subject_id: None, surface: Surface::Feed, position: Some(0) }
    }

    #[test]
    fn browser_reports_only_views() {
        assert!(event(EventKind::Impression).validate().is_ok());
        assert!(event(EventKind::Open).validate().is_ok());
        assert!(event(EventKind::Like).validate().is_err());
        assert!(event(EventKind::Accept).validate().is_err());
    }

    #[test]
    fn needs_a_target() {
        let mut e = event(EventKind::Open);
        e.post_id = None;
        assert!(e.validate().is_err());
        e.subject_id = Some(Uuid::nil());
        assert!(e.validate().is_ok());
        e.position = Some(-1);
        assert!(e.validate().is_err());
    }
}
