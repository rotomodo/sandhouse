//! Invites from outside the app (`models::invite`, `backend::invites`):
//! copy a new link, email one, and, for whoever opens `/invite/<code>`,
//! see where it leads and join. Inviting someone already on SandHouse is
//! `boards::invite_to_board`.

use dioxus::prelude::*;
use uuid::Uuid;

use models::invite::{InviteLink, InvitePreview};

#[cfg(feature = "server")]
use crate::boards::ensure_can;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    auth::session::{CurrentUser, MaybeUser, hash_token},
    db::{self, boards::invite_links::Redeemed},
    error::{Found, OrInternal, bad_request},
    invites::{self, EMAILS_PER_HOUR, LINKS_PER_HOUR},
    state::AppState,
};
#[cfg(feature = "server")]
use models::{
    board::Permission,
    invite::{is_code, validate_email},
};

/// What's said of a link that doesn't work.
#[cfg(feature = "server")]
const DEAD: &str = "this invite has expired or was already used";

/// A new link onto the board, for anyone to use for a week: for members
/// whose role lets them invite.
#[post("/api/boards/{id}/invite-links", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_invite_link(id: Uuid) -> Result<InviteLink, HttpError> {
    user.require_verified()?;
    ensure_can(&state, id, user.0.id, Permission::Invite).await?;
    capped(&state, "invite_links", user.0.id, LINKS_PER_HOUR, "invite links").await?;
    invites::link(&state, id, user.0.id).await.or_internal()
}

/// Emails a link onto the board that works once, to anyone, on SandHouse
/// or not.
#[post("/api/boards/{id}/invite-emails", user: CurrentUser, state: Extension<AppState>)]
pub async fn invite_by_email(id: Uuid, email: String) -> Result<(), HttpError> {
    user.require_verified()?;
    let email = validate_email(&email).map_err(|err| bad_request(err.message()))?;
    ensure_can(&state, id, user.0.id, Permission::Invite).await?;
    capped(&state, "invite_emails", user.0.id, EMAILS_PER_HOUR, "invite emails").await?;
    invites::email(&state, id, &user.0, email).await.or_internal()
}

/// 429 once `user` has done `bucket` `max` times this hour.
#[cfg(feature = "server")]
async fn capped(state: &AppState, bucket: &str, user: Uuid, max: i64, what: &str) -> Result<(), HttpError> {
    let allowed = db::rate_limits::allow(&state.db, bucket, &user.to_string(), max).await.or_internal()?;
    allowed.then_some(()).ok_or_else(|| {
        HttpError::new(StatusCode::TOO_MANY_REQUESTS, format!("that's a lot of {what} for one hour; try again later"))
    })
}

/// Where a link leads, for anyone who has it, signed in or not.
#[get("/api/invites/{code}", user: MaybeUser, state: Extension<AppState>)]
pub async fn invite_preview(code: String) -> Result<InvitePreview, HttpError> {
    is_code(&code).or_not_found(DEAD)?;
    let viewer = user.0.map(|user| user.id);
    db::boards::invite_links::preview(&state.db, &hash_token(&code), viewer).await.found_or(DEAD)
}

/// Joins the board a link leads onto; returns which. Already on it, that's
/// where you go, and the link isn't used up.
#[post("/api/invites/{code}/join", user: CurrentUser, state: Extension<AppState>)]
pub async fn join_by_invite(code: String) -> Result<Uuid, HttpError> {
    is_code(&code).or_not_found(DEAD)?;
    match db::boards::invite_links::redeem(&state.db, &hash_token(&code), user.0.id).await.or_internal()? {
        Redeemed::Joined(board) => Ok(board),
        Redeemed::Dead => Err(HttpError::new(StatusCode::NOT_FOUND, DEAD)),
        Redeemed::Blocked => Err(HttpError::new(StatusCode::FORBIDDEN, "you can't join this board")),
    }
}
