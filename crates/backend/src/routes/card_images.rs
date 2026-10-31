//! Serving the pictures on flash cards (and pages), to the board's members,
//! and to anyone once one is shown in something public
//! (`db::study::card_image`). Uploading them is a server function
//! (`api::study::upload_card_image`). Each URL only ever serves one
//! picture, but it's kept out of shared caches, since who may see it can
//! change.

use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
    routing::get,
};
use sqlx::types::Uuid;

use crate::{auth::session::MaybeBoardUser, db, error::ApiError, routes::image_response_cached, state::AppState};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/card-images/{id}", get(serve))
}

async fn serve(State(state): State<AppState>, user: MaybeBoardUser, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    // The same answer for a picture that isn't there and one on a board
    // you're not on.
    let (content_type, data) = db::study::card_image(&state.db, id, user.0.map(|user| user.id))
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such picture"))?;
    Ok(image_response_cached(&content_type, data, "private, max-age=31536000, immutable"))
}
