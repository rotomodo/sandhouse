//! The activity log (see migrations/*_events.sql).

use sqlx::{PgPool, types::Uuid};

use crate::models::event::{EventInput, EventKind, Surface};

/// What the events table keeps, per the privacy policy.
pub const RETENTION_DAYS: i32 = 730;

/// Stores a batch the browser reported, as `user`. Events about posts or
/// people that don't exist (anymore) are dropped rather than failing the
/// batch. Returns how many were stored.
pub async fn record(db: &PgPool, user: Uuid, events: &[EventInput]) -> sqlx::Result<u64> {
    let kinds: Vec<EventKind> = events.iter().map(|e| e.kind).collect();
    let posts: Vec<Option<Uuid>> = events.iter().map(|e| e.post_id).collect();
    let subjects: Vec<Option<Uuid>> = events.iter().map(|e| e.subject_id).collect();
    let surfaces: Vec<Surface> = events.iter().map(|e| e.surface).collect();
    let positions: Vec<Option<i16>> = events.iter().map(|e| e.position).collect();
    let result = sqlx::query!(
        "INSERT INTO events (user_id, kind, post_id, subject_id, surface, position)
         SELECT $1, t.kind, t.post_id, t.subject_id, t.surface, t.position
         FROM unnest($2::event_kind[], $3::uuid[], $4::uuid[], $5::event_surface[], $6::int2[])
              AS t(kind, post_id, subject_id, surface, position)
         WHERE (t.post_id IS NULL OR EXISTS (SELECT 1 FROM posts WHERE id = t.post_id))
           AND (t.subject_id IS NULL OR EXISTS (SELECT 1 FROM users WHERE id = t.subject_id))",
        user,
        &kinds as &[EventKind],
        &posts as &[Option<Uuid>],
        &subjects as &[Option<Uuid>],
        &surfaces as &[Surface],
        &positions as &[Option<i16>],
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

/// One event the server saw happen (a like, a response, an answer to one).
/// A history entry isn't worth failing the action it records, so errors are
/// only logged.
pub async fn log(db: &PgPool, user: Uuid, kind: EventKind, post: Option<Uuid>, subject: Option<Uuid>) {
    let result = sqlx::query!(
        "INSERT INTO events (user_id, kind, post_id, subject_id) VALUES ($1, $2, $3, $4)",
        user,
        kind as EventKind,
        post,
        subject,
    )
    .execute(db)
    .await;
    if let Err(err) = result {
        tracing::warn!(%user, ?kind, "couldn't log event: {err}");
    }
}

/// Deletes events past `RETENTION_DAYS`. Returns how many.
pub async fn prune(db: &PgPool) -> sqlx::Result<u64> {
    let result = sqlx::query!(
        "DELETE FROM events WHERE created_at < now() - make_interval(days => $1)",
        RETENTION_DAYS,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
