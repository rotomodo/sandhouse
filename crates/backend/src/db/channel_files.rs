//! Files sent in text channels (`models::channel::ChannelFile`): uploaded
//! on their own, waiting for the message they go with, and then part of it.
//! Their bytes are in R2 (`object_key`) or, without it, in
//! `channel_file_data`; see `crate::files`.

use std::collections::HashMap;

use sqlx::{PgPool, types::Uuid};

use models::channel::ChannelFile;

use super::Affects;
use crate::files::Prepared;

/// A file as served: what to send it as, and where its bytes are.
pub struct Stored {
    pub name: String,
    pub content_type: String,
    pub is_image: bool,
    /// In R2 under this; `None` for one kept in Postgres (`data`).
    pub object_key: Option<String>,
}

/// Records a file `uploader` uploaded to `channel`, not yet sent. With
/// `object_key`, its bytes are in R2 (or about to be); without, they're
/// kept here.
pub async fn create(
    db: &PgPool,
    id: Uuid,
    channel: Uuid,
    uploader: Uuid,
    file: &Prepared,
    object_key: Option<&str>,
) -> sqlx::Result<ChannelFile> {
    let mut tx = db.begin().await?;
    let made = sqlx::query_as!(
        ChannelFile,
        r#"INSERT INTO channel_files (id, channel_id, uploader_id, name, content_type, size, is_image, width, height, object_key)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
           RETURNING id, name, content_type, size, is_image, width, height"#,
        id,
        channel,
        uploader,
        file.name,
        file.content_type,
        file.data.len() as i64,
        file.is_image,
        file.width,
        file.height,
        object_key,
    )
    .fetch_one(&mut *tx)
    .await?;
    if object_key.is_none() {
        sqlx::query!("INSERT INTO channel_file_data (file_id, data) VALUES ($1, $2)", id, file.data)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(made)
}

/// How many files `uploader` has uploaded in the past hour.
pub async fn uploaded_last_hour(db: &PgPool, uploader: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM channel_files
           WHERE uploader_id = $1 AND created_at > now() - interval '1 hour'"#,
        uploader,
    )
    .fetch_one(db)
    .await
}

/// Deletes a file `uploader` uploaded to `channel` and hasn't sent. False
/// if there's no such file.
pub async fn discard(db: &PgPool, channel: Uuid, id: Uuid, uploader: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM channel_files WHERE id = $1 AND channel_id = $2 AND uploader_id = $3 AND message_id IS NULL",
        id,
        channel,
        uploader,
    )
    .one(db)
    .await
}

/// Puts `files` (`uploader`'s, uploaded to `channel`, not yet sent) on
/// `message`, in that order. Returns how many it found; the caller rolls
/// back unless that's all of them.
pub(super) async fn attach(
    tx: &mut sqlx::PgConnection,
    channel: Uuid,
    message: Uuid,
    uploader: Uuid,
    files: &[Uuid],
) -> sqlx::Result<u64> {
    let done = sqlx::query!(
        "UPDATE channel_files f SET message_id = $1, position = list.n - 1
         FROM unnest($4::uuid[]) WITH ORDINALITY AS list (id, n)
         WHERE f.id = list.id AND f.channel_id = $2 AND f.uploader_id = $3 AND f.message_id IS NULL",
        message,
        channel,
        uploader,
        files,
    )
    .execute(&mut *tx)
    .await?;
    Ok(done.rows_affected())
}

/// The files on each of `messages`, in order.
pub(super) async fn of_messages(db: &PgPool, messages: &[Uuid]) -> sqlx::Result<HashMap<Uuid, Vec<ChannelFile>>> {
    if messages.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query!(
        r#"SELECT message_id AS "message_id!", id, name, content_type, size, is_image, width, height
           FROM channel_files WHERE message_id = ANY($1)
           ORDER BY message_id, position, created_at"#,
        messages,
    )
    .fetch_all(db)
    .await?;
    let mut by_message: HashMap<Uuid, Vec<ChannelFile>> = HashMap::new();
    for row in rows {
        by_message.entry(row.message_id).or_default().push(ChannelFile {
            id: row.id,
            name: row.name,
            content_type: row.content_type,
            size: row.size,
            is_image: row.is_image,
            width: row.width,
            height: row.height,
        });
    }
    Ok(by_message)
}

/// File `id`, if `viewer` may have it: they're on its board and see its
/// channel, and it's been sent (or it's theirs, waiting to be). `None` for
/// a file that isn't there and one they can't see alike.
pub async fn find_for(db: &PgPool, id: Uuid, viewer: Uuid) -> sqlx::Result<Option<Stored>> {
    sqlx::query_as!(
        Stored,
        r#"SELECT f.name, f.content_type, f.is_image, f.object_key
           FROM channel_files f
           JOIN board_channels c ON c.id = f.channel_id
           JOIN board_members m ON m.board_id = c.board_id AND m.user_id = $2 AND m.joined_at IS NOT NULL
           WHERE f.id = $1
             AND channel_visible(c.id, c.members_only, $2)
             AND (f.message_id IS NOT NULL OR f.uploader_id = $2)"#,
        id,
        viewer,
    )
    .fetch_optional(db)
    .await
}

/// The bytes of a file kept in Postgres.
pub async fn data(db: &PgPool, id: Uuid) -> sqlx::Result<Option<Vec<u8>>> {
    sqlx::query_scalar!("SELECT data FROM channel_file_data WHERE file_id = $1", id).fetch_optional(db).await
}

/// Deletes files uploaded more than a day ago and never sent (their
/// objects in R2 are queued to go). Returns how many.
pub async fn prune_unsent(db: &PgPool) -> sqlx::Result<u64> {
    let done =
        sqlx::query!("DELETE FROM channel_files WHERE message_id IS NULL AND created_at < now() - interval '1 day'")
            .execute(db)
            .await?;
    Ok(done.rows_affected())
}

/// Up to `limit` objects in R2 whose files are gone, oldest first, to
/// delete there.
pub async fn gone(db: &PgPool, limit: i64) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar!("SELECT object_key FROM stored_files_gone ORDER BY gone_at LIMIT $1", limit).fetch_all(db).await
}

/// `key` is deleted from R2: off the list.
pub async fn gone_done(db: &PgPool, key: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM stored_files_gone WHERE object_key = $1", key).execute(db).await?;
    Ok(())
}
