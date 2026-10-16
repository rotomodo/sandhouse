//! Friends: ask, accept, and remove. Each takes the other person's id and
//! returns where you stand with them now.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::friend::{FriendLists, Friendship};

#[cfg(feature = "server")]
use crate::api::safety::ensure_not_blocked;
#[cfg(feature = "server")]
use crate::server::{
    auth::session::{CurrentUser, MaybeUser},
    db,
    error::OrInternal,
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// Your friends, and requests both ways.
#[get("/api/friends", user: CurrentUser, state: Extension<AppState>)]
pub async fn friends() -> Result<FriendLists, HttpError> {
    db::friends::list(&state.db, user.0.id).await.or_internal()
}

/// Where you stand with someone; `None` when signed out or it's you.
#[get("/api/friends/{other}", user: MaybeUser, state: Extension<AppState>)]
pub async fn friendship(other: Uuid) -> Result<Option<Friendship>, HttpError> {
    match user.0 {
        Some(user) if user.id != other => db::friends::status(&state.db, user.id, other).await.or_internal().map(Some),
        _ => Ok(None),
    }
}

/// Sends a friend request, or accepts theirs if they'd already sent one.
#[post("/api/friends/{other}/request", user: CurrentUser, state: Extension<AppState>)]
pub async fn add_friend(other: Uuid) -> Result<Friendship, HttpError> {
    user.require_verified()?;
    (other != user.0.id).or_bad_request("that's you")?;
    let exists = db::users::find_by_id(&state.db, other).await.or_internal()?.is_some();
    exists.or_not_found("no such user")?;
    ensure_not_blocked(&state, user.0.id, other).await?;
    db::friends::request(&state.db, user.0.id, other).await.or_internal()
}

#[post("/api/friends/{other}/accept", user: CurrentUser, state: Extension<AppState>)]
pub async fn accept_friend(other: Uuid) -> Result<Friendship, HttpError> {
    ensure_not_blocked(&state, user.0.id, other).await?;
    let accepted = db::friends::accept(&state.db, user.0.id, other).await.or_internal()?;
    accepted.or_not_found("no friend request from them")?;
    Ok(Friendship::Friends)
}

/// Unfriends, cancels your request, or declines theirs.
#[post("/api/friends/{other}/remove", user: CurrentUser, state: Extension<AppState>)]
pub async fn remove_friend(other: Uuid) -> Result<Friendship, HttpError> {
    db::friends::remove(&state.db, user.0.id, other).await.or_internal()?;
    Ok(Friendship::None)
}
