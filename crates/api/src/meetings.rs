//! A board's meetings. Every member can see them and say whether they're
//! going, viewers too; collaborators and up schedule and change them (and
//! skip one time of a series, or stop it repeating); whoever scheduled one,
//! and editors and up, cancel it.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use models::meeting::{Answer, BoardMeetings, MeetingInput};

#[cfg(feature = "server")]
use crate::boards::ensure_member;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db,
    error::OrInternal,
    state::AppState,
};
#[cfg(feature = "server")]
use models::user::PublicUser;

/// The most occurrences the meetings page lists.
pub const LIST_LIMIT: i64 = 100;

/// The board's meetings on now or coming up, with who's going to each.
#[get("/api/boards/{board}/meetings", user: BoardUser, state: Extension<AppState>)]
pub async fn board_meetings(board: Uuid) -> Result<BoardMeetings, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let mut found = db::meetings::upcoming(&state.db, board, LIST_LIMIT).await.or_internal()?;
    found.you = Some(PublicUser::from(user.0));
    Ok(found)
}

/// Schedules a meeting, tells the board, and returns its id.
#[post("/api/boards/{board}/meetings", user: BoardUser, state: Extension<AppState>)]
pub async fn create_meeting(board: Uuid, input: MeetingInput) -> Result<Uuid, HttpError> {
    Ok(actions::meetings::create(&Actor::app(&state, &user), board, input).await?)
}

/// Changes a meeting: all of it, every time it happens.
#[post("/api/boards/{board}/meetings/{meeting}", user: BoardUser, state: Extension<AppState>)]
pub async fn update_meeting(board: Uuid, meeting: Uuid, input: MeetingInput) -> Result<(), HttpError> {
    Ok(actions::meetings::update(&Actor::app(&state, &user), board, meeting, input).await?)
}

/// Calls off one time of a series, keeping the rest.
#[post("/api/boards/{board}/meetings/{meeting}/skip", user: BoardUser, state: Extension<AppState>)]
pub async fn skip_meeting(board: Uuid, meeting: Uuid, occurs_at: DateTime<Utc>) -> Result<(), HttpError> {
    Ok(actions::meetings::skip(&Actor::app(&state, &user), board, meeting, occurs_at).await?)
}

/// Stops a series after the time at `last`.
#[post("/api/boards/{board}/meetings/{meeting}/stop", user: BoardUser, state: Extension<AppState>)]
pub async fn stop_meeting(board: Uuid, meeting: Uuid, last: DateTime<Utc>) -> Result<(), HttpError> {
    Ok(actions::meetings::stop(&Actor::app(&state, &user), board, meeting, last).await?)
}

/// Cancels a meeting, every time it happens: your own, or anyone's if your
/// role may delete things.
#[post("/api/boards/{board}/meetings/{meeting}/cancel", user: BoardUser, state: Extension<AppState>)]
pub async fn cancel_meeting(board: Uuid, meeting: Uuid) -> Result<(), HttpError> {
    Ok(actions::meetings::cancel(&Actor::app(&state, &user), board, meeting).await?)
}

/// Whether you're going to one time of a meeting; `None` takes your answer
/// back.
#[post("/api/boards/{board}/meetings/{meeting}/answer", user: BoardUser, state: Extension<AppState>)]
pub async fn answer_meeting(
    board: Uuid,
    meeting: Uuid,
    occurs_at: DateTime<Utc>,
    answer: Option<Answer>,
) -> Result<(), HttpError> {
    Ok(actions::meetings::answer(&Actor::app(&state, &user), board, meeting, occurs_at, answer).await?)
}
