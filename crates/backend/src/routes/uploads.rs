//! Serving uploaded files, once the route has checked the asker may have
//! them. Uploading them is a server function (`api::posts::upload_post_image`,
//! `api::boards::upload_board_image`, `api::study::upload_card_image`,
//! `api::chats::upload_chat_file`), since the browser sends the file;
//! serving needs real file responses. Avatars are `account`'s.
//!
//! With R2, each is a redirect to a signed link (`files::FileStore::serve`),
//! so the bytes come from R2, not through the app; from Postgres, the bytes
//! themselves.
//!
//! - `/api/post-images/{id}`: post pictures. Posts are public.
//! - `/api/board-images/{board}/{kind}`: a board's square and its
//!   background. Their URLs carry when they were uploaded (`?v=`).
//! - `/api/card-images/{id}`: the pictures on flash cards (and pages), to
//!   the board's members, and to anyone once one is shown in something
//!   public (`db::study::card_image`). Kept out of shared caches, since who
//!   may see one can change.
//! - `/api/channel-files/{id}`: files sent in channels
//!   (`models::channel::ChannelFile::url`), only to those who see the
//!   channel (`db::channel_files::find_for`). Only pictures are shown in
//!   place; everything else downloads (see `files::disposition`).

use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
    routing::get,
};
use sqlx::types::Uuid;

use crate::{
    auth::session::MaybeBoardUser,
    db,
    error::ApiError,
    files::{self, Access, Serve},
    state::AppState,
};
use models::board::BoardImageKind;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/post-images/{id}", get(post_image))
        .route("/api/board-images/{board}/{kind}", get(board_image))
        .route("/api/card-images/{id}", get(card_image))
        .route("/api/channel-files/{id}", get(channel_file))
}

/// Answers `key`, a picture we redrew (`files::picture_type`), at an
/// address that only ever serves this one picture, so it can be kept as
/// long as the link lasts.
pub(super) async fn serve_picture(
    state: &AppState,
    key: &str,
    content_type: &str,
    access: Access,
) -> Result<Response, ApiError> {
    let how = Serve { content_type: files::picture_type(content_type), disposition: None, access, same_object: true };
    state.files.serve(key, &how).await
}

async fn post_image(State(state): State<AppState>, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    let image = db::post_images::find(&state.db, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such image"))?;
    serve_picture(&state, &image.object_key, &image.content_type, Access::Public).await
}

async fn board_image(
    State(state): State<AppState>,
    Path((board, kind)): Path<(Uuid, String)>,
) -> Result<Response, ApiError> {
    let not_found = || ApiError::new(StatusCode::NOT_FOUND, "no such picture");
    let kind = BoardImageKind::from_slug(&kind).ok_or_else(not_found)?;
    let image = db::boards::image(&state.db, board, kind).await?.ok_or_else(not_found)?;
    serve_picture(&state, &image.object_key, &image.content_type, Access::Public).await
}

async fn card_image(
    State(state): State<AppState>,
    user: MaybeBoardUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    // The same answer for a picture that isn't there and one on a board
    // you're not on.
    let (content_type, key) = db::study::card_image(&state.db, id, user.0.map(|user| user.id))
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such picture"))?;
    serve_picture(&state, &key, &content_type, Access::Private).await
}

async fn channel_file(
    State(state): State<AppState>,
    user: MaybeBoardUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let missing = || ApiError::new(StatusCode::NOT_FOUND, "no such file");
    let viewer = user.0.ok_or_else(missing)?.id;
    let file = db::channel_files::find_for(&state.db, id, viewer).await?.ok_or_else(missing)?;
    let disposition = files::disposition(&file.name, file.is_image);
    let how = Serve {
        content_type: files::served_type(&file.content_type, file.is_image),
        disposition: Some(&disposition),
        // Who sees the channel can change.
        access: Access::Private,
        same_object: true,
    };
    state.files.serve(&file.object_key, &how).await
}
