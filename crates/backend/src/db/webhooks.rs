//! Webhooks (`models::webhook`): which app posts in which channel, and what
//! it posts. Each webhook has an app of its own (`users.is_app`), made
//! with it and named after it; deleting the webhook keeps the app, so what
//! it posted stays signed. Only a hash of the secret is kept
//! (`auth::session::hash_token`, as for sessions).

use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgPool, types::Uuid};

use super::{
    Affects,
    channels::{self, NotSent},
};
use models::{channel::ChannelMessage, user::PublicUser, webhook::Webhook};

/// Why a webhook wasn't made or changed.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The channel isn't one of the board's text channels.
    NoChannel,
    /// The board has as many webhooks as it may.
    TooMany,
}

struct Row {
    id: Uuid,
    channel_id: Uuid,
    name: Option<String>,
    created_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
    creator_id: Option<Uuid>,
    creator_name: Option<String>,
    creator_avatar: Option<String>,
}

impl From<Row> for Webhook {
    fn from(row: Row) -> Self {
        Webhook {
            id: row.id,
            channel_id: row.channel_id,
            name: row.name.unwrap_or_default(),
            created_by: row.creator_id.map(|id| PublicUser::new(id, row.creator_name, row.creator_avatar)),
            created_at: row.created_at,
            last_used_at: row.last_used_at,
        }
    }
}

/// The board's webhooks, oldest first, or only `only` if given.
async fn rows(db: impl sqlx::PgExecutor<'_>, board: Uuid, only: Option<Uuid>) -> sqlx::Result<Vec<Webhook>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT w.id, w.channel_id, a.username AS name, w.created_at, w.last_used_at,
                  u.id AS "creator_id?", u.username AS "creator_name?", u.avatar_url AS "creator_avatar?"
           FROM channel_webhooks w
           JOIN board_channels c ON c.id = w.channel_id
           JOIN users a ON a.id = w.app_id
           LEFT JOIN users u ON u.id = w.created_by
           WHERE c.board_id = $1 AND ($2::uuid IS NULL OR w.id = $2)
           ORDER BY w.created_at, w.id"#,
        board,
        only,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Webhook::from).collect())
}

/// The board's webhooks, oldest first.
pub async fn list(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<Webhook>> {
    rows(db, board, None).await
}

/// Whether `channel` is one of `board`'s text channels (not a chat).
async fn is_text_channel(conn: &mut PgConnection, board: Uuid, channel: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM board_channels
                          WHERE id = $2 AND board_id = $1 AND kind = 'text' AND NOT is_chat) AS "is!""#,
        board,
        channel,
    )
    .fetch_one(conn)
    .await
}

/// Makes a webhook named `name` posting in `channel`, and its app, if the
/// channel is one of `board`'s text channels and the board has fewer than
/// `max`. The count is taken with the board locked, so two at once can't
/// both pass it. Callers validate the input and make the secret.
pub async fn create(
    db: &PgPool,
    board: Uuid,
    channel: Uuid,
    name: &str,
    by: Uuid,
    hash: &[u8],
    max: i64,
) -> sqlx::Result<Result<Webhook, Refused>> {
    let mut tx = db.begin().await?;
    // FOR NO KEY UPDATE: another webhook waits, but rows pointing at the
    // board (messages, members) don't.
    sqlx::query!("SELECT id FROM boards WHERE id = $1 FOR NO KEY UPDATE", board).fetch_optional(&mut *tx).await?;
    if !is_text_channel(&mut tx, board, channel).await? {
        return Ok(Err(Refused::NoChannel));
    }
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM channel_webhooks w
           JOIN board_channels c ON c.id = w.channel_id WHERE c.board_id = $1"#,
        board,
    )
    .fetch_one(&mut *tx)
    .await?;
    if count >= max {
        return Ok(Err(Refused::TooMany));
    }
    let app =
        sqlx::query_scalar!("INSERT INTO users (email, username, is_app) VALUES ('', $1, true) RETURNING id", name)
            .fetch_one(&mut *tx)
            .await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO channel_webhooks (channel_id, app_id, token_hash, created_by) VALUES ($1, $2, $3, $4) RETURNING id",
        channel,
        app,
        hash,
        by,
    )
    .fetch_one(&mut *tx)
    .await?;
    let made = rows(&mut *tx, board, Some(id)).await?.pop().ok_or(sqlx::Error::RowNotFound)?;
    tx.commit().await?;
    Ok(Ok(made))
}

