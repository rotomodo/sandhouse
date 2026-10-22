//! A board's meetings. Every member can see them and say whether they're
//! going, viewers too; collaborators and up schedule and change them (and
//! skip one time of a series, or stop it repeating); whoever scheduled one,
//! and editors and up, cancel it.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::meeting::{Answer, BoardMeetings, MeetingInput};

#[cfg(feature = "server")]
use crate::{
    api::boards::{ensure_can, ensure_member},
    models::{board::Permission, user::PublicUser},
    server::{
        auth::session::CurrentUser,
        db,
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// The most occurrences the meetings page lists.
pub const LIST_LIMIT: i64 = 100;

/// The board's meetings on now or coming up, with who's going to each.
#[get("/api/boards/{board}/meetings", user: CurrentUser, state: Extension<AppState>)]
pub async fn board_meetings(board: Uuid) -> Result<BoardMeetings, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let mut found = db::meetings::upcoming(&state.db, board, LIST_LIMIT).await.or_internal()?;
    found.you = Some(PublicUser::from(user.0));
    Ok(found)
}

/// Schedules a meeting, tells the board, and returns its id.
#[post("/api/boards/{board}/meetings", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_meeting(board: Uuid, input: MeetingInput) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    ensure_can(&state, board, user.0.id, Permission::Meetings).await?;
    let input = input.cleaned();
    input.validate_new(Utc::now()).map_err(bad_request)?;
    ensure_time_zone(&state, &input.time_zone).await?;
    let id = db::meetings::create(&state.db, board, user.0.id, &input).await.or_internal()?;
    id.or_bad_request("that's not one of the board's voice channels")
}

/// Changes a meeting: all of it, every time it happens.
#[post("/api/boards/{board}/meetings/{meeting}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_meeting(board: Uuid, meeting: Uuid, input: MeetingInput) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Meetings).await?;
    let input = input.cleaned();
    input.validate().map_err(bad_request)?;
    ensure_time_zone(&state, &input.time_zone).await?;
    db::meetings::find(&state.db, board, meeting).await.or_internal()?.or_not_found("no such meeting")?;
    let updated = db::meetings::update(&state.db, board, meeting, &input).await.or_internal()?;
    updated.or_bad_request("that's not one of the board's voice channels")
}

/// Calls off one time of a series, keeping the rest.
#[post("/api/boards/{board}/meetings/{meeting}/skip", user: CurrentUser, state: Extension<AppState>)]
pub async fn skip_meeting(board: Uuid, meeting: Uuid, occurs_at: DateTime<Utc>) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Meetings).await?;
    let skipped = db::meetings::skip(&state.db, board, meeting, occurs_at).await.or_internal()?;
    skipped.or_not_found("no such meeting, or it doesn't happen then")
}

/// Stops a series after the time at `last`.
#[post("/api/boards/{board}/meetings/{meeting}/stop", user: CurrentUser, state: Extension<AppState>)]
pub async fn stop_meeting(board: Uuid, meeting: Uuid, last: DateTime<Utc>) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Meetings).await?;
    let stopped = db::meetings::stop_after(&state.db, board, meeting, last).await.or_internal()?;
    stopped.or_not_found("no such meeting, or it doesn't happen then")
}

/// Cancels a meeting, every time it happens: your own, or anyone's if your
/// role may delete things.
#[post("/api/boards/{board}/meetings/{meeting}/cancel", user: CurrentUser, state: Extension<AppState>)]
pub async fn cancel_meeting(board: Uuid, meeting: Uuid) -> Result<(), HttpError> {
    let access = ensure_member(&state, board, user.0.id).await?;
    let found = db::meetings::find(&state.db, board, meeting).await.or_internal()?;
    let found = found.or_not_found("no such meeting")?;
    found.cancellable_by(user.0.id, &access).or_forbidden("only whoever scheduled it, or someone whose role can delete things, can cancel it")?;
    let cancelled = db::meetings::cancel(&state.db, board, meeting).await.or_internal()?;
    cancelled.or_not_found("no such meeting")
}

/// Whether you're going to one time of a meeting; `None` takes your answer
/// back.
#[post("/api/boards/{board}/meetings/{meeting}/answer", user: CurrentUser, state: Extension<AppState>)]
pub async fn answer_meeting(
    board: Uuid,
    meeting: Uuid,
    occurs_at: DateTime<Utc>,
    answer: Option<Answer>,
) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let answered = db::meetings::answer(&state.db, board, meeting, occurs_at, user.0.id, answer).await.or_internal()?;
    answered.or_not_found("that meeting isn't on then, or it's over")
}

#[cfg(feature = "server")]
async fn ensure_time_zone(state: &AppState, name: &str) -> Result<(), HttpError> {
    let known = db::meetings::is_time_zone(&state.db, name).await.or_internal()?;
    known.or_bad_request("that's not a time zone we know")
}
