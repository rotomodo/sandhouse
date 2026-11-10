//! What the server does to a space document that a device can't do on its
//! own copy (`api::space_docs`): deleting it for good, copying it, and its
//! history. Edits, moves and the trash go with the board's sync
//! (`crate::sync::PushDoc`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::user::PublicUser;

/// One of those, on one document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocAction {
    /// Deletes it, in the trash, for good, with what's under it.
    Delete,
    /// Copies it beside itself as "Copy of …", or with its title into
    /// `into` (a quiz into another deck, anything into a folder), in that
    /// one's space. Answers the copy's id.
    Duplicate { into: Option<Uuid> },
    /// Puts it back to how it read at a version of its history, as a new
    /// edit.
    RestoreVersion(Uuid),
}

/// One stretch of someone's editing, as a document's history lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub id: Uuid,
    /// The document's title then.
    pub title: String,
    /// `None` if they've since deleted their account.
    pub edited_by: Option<PublicUser>,
    pub created_at: DateTime<Utc>,
    /// Its last save.
    pub updated_at: DateTime<Utc>,
}

/// A document as it read at one version, and at the one before (`None`
/// for the first).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VersionView {
    pub version: Version,
    pub value: Value,
    pub before: Option<Value>,
}
