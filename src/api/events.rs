//! The browser's half of the activity log: which posts and people it showed
//! and which were opened. Everything else is logged by the server where it
//! happens.

use dioxus::prelude::*;

use crate::models::event::EventInput;

#[cfg(feature = "server")]
use crate::server::{
    auth::session::MaybeUser,
    db,
    error::{OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// Stores a batch of events for the signed-in user. Signed out, it's a
/// no-op: only signed-in activity is logged (see the privacy policy).
#[post("/api/events", user: MaybeUser, state: Extension<AppState>)]
pub async fn log_events(events: Vec<EventInput>) -> Result<(), HttpError> {
    let Some(user) = user.0 else {
        return Ok(());
    };
    if events.len() > EventInput::MAX_BATCH {
        return Err(bad_request(format!("at most {} events at a time", EventInput::MAX_BATCH)));
    }
    for event in &events {
        event.validate().map_err(bad_request)?;
    }
    if !events.is_empty() {
        db::events::record(&state.db, user.id, &events).await.or_internal()?;
    }
    Ok(())
}
