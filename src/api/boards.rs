//! Boards: start one, see one, ask to join, and (for the owner) let people
//! in. A post can link a board of yours (`posts::create_post`), so people
//! can ask to join from it. What's inside a board is in `channels`,
//! `work_items` and `pages`, for members only (`ensure_member`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::{
    board::{Board, BoardNav, Membership, MyBoards},
    inbox::Invited,
};

#[cfg(feature = "server")]
use crate::{api::safety::ensure_not_blocked, models::{board::validate_name, inbox::NoticeKind}};
#[cfg(feature = "server")]
use crate::server::{
    auth::session::{CurrentUser, MaybeUser},
    db,
    error::{OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// The boards you're on; `None` when signed out.
#[get("/api/boards/mine", user: MaybeUser, state: Extension<AppState>)]
pub async fn my_boards() -> Result<Option<MyBoards>, HttpError> {
    match user.0 {
        Some(user) => db::boards::mine(&state.db, user.id).await.or_internal().map(Some),
        None => Ok(None),
    }
}

/// Starts a board with you as its owner, and returns its id.
#[post("/api/boards", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_board(name: String) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    let name = name.trim();
    validate_name(name).map_err(bad_request)?;
    db::boards::create(&state.db, user.0.id, name).await.or_internal()
}

/// A board's page. For a member, opening it also makes it the board the
/// Boards switch (and `/`) goes back to.
#[get("/api/boards/{id}", user: MaybeUser, state: Extension<AppState>)]
pub async fn get_board(id: Uuid) -> Result<Board, HttpError> {
    let viewer = user.0.map(|u| u.id);
    let board = db::boards::find(&state.db, viewer, id).await.or_internal()?.or_not_found("no such board")?;
    if let Some(viewer) = viewer
        && board.membership.is_member()
    {
        db::boards::visit(&state.db, id, viewer).await.or_internal()?;
    }
    Ok(board)
}

/// A board as its page would show it, without counting as opening it: for
/// a post's board, shown with the post.
#[get("/api/boards/{id}/preview", user: MaybeUser, state: Extension<AppState>)]
pub async fn board_preview(id: Uuid) -> Result<Board, HttpError> {
    let viewer = user.0.map(|u| u.id);
    db::boards::find(&state.db, viewer, id).await.or_internal()?.or_not_found("no such board")
}

/// Asks the owner to let you in, and returns where you stand now; the owner
/// finds it in their inbox. Already on it, or already asked, it changes
/// nothing. Invited, it takes the invite up instead.
#[post("/api/boards/{id}/join", user: CurrentUser, state: Extension<AppState>)]
pub async fn join_board(id: Uuid) -> Result<Membership, HttpError> {
    user.require_verified()?;
    let membership = db::boards::membership(&state.db, id, user.0.id).await.or_internal()?;
    match membership.or_not_found("no such board")? {
        Membership::None => {
            let blocked = db::blocks::with_board_owner(&state.db, id, user.0.id).await.or_internal()?;
            (!blocked).or_forbidden("you can't join this board")?;
            if let Some(inviter) = db::boards::accept_invite(&state.db, id, user.0.id).await.or_internal()? {
                joined(&state, id, user.0.id, inviter).await?;
                return Ok(Membership::Member);
            }
            if db::boards::request(&state.db, id, user.0.id).await.or_internal()? {
                db::inbox::notify_owner(&state.db, id, NoticeKind::JoinRequest, user.0.id).await.or_internal()?;
            }
            Ok(Membership::Requested)
        }
        already => Ok(already),
    }
}

/// Takes back your request to join, or leaves. Owners can't leave.
#[post("/api/boards/{id}/leave", user: CurrentUser, state: Extension<AppState>)]
pub async fn leave_board(id: Uuid) -> Result<Membership, HttpError> {
    let membership = db::boards::membership(&state.db, id, user.0.id).await.or_internal()?;
    (membership.or_not_found("no such board")? != Membership::Owner).or_bad_request("you own this board")?;
    db::boards::withdraw(&state.db, id, user.0.id).await.or_internal()?;
    db::inbox::forget_request(&state.db, id, user.0.id).await.or_internal()?;
    Ok(Membership::None)
}

/// The owner asks `member` onto the board; they find it in their inbox. If
/// they'd asked to join already, they're let in instead.
#[post("/api/boards/{id}/invite", user: CurrentUser, state: Extension<AppState>)]
pub async fn invite_to_board(id: Uuid, member: Uuid) -> Result<Invited, HttpError> {
    user.require_verified()?;
    (member != user.0.id).or_bad_request("that's you")?;
    let exists = db::users::find_by_id(&state.db, member).await.or_internal()?.is_some();
    exists.or_not_found("no such user")?;
    ensure_not_blocked(&state, user.0.id, member).await?;
    let invited = db::boards::invite(&state.db, id, user.0.id, member).await.or_internal()?;
    let invited = invited.or_not_found("no such board of yours")?;
    if invited == Invited::Sent {
        db::inbox::notify(&state.db, &[member], NoticeKind::BoardInvite, id, user.0.id, None).await.or_internal()?;
    }
    Ok(invited)
}

/// Takes up an invite onto the board: you're on it.
#[post("/api/boards/{id}/invite/accept", user: CurrentUser, state: Extension<AppState>)]
pub async fn accept_invite(id: Uuid) -> Result<(), HttpError> {
    let inviter = db::boards::accept_invite(&state.db, id, user.0.id).await.or_internal()?;
    let inviter = inviter.or_not_found("no invite onto that board")?;
    joined(&state, id, user.0.id, inviter).await
}

/// Turns an invite down. They aren't told.
#[post("/api/boards/{id}/invite/decline", user: CurrentUser, state: Extension<AppState>)]
pub async fn decline_invite(id: Uuid) -> Result<(), HttpError> {
    let declined = db::boards::decline_invite(&state.db, id, user.0.id).await.or_internal()?;
    declined.or_not_found("no invite onto that board")
}

/// Tells the board's owner `member` joined, and whoever invited them if
/// that was someone else.
#[cfg(feature = "server")]
async fn joined(state: &AppState, board: Uuid, member: Uuid, inviter: Option<Uuid>) -> Result<(), HttpError> {
    db::inbox::notify_owner(&state.db, board, NoticeKind::MemberJoined, member).await.or_internal()?;
    let owner = db::boards::owner(&state.db, board).await.or_internal()?;
    if let Some(inviter) = inviter.filter(|inviter| Some(*inviter) != owner && *inviter != member) {
        db::inbox::notify(&state.db, &[inviter], NoticeKind::MemberJoined, board, member, None).await.or_internal()?;
    }
    Ok(())
}

/// The owner lets `member` in.
#[post("/api/boards/{id}/accept", user: CurrentUser, state: Extension<AppState>)]
pub async fn accept_member(id: Uuid, member: Uuid) -> Result<(), HttpError> {
    let accepted = db::boards::accept(&state.db, id, user.0.id, member).await.or_internal()?;
    accepted.or_not_found("no request to join a board of yours from them")
}

/// The owner turns `member` down. They aren't told.
#[post("/api/boards/{id}/decline", user: CurrentUser, state: Extension<AppState>)]
pub async fn decline_member(id: Uuid, member: Uuid) -> Result<(), HttpError> {
    let declined = db::boards::decline(&state.db, id, user.0.id, member).await.or_internal()?;
    declined.or_not_found("no request to join a board of yours from them")
}

/// What goes down the side of a board (channels, who's in voice, pages) and
/// who's active along its top. The board's open while it's being fetched
/// (the browser refetches it every few seconds), so it also counts you as
/// active.
#[get("/api/boards/{id}/nav", user: CurrentUser, state: Extension<AppState>)]
pub async fn board_nav(id: Uuid) -> Result<BoardNav, HttpError> {
    ensure_member(&state, id, user.0.id).await?;
    db::boards::seen(&state.db, id, user.0.id).await.or_internal()?;
    Ok(BoardNav {
        channels: db::channels::list(&state.db, id).await.or_internal()?,
        voice: db::channels::voice_members(&state.db, id).await.or_internal()?,
        pages: db::pages::list(&state.db, id).await.or_internal()?,
        active: db::boards::active(&state.db, id).await.or_internal()?,
    })
}

/// 404 if there's no such board, 403 unless `user` is on it. Everything
/// inside a board goes through this first; returns where they stand, for
/// the things only the owner may do.
#[cfg(feature = "server")]
pub(crate) async fn ensure_member(state: &AppState, board: Uuid, user: Uuid) -> Result<Membership, HttpError> {
    let membership = db::boards::membership(&state.db, board, user).await.or_internal()?;
    let membership = membership.or_not_found("no such board")?;
    membership.is_member().or_forbidden("only the board's members can see inside it")?;
    Ok(membership)
}
