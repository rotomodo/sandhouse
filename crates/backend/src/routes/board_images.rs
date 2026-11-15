//! Serving board pictures (a board's square and its background).
//! Uploading them is a server function (`api::boards::upload_board_image`).
//! Their URLs carry when they were uploaded (`?v=`), so each URL only ever
//! serves one picture and can be cached for good.

use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
    routing::get,
};
use sqlx::types::Uuid;

use crate::{
    db,
    error::ApiError,
    files::{self, Access, Serve},
    state::AppState,
};
use models::board::BoardImageKind;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/board-images/{board}/{kind}", get(serve))
}

async fn serve(State(state): State<AppState>, Path((board, kind)): Path<(Uuid, String)>) -> Result<Response, ApiError> {
    let not_found = || ApiError::new(StatusCode::NOT_FOUND, "no such picture");
    let kind = BoardImageKind::from_slug(&kind).ok_or_else(not_found)?;
    let image = db::boards::image(&state.db, board, kind).await?.ok_or_else(not_found)?;
    let how = Serve {
        content_type: files::picture_type(&image.content_type),
        disposition: None,
        access: Access::Public,
        same_object: true,
    };
    state.files.serve(&image.object_key, &how).await
}
