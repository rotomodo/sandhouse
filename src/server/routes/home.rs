//! `/`: where you land. Someone on a board goes back to the one they were in
//! last, since that's where returning users spend their time; anyone else
//! (signed out, or on no board yet) goes to Discover, to find one.
//!
//! A plain redirect rather than a page, so it happens before anything
//! renders. The router's `Home` route does the same for in-app links.

use axum::{Extension, extract::RawQuery, response::Redirect};

use crate::server::{auth::session::MaybeUser, db, error::ApiError, state::AppState};

pub async fn home(
    user: MaybeUser,
    Extension(state): Extension<AppState>,
    RawQuery(query): RawQuery,
) -> Result<Redirect, ApiError> {
    // Old feed links (`/?q=…`) were searches; they still are.
    if let Some(query) = query.filter(|q| !q.is_empty()) {
        return Ok(Redirect::to(&format!("/discover?{query}")));
    }
    if let Some(user) = user.0
        && let Some(board) = db::boards::mine(&state.db, user.id).await?.last_visited
    {
        return Ok(Redirect::to(&format!("/boards/{board}")));
    }
    Ok(Redirect::to("/discover"))
}
