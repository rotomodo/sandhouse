//! Serving files sent in channels (`models::channel::ChannelFile::url`),
//! only to those who see the channel (`db::channel_files::find_for`).
//! Uploading them is a server function (`api::channels::upload_channel_file`).
//!
//! With R2, it's a redirect to a signed link (`files::FileStore::serve`),
//! so the bytes come from R2, not through the app; from Postgres, the
//! bytes themselves. Either way, only pictures are shown in place;
//! everything else downloads (see `files::disposition`).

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

pub fn router() -> Router<AppState> {
    Router::new().route("/api/channel-files/{id}", get(serve))
}

async fn serve(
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