/// Renames `board`'s webhook `id` (its app, so its messages show the new
/// name, old ones too) and moves it to `channel`. `None` if there's no
/// such webhook on the board.
pub async fn update(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    channel: Uuid,
    name: &str,
) -> sqlx::Result<Option<Result<Webhook, Refused>>> {
    let mut tx = db.begin().await?;
    let app = sqlx::query_scalar!(
        "SELECT w.app_id FROM channel_webhooks w JOIN board_channels c ON c.id = w.channel_id
         WHERE w.id = $2 AND c.board_id = $1 FOR UPDATE OF w",
        board,
        id,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(app) = app else {
        return Ok(None);
    };
    if !is_text_channel(&mut tx, board, channel).await? {
        return Ok(Some(Err(Refused::NoChannel)));
    }
    sqlx::query!("UPDATE users SET username = $2 WHERE id = $1 AND is_app", app, name).execute(&mut *tx).await?;
    sqlx::query!("UPDATE channel_webhooks SET channel_id = $2 WHERE id = $1", id, channel).execute(&mut *tx).await?;
    let changed = rows(&mut *tx, board, Some(id)).await?.pop().ok_or(sqlx::Error::RowNotFound)?;
    tx.commit().await?;
    Ok(Some(Ok(changed)))
}

/// Gives `board`'s webhook `id` a new secret, so its old address stops
/// working. `None` if there's no such webhook on the board.
pub async fn reset(db: &PgPool, board: Uuid, id: Uuid, hash: &[u8]) -> sqlx::Result<Option<Webhook>> {
    let mut tx = db.begin().await?;
    let reset = sqlx::query!(
        "UPDATE channel_webhooks w SET token_hash = $3
         FROM board_channels c WHERE c.id = w.channel_id AND c.board_id = $1 AND w.id = $2",
        board,
        id,
        hash,
    )
    .one(&mut *tx)
    .await?;
    if !reset {
        return Ok(None);
    }
    let webhook = rows(&mut *tx, board, Some(id)).await?.pop();
    tx.commit().await?;
    Ok(webhook)
}

/// Deletes `board`'s webhook `id`; its app, and what it posted, stay.
/// Whether there was one.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM channel_webhooks w USING board_channels c
         WHERE c.id = w.channel_id AND c.board_id = $1 AND w.id = $2",
        board,
        id,
    )
    .one(db)
    .await
}

/// A webhook something is posting through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hook {
    pub id: Uuid,
    pub channel_id: Uuid,
    /// The app it posts as.
    pub app_id: Uuid,
}

/// Webhook `id`, if `hash` is its secret's.
pub async fn by_secret(db: &PgPool, id: Uuid, hash: &[u8]) -> sqlx::Result<Option<Hook>> {
    sqlx::query_as!(
        Hook,
        "SELECT id, channel_id, app_id FROM channel_webhooks WHERE id = $1 AND token_hash = $2",
        id,
        hash,
    )
    .fetch_optional(db)
    .await
}

/// Posts `body` in `hook`'s channel as its app. With `thread_key`, the
/// first message with that key starts a thread and the rest are replies
/// in it; if that first one has been deleted (or the webhook moved to
/// another channel), the next starts a new one. Callers validate the body.
pub async fn post(db: &PgPool, hook: &Hook, body: &str, thread_key: Option<&str>) -> sqlx::Result<ChannelMessage> {
    let mut tx = db.begin().await?;
    let thread = match thread_key {
        Some(key) => {
            // One message per key at a time, so two at once can't both
            // start its thread.
            sqlx::query_scalar!(
                r#"SELECT true AS "locked!" FROM pg_advisory_xact_lock(hashtextextended($1::text || ':' || $2, 0))"#,
                hook.id.to_string(),
                key,
            )
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query_scalar!(
                "SELECT t.message_id FROM channel_webhook_threads t
                 JOIN channel_messages m ON m.id = t.message_id
                 WHERE t.webhook_id = $1 AND t.key = $2 AND m.channel_id = $3 AND m.deleted_at IS NULL",
                hook.id,
                key,
                hook.channel_id,
            )
            .fetch_optional(&mut *tx)
            .await?
        }
        None => None,
    };
    let written = match channels::write(&mut tx, hook.channel_id, thread, hook.app_id, body, &[]).await? {
        Ok(written) => written,
        // The thread's message went between looking and writing.
        Err(NotSent::Thread) => {
            channels::write(&mut tx, hook.channel_id, None, hook.app_id, body, &[]).await?.map_err(not_sent)?
        }
        Err(other) => return Err(not_sent(other)),
    };
    if let Some(key) = thread_key
        && thread.is_none()
    {
        sqlx::query!(
            "INSERT INTO channel_webhook_threads (webhook_id, key, message_id) VALUES ($1, $2, $3)
             ON CONFLICT (webhook_id, key) DO UPDATE SET message_id = EXCLUDED.message_id",
            hook.id,
            key,
            written.id(),
        )
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query!("UPDATE channel_webhooks SET last_used_at = now() WHERE id = $1", hook.id).execute(&mut *tx).await?;
    tx.commit().await?;
    written.complete(db).await
}

/// A message with no files and no thread can't fail to send.
fn not_sent(reason: NotSent) -> sqlx::Error {
    super::decode(format!("a webhook's message wasn't sent: {reason:?}"))
}
