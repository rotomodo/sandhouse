//! The inbox: what happened on your boards (`models::inbox`). Opening it
//! marks what's in it read.

use dioxus::prelude::*;

use crate::models::inbox::InboxFeed;

#[cfg(feature = "server")]
use crate::server::{auth::session::CurrentUser, db, error::OrInternal, state::AppState};
#[cfg(feature = "server")]
use axum::Extension;

/// How many notices the inbox shows.
pub const INBOX_LIMIT: i64 = 50;

/// Your notices, newest first, and the channels piling up.
#[get("/api/inbox", user: CurrentUser, state: Extension<AppState>)]
pub async fn inbox() -> Result<InboxFeed, HttpError> {
    let notices = db::inbox::notices(&state.db, user.0.id, INBOX_LIMIT).await.or_internal()?;
    let channels = db::inbox::busy_channels(&state.db, user.0.id).await.or_internal()?;
    Ok(InboxFeed { notices, channels })
}

/// You've seen them: the inbox's dot goes, and they stop looking new.
#[post("/api/inbox/read", user: CurrentUser, state: Extension<AppState>)]
pub async fn mark_inbox_read() -> Result<(), HttpError> {
    db::inbox::mark_read(&state.db, user.0.id).await.or_internal()
}
