//! Board history's index (`board_snapshots` and the tables beside it):
//! which snapshots a board has, what each reads, which boards changed
//! since their last one, and pruning. The snapshots themselves are in the
//! file store; see `crate::history`.

use chrono::{DateTime, Utc};
use sqlx::{PgPool, types::Uuid};

use models::{
    history::{BoardSnapshot, SnapshotKind},
    user::PublicUser,
};

/// A board whose spaces changed since its last snapshot, taken over 15
/// minutes ago; `daily` if its last daily one is over a day old (or it
/// has none).
pub struct Due {
    pub board_id: Uuid,
    pub daily: bool,
}

/// Up to `limit` boards due a snapshot, those waited longest first.
pub async fn due(db: &PgPool, limit: i64) -> sqlx::Result<Vec<Due>> {
    sqlx::query_as!(
        Due,
        r#"SELECT board_id, (last_daily_at IS NULL OR last_daily_at < now() - interval '1 day') AS "daily!"
           FROM board_history_state
           WHERE changed AND (last_taken_at IS NULL OR last_taken_at < now() - interval '15 minutes')
           ORDER BY last_taken_at NULLS FIRST
           LIMIT $1"#,
        limit,
    )
    .fetch_all(db)
    .await
}

/// About to read `board` for a snapshot: anything changed from here on
/// marks it changed again, for the next one.
pub async fn start(db: &PgPool, board: Uuid) -> sqlx::Result<()> {
    sqlx::query!("UPDATE board_history_state SET changed = false WHERE board_id = $1", board).execute(db).await?;
    Ok(())
}

/// The manifest of `board`'s latest snapshot (of those kept for good, if
/// `kept_only`), for a new one to build on.
pub async fn base(db: &PgPool, board: Uuid, kept_only: bool) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar!(
        "SELECT manifest_key FROM board_snapshots
         WHERE board_id = $1 AND (NOT $2 OR kind <> 'recent')
         ORDER BY taken_at DESC LIMIT 1",
        board,
        kept_only,
    )
    .fetch_optional(db)
    .await
}

/// A snapshot to record, its objects already in the file store.
pub struct NewSnapshot<'a> {
    pub board: Uuid,
    pub kind: SnapshotKind,
    pub taken_at: DateTime<Utc>,
    pub manifest_key: &'a str,
    pub row_count: i32,
    /// The pack it wrote, and its size; `None` if every row was in one
    /// already.
    pub new_pack: Option<(&'a str, i64)>,
    /// Every pack it reads, the new one included.
    pub packs: &'a [String],
    pub objects: &'a [String],
    pub schema_version: i64,
    pub by: Option<Uuid>,
    /// For a `BeforeRestore`: the snapshot restored, and when it was taken.
    pub restored_to: Option<(Uuid, DateTime<Utc>)>,
}

/// Records a snapshot, with the packs and files it needs, and (for one the
/// background job took) when the board's last was. Returns its id.
pub async fn record(db: &PgPool, new: &NewSnapshot<'_>) -> sqlx::Result<Uuid> {
    let mut tx = db.begin().await?;
    if let Some((key, bytes)) = new.new_pack {
        sqlx::query!(
            "INSERT INTO board_snapshot_packs (key, board_id, bytes) VALUES ($1, $2, $3)",
            key,
            new.board,
            bytes,
        )
        .execute(&mut *tx)
        .await?;
    }
    let id = sqlx::query_scalar!(
        "INSERT INTO board_snapshots
             (board_id, kind, taken_at, manifest_key, row_count, added_bytes, schema_version, by_user,
              restored_to, restored_to_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         RETURNING id",
        new.board,
        new.kind.slug(),
        new.taken_at,
        new.manifest_key,
        new.row_count,
        new.new_pack.map_or(0, |(_, bytes)| bytes),
        new.schema_version,
        new.by,
        new.restored_to.map(|(id, _)| id),
        new.restored_to.map(|(_, at)| at),
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO board_snapshot_refs (snapshot_id, pack_key) SELECT $1, unnest($2::text[])",
        id,
        new.packs,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO board_snapshot_objects (snapshot_id, object_key) SELECT $1, unnest($2::text[])",
        id,
        new.objects,
    )
    .execute(&mut *tx)
    .await?;
    if new.kind != SnapshotKind::BeforeRestore {
        let daily = new.kind == SnapshotKind::Daily;
        sqlx::query!(
            "INSERT INTO board_history_state (board_id, changed, last_taken_at, last_daily_at)
             VALUES ($1, false, $2::timestamptz, CASE WHEN $3 THEN $2::timestamptz END)
             ON CONFLICT (board_id) DO UPDATE
             SET last_taken_at = EXCLUDED.last_taken_at,
                 last_daily_at = COALESCE(EXCLUDED.last_daily_at, board_history_state.last_daily_at)",
            new.board,
            new.taken_at,
            daily,
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// Notes that `board`'s last snapshot was just now, when there was nothing
/// new to keep (its spaces changed and changed back).
pub async fn unchanged(db: &PgPool, board: Uuid) -> sqlx::Result<()> {
    sqlx::query!("UPDATE board_history_state SET last_taken_at = now() WHERE board_id = $1", board).execute(db).await?;
    Ok(())
}

/// `board`'s snapshots of the last `days` days, newest first.
pub async fn list(db: &PgPool, board: Uuid, days: i64) -> sqlx::Result<Vec<BoardSnapshot>> {
    let rows = sqlx::query!(
        r#"SELECT s.id, s.kind, s.taken_at, s.row_count, s.restored_to_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM board_snapshots s LEFT JOIN users u ON u.id = s.by_user
           WHERE s.board_id = $1 AND s.taken_at > now() - make_interval(days => $2)
           ORDER BY s.taken_at DESC"#,
        board,
        days as i32,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            Some(BoardSnapshot {
                id: row.id,
                kind: SnapshotKind::from_slug(&row.kind)?,
                taken_at: row.taken_at,
                row_count: row.row_count,
                by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
                restored_to_at: row.restored_to_at,
            })
        })
        .collect())
}

/// A snapshot of `board`'s from the last `days` days: its manifest's key
/// and when it was taken.
pub async fn find(db: &PgPool, board: Uuid, id: Uuid, days: i64) -> sqlx::Result<Option<(String, DateTime<Utc>)>> {
    let row = sqlx::query!(
        "SELECT manifest_key, taken_at FROM board_snapshots
         WHERE board_id = $1 AND id = $2 AND taken_at > now() - make_interval(days => $3)",
        board,
        id,
        days as i32,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| (row.manifest_key, row.taken_at)))
}

/// Deletes `recent` snapshots older than `recent_days`, then the packs no
/// snapshot reads any more (their objects, and files only those snapshots
/// kept, are queued to go). Returns how many snapshots and packs.
pub async fn prune(db: &PgPool, recent_days: i64) -> sqlx::Result<(u64, u64)> {
    let snapshots = sqlx::query!(
        "DELETE FROM board_snapshots WHERE kind = 'recent' AND taken_at < now() - make_interval(days => $1)",
        recent_days as i32,
    )
    .execute(db)
    .await?
    .rows_affected();
    let packs = sqlx::query!(
        "DELETE FROM board_snapshot_packs p
         WHERE NOT EXISTS (SELECT 1 FROM board_snapshot_refs r WHERE r.pack_key = p.key)"
    )
    .execute(db)
    .await?
    .rows_affected();
    Ok((snapshots, packs))
}
