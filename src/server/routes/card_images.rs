//! Serving the pictures on flash cards, to the board's members only.
//! Uploading them is a server function (`api::study::upload_card_image`).
//! Each URL only ever serves one picture, but it's kept out of shared
//! caches, since it isn't public.

use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
    routing::get,
};
use sqlx::types::Uuid;

use crate::server::{auth::session::CurrentUser, db, error::ApiError, routes::image_response_cached, state::AppState};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/card-images/{id}", get(serve))
}

async fn serve(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    // The same answer for a picture that isn't there and one on a board
    // you're not on.
    let (content_type, data) = db::study::card_image(&state.db, id, user.0.id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such picture"))?;
    Ok(image_response_cached(&content_type, data, "private, max-age=31536000, immutable"))
}
