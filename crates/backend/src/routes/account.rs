//! Avatar upload and serving. Plain axum routes: the upload is a multipart
//! form (works before the wasm loads, and file bytes don't fit server
//! functions' JSON), and serving needs real image responses.

use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::StatusCode,
    response::{Redirect, Response},
    routing::{get, post},
};
use sqlx::types::Uuid;

use models::account::{AVATAR_MAX_BYTES, AVATAR_SIZE, AvatarNotice};
use crate::{
    auth::session::CurrentUser,
    db::{self, account::Avatar},
    error::ApiError,
    files::{self, Access, Serve, keys},
    images::{self, Fit, ImageError},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/account/avatar",
            // Room for the multipart framing around the largest allowed file.
            post(upload).layer(DefaultBodyLimit::max(AVATAR_MAX_BYTES + 64 * 1024)),
        )
        .route("/api/account/avatar/remove", post(remove))
        .route("/api/users/{id}/avatar", get(serve))
}

fn back_to_account(notice: AvatarNotice) -> Redirect {
    Redirect::to(&format!("/account?notice={}", notice.slug()))
}

async fn upload(
    State(state): State<AppState>,
    user: CurrentUser,
    mut form: Multipart,
) -> Result<Redirect, ApiError> {
    let Some(file) = read_file(&mut form).await else {
        return Ok(back_to_account(AvatarNotice::TooBig));
    };
    if file.is_empty() {
        return Ok(back_to_account(AvatarNotice::Missing));
    }

    let image = match images::process(file.to_vec(), Fit::Square(AVATAR_SIZE)).await {
        Ok(image) => image,
        Err(ImageError::NotAnImage) => return Ok(back_to_account(AvatarNotice::NotAnImage)),
        Err(ImageError::Internal) => return Err(ApiError::internal()),
    };
    let bytes = image.data.len();
    let avatar = Avatar { content_type: image.content_type.to_owned(), object_key: keys::avatar(user.0.id) };
    state.files.put(&avatar.object_key, &avatar.content_type, image.data).await?;
    if let Err(err) = db::account::save_avatar(&state.db, user.0.id, &avatar).await {
        state.files.discard(&avatar.object_key).await;
        return Err(err.into());
    }
    tracing::info!(user_id = %user.0.id, bytes, "avatar uploaded");

    Ok(back_to_account(AvatarNotice::Saved))
}

/// The `avatar` field's bytes: empty when the form had no file, `None` when
/// the body broke off, which in practice means it went over the size limit.
async fn read_file(form: &mut Multipart) -> Option<Bytes> {
    while let Some(field) = form.next_field().await.ok()? {
        if field.name() == Some("avatar") {
            return field.bytes().await.ok();
        }
    }
    Some(Bytes::new())
}

async fn remove(State(state): State<AppState>, user: CurrentUser) -> Result<Redirect, ApiError> {
    db::account::remove_avatar(&state.db, user.0.id).await?;
    Ok(back_to_account(AvatarNotice::Removed))
}

async fn serve(State(state): State<AppState>, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    let avatar = db::account::avatar(&state.db, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no such avatar"))?;

    // Each upload gets a new `?v=` in the URL, so any version can be cached
    // for good.
    let how = Serve {
        content_type: files::picture_type(&avatar.content_type),
        disposition: None,
        access: Access::Public,
        same_object: true,
    };
    state.files.serve(&avatar.object_key, &how).await
}
