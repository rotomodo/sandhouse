//! Serving files sent in channels (`models::channel::ChannelFile::url`),
//! only to those who see the channel (`db::channel_files::find_for`).
//! Uploading them is a server function (`api::channels::upload_channel_file`).
//!
//! From R2, it's a redirect to a link signed for a few minutes
//! (`files::R2::link`), cached by the browser for less than that. From
//! Postgres, the bytes themselves. Either way, only pictures are shown in
//! place; everything else downloads (see `files::disposition`).

use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use sqlx::types::Uuid;

use crate::{
    auth::session::MaybeBoardUser,
    db,
    error::ApiError,
    files::{self, FileStore},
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
    let content_type = files::served_type(&file.content_type, file.is_image);
    let disposition = files::disposition(&file.name, file.is_image);
    let header_value = |value: &str| HeaderValue::from_str(value).map_err(|_| ApiError::internal());

    match (&*state.files, &file.object_key) {
        (FileStore::R2(r2), Some(key)) => {
            let link = r2.link(key, content_type, &disposition);
            let headers = [
                (header::LOCATION, header_value(&link)?),
                // Well inside the link's own lifetime.
                (header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300")),
            ];
            Ok((StatusCode::FOUND, headers).into_response())
        }
        (_, None) => {
            let data = db::channel_files::data(&state.db, id).await?.ok_or_else(missing)?;
            let headers = [
                (header::CONTENT_TYPE, header_value(content_type)?),
                (header::CONTENT_DISPOSITION, header_value(&disposition)?),
                // Each URL only ever serves one file; who may see it can
                // change, so not in shared caches.
                (header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400")),
                (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
                (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox")),
            ];
            Ok((headers, data).into_response())
        }
        // Kept in R2 by a server that's since lost its R2 settings.
        (FileStore::Database, Some(_)) => {
            tracing::error!(file = %id, "a channel file is in R2, but R2 isn't set up");
            Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "files aren't available right now"))
        }
    }
}
