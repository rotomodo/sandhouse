//! App spaces' apps and what they keep (see `models::app`). Callers check
//! the person is on the board and may do what they ask (see
//! `api::boards::ensure_can`). Everything here is found by board and space,
//! and only for a live (not trashed) app space, so one board's can't be
//! reached through another's, and an app in the trash can't be changed.
//!
//! Values are JSONB; they come and go as JSON text (`models::app`), parsed
//! here so only JSON gets in.

use serde_json::Value;
use sqlx::{PgPool, types::Uuid};

use crate::models::{
    app::{App, AppDataStamp, AppEntry, MAX_KEYS, MAX_TOTAL, SetOutcome},
    user::PublicUser,
};

/// Whether `space` is one of the board's app spaces, and not in the trash.
pub async fn is_live(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM spaces
                          WHERE id = $2 AND board_id = $1 AND kind = 'app' AND trashed_at IS NULL) AS "live!""#,
        board,
        space,
    )
    .fetch_one(db)
    .await
}

/// The app in a live app space, if anyone has written it.
pub async fn get(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Option<App>> {
    let row = sqlx::query!(
        r#"SELECT a.space_id, a.source, a.version, a.updated_at,
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url
           FROM space_apps a
           JOIN spaces s ON s.id = a.space_id
           LEFT JOIN users u ON u.id = a.updated_by
           WHERE s.board_id = $1 AND s.id = $2 AND s.kind = 'app' AND s.trashed_at IS NULL"#,
        board,
        space,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| App {
        space_id: row.space_id,
        source: row.source,
        version: row.version,
        updated_at: row.updated_at,
        updated_by: row.u_id.map(|id| PublicUser { id, username: row.u_username, avatar_url: row.u_avatar_url }),
    }))
}

/// Saves the app's HTML, one version on from the last; empty takes it
/// back to unwritten. `None` if the space isn't a live app space of the
/// board's. Already validated.
pub async fn save(db: &PgPool, board: Uuid, space: Uuid, by: Uuid, source: &str) -> sqlx::Result<Option<i32>> {
    if source.is_empty() {
        if !is_live(db, board, space).await? {
            return Ok(None);
        }
        sqlx::query!("DELETE FROM space_apps WHERE board_id = $1 AND space_id = $2", board, space).execute(db).await?;
        return Ok(Some(0));
    }
    sqlx::query_scalar!(
        "INSERT INTO space_apps (space_id, board_id, source, updated_by)
         SELECT $2, $1, $3, $4
         WHERE EXISTS (SELECT 1 FROM spaces
                       WHERE id = $2 AND board_id = $1 AND kind = 'app' AND trashed_at IS NULL)
         ON CONFLICT (space_id) DO UPDATE
             SET source = EXCLUDED.source, version = space_apps.version + 1, updated_by = EXCLUDED.updated_by
         RETURNING version",
        board,
        space,
        source,
        by,
    )
    .fetch_optional(db)
    .await
}

/// Builds an `AppEntry` from a row of the queries below.
macro_rules! entry {
    ($row:expr) => {{
        let row = $row;
        AppEntry {
            key: row.key,
            value: row.value,
            updated_at: row.updated_at,
            updated_by: row.u_id.map(|id| PublicUser { id, username: row.u_username, avatar_url: row.u_avatar_url }),
        }
    }};
}

/// The values whose keys start with `prefix` (all, for ""), by key.
/// Empty if the space isn't a live app space of the board's.
pub async fn list(db: &PgPool, board: Uuid, space: Uuid, prefix: &str) -> sqlx::Result<Vec<AppEntry>> {
    let rows = sqlx::query!(
        r#"SELECT d.key, d.value::text AS "value!", d.updated_at,
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url
           FROM space_app_data d
           JOIN spaces s ON s.id = d.space_id
           LEFT JOIN users u ON u.id = d.updated_by
           WHERE s.board_id = $1 AND s.id = $2 AND s.kind = 'app' AND s.trashed_at IS NULL
             AND starts_with(d.key, $3)
           ORDER BY d.key"#,
        board,
        space,
        prefix,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| entry!(row)).collect())
}

/// One value, if it's there.
pub async fn get_value(db: &PgPool, board: Uuid, space: Uuid, key: &str) -> sqlx::Result<Option<AppEntry>> {
    let row = sqlx::query!(
        r#"SELECT d.key, d.value::text AS "value!", d.updated_at,
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url
           FROM space_app_data d
           JOIN spaces s ON s.id = d.space_id
           LEFT JOIN users u ON u.id = d.updated_by
           WHERE s.board_id = $1 AND s.id = $2 AND s.kind = 'app' AND s.trashed_at IS NULL AND d.key = $3"#,
        board,
        space,
        key,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| entry!(row)))
}

/// How many values the app keeps and when one last changed, for the page
/// to tell cheaply whether there's anything new.
pub async fn stamp(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<AppDataStamp> {
    let row = sqlx::query!(
        r#"SELECT count(d.key) AS "keys!", max(d.updated_at) AS changed_at
           FROM spaces s
           LEFT JOIN space_app_data d ON d.space_id = s.id
           WHERE s.board_id = $1 AND s.id = $2 AND s.kind = 'app' AND s.trashed_at IS NULL"#,
        board,
        space,
    )
    .fetch_one(db)
    .await?;
    Ok(AppDataStamp { keys: row.keys, changed_at: row.changed_at })
}

/// Sets a value, as long as the app stays inside `MAX_KEYS` and
/// `MAX_TOTAL`. The key is already validated, and the value is JSON.
pub async fn set(db: &PgPool, board: Uuid, space: Uuid, by: Uuid, key: &str, value: &Value) -> sqlx::Result<SetOutcome> {
    let mut tx = db.begin().await?;
    // Locking the space makes two sets at once take turns, so they can't
    // both squeeze in under the limits.
    let live = sqlx::query_scalar!(
        "SELECT id FROM spaces WHERE id = $2 AND board_id = $1 AND kind = 'app' AND trashed_at IS NULL FOR NO KEY UPDATE",
        board,
        space,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if live.is_none() {
        return Ok(SetOutcome::NoSpace);
    }
    let size = value.to_string().len() as i64;
    let others = sqlx::query!(
        r#"SELECT count(*) AS "keys!", COALESCE(sum(octet_length(value::text)), 0)::bigint AS "bytes!"
           FROM space_app_data WHERE space_id = $1 AND key <> $2"#,
        space,
        key,
    )
    .fetch_one(&mut *tx)
    .await?;
    if others.keys + 1 > MAX_KEYS || others.bytes + size > MAX_TOTAL {
        return Ok(SetOutcome::Full);
    }
    sqlx::query!(
        "INSERT INTO space_app_data (space_id, key, value, updated_by)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (space_id, key) DO UPDATE
             SET value = EXCLUDED.value, updated_by = EXCLUDED.updated_by, updated_at = now()",
        space,
        key,
        value,
        by,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(SetOutcome::Saved)
}

/// Deletes a value. False if the space isn't a live app space of the
/// board's; deleting a key that isn't there is fine.
pub async fn delete(db: &PgPool, board: Uuid, space: Uuid, key: &str) -> sqlx::Result<bool> {
    if !is_live(db, board, space).await? {
        return Ok(false);
    }
    sqlx::query!("DELETE FROM space_app_data WHERE space_id = $1 AND key = $2", space, key).execute(db).await?;
    Ok(true)
}
