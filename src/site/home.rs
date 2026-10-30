//! `/`: where you land. Someone on a board goes back to the one they were in
//! last, and to where in it they were (a channel, a space, a page), since
//! that's where returning users spend their time; so does a guest, to the
//! board they started signed out. Anyone else (signed out, or on no board
//! yet) goes to Discover, to find one.
//!
//! A plain redirect rather than a page, so it happens before anything
//! renders. The router's `Home` route does the same for in-app links.

use axum::{Extension, extract::RawQuery, response::Redirect};

use backend::{auth::session::MaybeBoardUser, db, error::ApiError, state::AppState};

pub async fn home(
    user: MaybeBoardUser,
    Extension(state): Extension<AppState>,
    RawQuery(query): RawQuery,
) -> Result<Redirect, ApiError> {
    // Old feed links (`/?q=…`) were searches; they still are.
    if let Some(query) = query.filter(|q| !q.is_empty()) {
        return Ok(Redirect::to(&format!("/discover?{query}")));
    }
    if let Some(user) = user.0 {
        let mine = db::boards::mine(&state.db, user.id).await?;
        if let Some(board) = mine.last_visited {
            // Checked again, so only ever a page in that board.
            let place = mine.place(board).and_then(|path| ui::board_place(board, path));
            return Ok(Redirect::to(&place.unwrap_or_else(|| format!("/boards/{board}"))));
        }
    }
    Ok(Redirect::to("/discover"))
}
