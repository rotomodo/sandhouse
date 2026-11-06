//! Pictures for Markdown: the app's uploads (`api::images`, and the cards'
//! and slides' own) and MCP's `upload_image`. A picture is for something
//! (a page, a work item, a deck's cards, a presentation's slides), so it
//! takes that thing's `Edit`; once kept it belongs to the board, like any
//! of the board's pictures (`card_images`): Markdown anywhere on the board
//! shows it with `![](/api/card-images/<id>)`, and copies keep working.

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Need};
use models::{
    board::Permission,
    post::POST_IMAGE_MAX_BYTES,
    study::{CARD_IMAGE_HOURLY_LIMIT, CARD_IMAGE_SIDE, card_image_url},
};
use crate::{
    db::{self, spaces::Holder},
    files::keys,
    images::{self, Fit, ImageError},
};

/// Keeps `upload` (the file's bytes) as one of the board's pictures, for
/// `thing`'s Markdown, and returns its address. It's decoded and redrawn
/// (`images`), so what's kept is never what was sent: only raster formats,
/// no metadata, at most `CARD_IMAGE_SIDE` pixels a side.
pub async fn upload(actor: &Actor<'_>, board: Uuid, thing: Holder, upload: Vec<u8>) -> ActionResult<String> {
    actor.require_verified()?;
    actor.within(board, thing, Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    if upload.is_empty() {
        return Err(ActionError::BadRequest(actor.say("pick a picture first", "the picture is empty").into_owned()));
    }
    if upload.len() > POST_IMAGE_MAX_BYTES {
        let mb = POST_IMAGE_MAX_BYTES / (1024 * 1024);
        return Err(ActionError::BadRequest(format!("pictures can be up to {mb} MB")));
    }
    if db::study::card_images_last_hour(db, actor.user).await? >= CARD_IMAGE_HOURLY_LIMIT {
        return Err(ActionError::TooMany("that's a lot of pictures for one hour; try again later".into()));
    }
    let image = images::process(upload, Fit::Within(CARD_IMAGE_SIDE)).await.map_err(|err| match err {
        ImageError::NotAnImage => {
            ActionError::BadRequest("that doesn't look like a picture; try a JPEG, PNG, WebP or GIF".into())
        }
        // Already logged by `images`.
        ImageError::Internal => ActionError::Internal(sqlx::Error::Protocol("couldn't process the picture".into())),
    })?;
    let id = Uuid::new_v4();
    let bytes = image.data.len();
    let key = keys::picture(board, id);
    actor.state.files.put(&key, image.content_type, image.data).await?;
    if let Err(err) = db::study::save_card_image(db, id, board, actor.user, image.content_type, &key).await {
        actor.state.files.discard(&key).await;
        return Err(err.into());
    }
    tracing::info!(board = %board, image_id = %id, bytes, ?thing, "picture uploaded");
    Ok(card_image_url(id))
}
