//! A board's history, for its owner: the snapshots of its spaces from the
//! last `HISTORY_DAYS`, and bringing the spaces back to one of them
//! (`backend::history`). What was there before a restore is saved first,
//! and shows at the top of the list, so restoring that undoes it.

use dioxus::prelude::*;
use uuid::Uuid;

use models::history::BoardSnapshot;

#[cfg(feature = "server")]
use crate::boards::ensure_member;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{auth::session::BoardUser, db, error::OrInternal, history, state::AppState};
#[cfg(feature = "server")]
use models::history::{HISTORY_DAYS, RESTORES_PER_HOUR};

/// The board's snapshots from the last `HISTORY_DAYS`, newest first. The
/// owner only.
#[get("/api/boards/{board}/history", user: BoardUser, state: Extension<AppState>)]
pub async fn board_history(board: Uuid) -> Result<Vec<BoardSnapshot>, HttpError> {
    let mine = ensure_member(&state, board, user.0.id).await?;
    mine.is_owner().or_forbidden("only the board's owner can see its history")?;
    db::history::list(&state.db, board, HISTORY_DAYS).await.or_internal()
}

/// Brings the board's spaces back to `snapshot`, after saving them as they
/// are now. The owner only. Returns the snapshot of how they were, which
/// undoes it.
#[post("/api/boards/{board}/history/{snapshot}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_board(board: Uuid, snapshot: Uuid) -> Result<Uuid, HttpError> {
    let mine = ensure_member(&state, board, user.0.id).await?;
    mine.is_owner().or_forbidden("only the board's owner can restore it")?;
    let allowed = db::rate_limits::allow(&state.db, "board_restore", &board.to_string(), RESTORES_PER_HOUR)
        .await
        .or_internal()?;
    if !allowed {
        return Err(HttpError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "that's a lot of restores for one hour; try again later",
        ));
    }
    Ok(history::restore(&state.files, &state.db, board, snapshot, user.0.id).await?)
}
