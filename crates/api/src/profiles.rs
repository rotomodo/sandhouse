//! Public profiles, which anyone can see, signed in or not.

use dioxus::prelude::*;

use models::user::Profile;

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{auth::session::MaybeUser, db, error::OrInternal, state::AppState};

/// Someone's public profile, by username or id. `None` if there's no such
/// user, they're suspended, or they've blocked you.
#[get("/api/profiles/{handle}", user: MaybeUser, state: Extension<AppState>)]
pub async fn profile(handle: String) -> Result<Option<Profile>, HttpError> {
    let Some(handle) = models::user::profile_handle(&handle) else {
        return Ok(None);
    };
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
