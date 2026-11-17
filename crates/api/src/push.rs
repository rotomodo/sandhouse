//! Notifications outside the app (`backend::push`): the iOS app's device
//! token, and what the desktop apps show.

use dioxus::prelude::*;

use models::push::PushFeed;

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use axum_extra::extract::CookieJar;
#[cfg(feature = "server")]
use backend::{
    auth::session::{self, CurrentUser, SESSION_COOKIE},
    db,
    error::{OrInternal, bad_request},
    push,
    state::AppState,
};
#[cfg(feature = "server")]
use models::push::{normalize_device_token, validate_device_token};

/// How far back a desktop app's first look after a while goes, in minutes:
/// anything older isn't news.
#[cfg(feature = "server")]
const RECENT_MINUTES: i32 = 10;

/// Pushes to this iOS device (`token`, APNs' device token in hex) for as
/// long as this sign-in lasts. `sandbox` for a development build, whose
/// token only APNs' sandbox takes.
#[post("/api/push/devices", user: CurrentUser, state: Extension<AppState>, jar: CookieJar)]
pub async fn register_device(token: String, sandbox: bool) -> Result<(), HttpError> {
    let token = normalize_device_token(&token);
    validate_device_token(&token).map_err(bad_request)?;
    // CurrentUser already found this cookie's session, so it's there.
    let session = jar.get(SESSION_COOKIE).map(|c| session::hash_token(c.value())).unwrap_or_default();
    db::push::register_device(&state.db, &token, user.0.id, &session, sandbox).await.or_internal()
}

/// Stops pushing to this device: notifications were turned off in the app.
/// Only your own; someone else's token is left alone.
#[post("/api/push/devices/forget", user: CurrentUser, state: Extension<AppState>)]
pub async fn forget_device(token: String) -> Result<(), HttpError> {
    db::push::forget_own_device(&state.db, &normalize_device_token(&token), user.0.id).await.or_internal()
}

/// What's new after `after` (the last `cursor` this app had), read or not
/// in the meantime left out; with no `after`, nothing yet, and where to
/// start from. Asked whenever the gateway says the badge counts changed.
#[get("/api/push/recent?after", user: CurrentUser, state: Extension<AppState>)]
pub async fn recent(after: Option<i64>) -> Result<PushFeed, HttpError> {
    let me = user.0.id;
    let Some(after) = after else {
        return Ok(PushFeed { cursor: db::push::latest_id(&state.db, me).await.or_internal()?, notices: Vec::new() });
    };
    let rows = db::push::recent(&state.db, me, after, RECENT_MINUTES).await.or_internal()?;
    let cursor = rows.iter().map(|row| row.id).max().unwrap_or(after);
    let notices = rows.iter().filter(|row| !row.read).filter_map(push::render).collect();
    Ok(PushFeed { cursor, notices })
}
