//! A board's meetings (`api::meetings`, MCP's meeting tools). Every member
//! can say whether they're going, viewers too; scheduling, changing,
//! skipping one time and stopping a series take `meetings.schedule`;
//! cancelling is for whoever scheduled it, or a role that may delete.
//!
//! Answering and cancelling your own aren't role permissions in the app,
//! so through MCP they need only what any change does (`mcp.write`, a
//! verified email): see `any_member`.

use std::borrow::Cow;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, Via, invalid};
use crate::db;
use models::{
    board::{Access, Permission},
    meeting::{Answer, Meeting, MeetingInput},
};

/// Schedules a meeting, tells the board, and returns its id.
pub async fn create(actor: &Actor<'_>, board: Uuid, input: MeetingInput) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.board(board, Need::Write(Permission::Meetings)).await?;
    let input = input.cleaned();
    input.validate_new(Utc::now()).map_err(invalid)?;
    ensure_time_zone(actor, &input.time_zone).await?;
    db::meetings::create(&actor.state.db, board, actor.user, &input).await?.ok_or_else(not_a_voice_channel)
}

/// Changes a meeting: all of it, every time it happens.
pub async fn update(actor: &Actor<'_>, board: Uuid, meeting: Uuid, input: MeetingInput) -> ActionResult<()> {
    actor.board(board, Need::Write(Permission::Meetings)).await?;
    let input = input.cleaned();
    input.validate().map_err(invalid)?;
    ensure_time_zone(actor, &input.time_zone).await?;
    find(actor, board, meeting).await?;
    db::meetings::update(&actor.state.db, board, meeting, &input).await?.ok_or_else(not_a_voice_channel)
}

/// Calls off one time of a series (the one starting at `occurs_at`),
/// keeping the rest.
pub async fn skip(actor: &Actor<'_>, board: Uuid, meeting: Uuid, occurs_at: DateTime<Utc>) -> ActionResult<()> {
    actor.board(board, Need::Write(Permission::Meetings)).await?;
    db::meetings::skip(&actor.state.db, board, meeting, occurs_at).await?.found(not_then(actor))
}

/// Stops a series after the time starting at `last`, which stays.
pub async fn stop(actor: &Actor<'_>, board: Uuid, meeting: Uuid, last: DateTime<Utc>) -> ActionResult<()> {
    actor.board(board, Need::Write(Permission::Meetings)).await?;
    db::meetings::stop_after(&actor.state.db, board, meeting, last).await?.found(not_then(actor))
}

/// Cancels a meeting, every time it happens: your own, or anyone's if your
/// role may delete things.
pub async fn cancel(actor: &Actor<'_>, board: Uuid, meeting: Uuid) -> ActionResult<()> {
    let access = any_member(actor, board).await?;
    let found = find(actor, board, meeting).await?;
    if !found.cancellable_by(actor.user, &access) {
        return Err(ActionError::Forbidden(
            "only whoever scheduled it, or someone whose role can delete things, can cancel it".into(),
        ));
    }
    db::meetings::cancel(&actor.state.db, board, meeting).await?.found(no_such_meeting(actor))
}

/// Whether you're going to the time of a meeting starting at `occurs_at`;
/// `None` takes your answer back.
pub async fn answer(
    actor: &Actor<'_>,
    board: Uuid,
    meeting: Uuid,
    occurs_at: DateTime<Utc>,
    answer: Option<Answer>,
) -> ActionResult<()> {
    any_member(actor, board).await?;
    db::meetings::answer(&actor.state.db, board, meeting, occurs_at, actor.user, answer).await?.found(actor.say(
        "that meeting isn't on then, or it's over",
        "that meeting doesn't start at that time, was skipped then, or is over (use a starts_at from list_meetings)",
    ))
}

/// The caller's access, for what any member may do. In the app that's
/// being on the board; through MCP it's a change all the same, so it takes
/// `mcp.write` and a verified email (and nothing more of the role).
async fn any_member(actor: &Actor<'_>, board: Uuid) -> ActionResult<Access> {
    match actor.via {
        Via::App => actor.board(board, Need::Read).await,
        Via::Mcp(_) => actor.board(board, Need::Write(Permission::McpWrite)).await,
    }
}

async fn find(actor: &Actor<'_>, board: Uuid, meeting: Uuid) -> ActionResult<Meeting> {
    db::meetings::find(&actor.state.db, board, meeting).await?.found(no_such_meeting(actor))
}

fn no_such_meeting(actor: &Actor<'_>) -> Cow<'static, str> {
    actor.say("no such meeting", "no such meeting on this board (see list_meetings)")
}

fn not_then(actor: &Actor<'_>) -> Cow<'static, str> {
    actor.say(
        "no such meeting, or it doesn't happen then",
        "no such meeting, it doesn't repeat, or it doesn't start at that time (use a starts_at from list_meetings)",
    )
}

fn not_a_voice_channel() -> ActionError {
    ActionError::BadRequest("that's not one of the board's voice channels".into())
}

async fn ensure_time_zone(actor: &Actor<'_>, name: &str) -> ActionResult<()> {
    if db::meetings::is_time_zone(&actor.state.db, name).await? {
        Ok(())
    } else {
        Err(ActionError::BadRequest("that's not a time zone we know".into()))
    }
}
