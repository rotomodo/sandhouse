//! Public profiles, which anyone can see, signed in or not.

use dioxus::prelude::*;

use crate::models::user::Profile;

#[cfg(feature = "server")]
use crate::server::{auth::session::MaybeUser, db, error::OrInternal, state::AppState};
#[cfg(feature = "server")]
use axum::Extension;

/// Someone's public profile, by username or id. `None` if there's no such
/// user, they're suspended, or they've blocked you.
#[get("/api/profiles/{handle}", user: MaybeUser, state: Extension<AppState>)]
pub async fn profile(handle: String) -> Result<Option<Profile>, HttpError> {
    // Longer than any username or id, so not worth a query.
    const MAX_HANDLE: usize = 64;

    let handle = handle.trim();
    if handle.is_empty() || handle.len() > MAX_HANDLE {
        return Ok(None);
    }
    let Some(profile) = db::users::find_profile(&state.db, handle).await.or_internal()? else {
        return Ok(None);
    };
    if let Some(viewer) = user.0 {
        let blocked_me = db::blocks::has_blocked(&state.db, profile.user.id, viewer.id).await.or_internal()?;
        if blocked_me {
            return Ok(None);
        }
    }
    Ok(Some(profile))
}
