//! Blocking people and reporting things. What a block stops is enforced
//! where each action happens (messages, friends, comments, responses,
//! boards) through `ensure_not_blocked`, and in the queries that show posts
//! and people.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::{
    safety::{ReportReason, ReportTarget},
    user::PublicUser,
};

#[cfg(feature = "server")]
use crate::{
    models::safety::{REPORTS_PER_HOUR, clean_note},
    server::{
        auth::session::{CurrentUser, MaybeUser},
        db,
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// Blocks someone. They aren't told; they just can't reach you anymore.
#[post("/api/blocks/{other}", user: CurrentUser, state: Extension<AppState>)]
pub async fn block_user(other: Uuid) -> Result<(), HttpError> {
    (other != user.0.id).or_bad_request("that's you")?;
    let exists = db::users::find_by_id(&state.db, other).await.or_internal()?.is_some();
    exists.or_not_found("no such user")?;
    db::blocks::block(&state.db, user.0.id, other).await.or_internal()?;
    tracing::info!(user_id = %user.0.id, "blocked someone");
    Ok(())
}

#[post("/api/blocks/{other}/remove", user: CurrentUser, state: Extension<AppState>)]
pub async fn unblock_user(other: Uuid) -> Result<(), HttpError> {
    db::blocks::unblock(&state.db, user.0.id, other).await.or_internal()
}

/// Whether you've blocked them; `false` when signed out.
#[get("/api/blocks/{other}", user: MaybeUser, state: Extension<AppState>)]
pub async fn has_blocked(other: Uuid) -> Result<bool, HttpError> {
    match user.0 {
        Some(user) => db::blocks::has_blocked(&state.db, user.id, other).await.or_internal(),
        None => Ok(false),
    }
}

/// Everyone you've blocked, for the Account page.
#[get("/api/blocks", user: CurrentUser, state: Extension<AppState>)]
pub async fn blocked_users() -> Result<Vec<PublicUser>, HttpError> {
    db::blocks::list(&state.db, user.0.id).await.or_internal()
}

/// Reports a profile, post, comment or message to the admins. Reporting the
/// same thing again replaces your earlier report.
#[post("/api/reports", user: CurrentUser, state: Extension<AppState>)]
pub async fn report(kind: ReportTarget, target: Uuid, reason: ReportReason, note: String) -> Result<(), HttpError> {
    let note = clean_note(&note).map_err(bad_request)?;
    let recent = db::reports::filed_last_hour(&state.db, user.0.id).await.or_internal()?;
    if recent >= REPORTS_PER_HOUR {
        return Err(HttpError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "that's a lot of reports for one hour; try again later",
        ));
    }

    let found = db::reports::target(&state.db, user.0.id, kind, target).await.or_internal()?;
    let found = found.or_not_found("couldn't find that to report")?;
    (found.subject != user.0.id).or_bad_request("you can't report yourself")?;
    db::reports::create(&state.db, user.0.id, kind, target, &found, reason, note.as_deref())
        .await
        .or_internal()?;
    tracing::info!(user_id = %user.0.id, ?kind, %target, "filed a report");
    Ok(())
}

/// 403 if either of the two has blocked the other, for actions that would
/// reach the other person. The message doesn't say who blocked whom.
#[cfg(feature = "server")]
pub(crate) async fn ensure_not_blocked(state: &AppState, me: Uuid, other: Uuid) -> Result<(), HttpError> {
    let blocked = db::blocks::between(&state.db, me, other).await.or_internal()?;
    if blocked {
        return Err(HttpError::new(StatusCode::FORBIDDEN, "you can't interact with this person"));
    }
    Ok(())
}
