//! The embedding queue (migrations/*_embed_jobs.sql): what's waiting to be
//! embedded, claimed by workers a batch at a time (`claim`), then finished
//! (`done`) or put off (`failed`). Triggers fill it as things change; the
//! worker's sweep (`queue`) adds whatever they missed.
//!
//! A claim is a time limit, not a lock held open: a worker that dies lets
//! its jobs go when it passes, for another to take.

use sqlx::{PgPool, types::Uuid};

/// What workers listen on to hear of new jobs.
pub const CHANNEL: &str = "embed_jobs";

/// What a job is for.
#[derive(sqlx::Type, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[sqlx(type_name = "embed_target", rename_all = "lowercase")]
pub enum Target {
    Post,
    User,
    Board,
}

/// A claimed job. `ticket` says which queuing it was, so finishing one
/// queued again meanwhile leaves it to run again.
#[derive(Clone, Debug)]
pub struct Job {
    pub target: Target,
    pub id: Uuid,
    pub ticket: i64,
}

/// Claims up to `limit` jobs that are due, for `secs` seconds: not claimed
/// by anyone else (or their claim's run out), and not tried `max_attempts`
/// times already. Workers claiming at once each get different ones.
pub async fn claim(db: &PgPool, limit: i64, secs: f64, max_attempts: i32) -> sqlx::Result<Vec<Job>> {
    sqlx::query_as!(
        Job,
        r#"UPDATE embed_jobs j
           SET claimed_until = now() + make_interval(secs => $2), attempts = j.attempts + 1
           FROM (SELECT target, id FROM embed_jobs
                 WHERE failed_at IS NULL AND run_after <= now()
                   AND (claimed_until IS NULL OR claimed_until < now())
                   AND attempts < $3
                 ORDER BY run_after
                 LIMIT $1
                 FOR UPDATE SKIP LOCKED) due
           WHERE j.target = due.target AND j.id = due.id
           RETURNING j.target AS "target: Target", j.id, j.ticket"#,
        limit,
        secs,
        max_attempts,
    )
    .fetch_all(db)
    .await
}

/// The job's done: gone from the queue, unless it was queued again while it
/// ran, in which case it's let go to run again.
pub async fn done(db: &PgPool, job: &Job) -> sqlx::Result<()> {
    let deleted = sqlx::query!(
        "DELETE FROM embed_jobs WHERE target = $1 AND id = $2 AND ticket = $3",
        job.target as Target,
        job.id,
        job.ticket,
    )
    .execute(db)
    .await?
    .rows_affected();
    if deleted == 0 {
        sqlx::query!(
            "UPDATE embed_jobs SET claimed_until = NULL WHERE target = $1 AND id = $2",
            job.target as Target,
            job.id
        )
        .execute(db)
        .await?;
    }
    Ok(())
}

/// The job went wrong: tried again later, waiting twice as long each time
/// (30 s, 1 min, 2 min, ... at most an hour), and given up on once it's
/// been tried `max_attempts` times. Queuing it again starts it over.
pub async fn failed(db: &PgPool, job: &Job, error: &str, max_attempts: i32) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE embed_jobs
         SET claimed_until = NULL, last_error = $4,
             run_after = now() + make_interval(secs => least(3600, 30 * power(2, greatest(attempts - 1, 0)))),
             failed_at = CASE WHEN attempts >= $5 THEN now() END
         WHERE target = $1 AND id = $2 AND ticket = $3",
        job.target as Target,
        job.id,
        job.ticket,
        error,
        max_attempts,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Queues these (for the sweep), leaving any already waiting as they are,
/// and wakes the workers; how many were new.
pub async fn queue(db: &PgPool, target: Target, ids: &[Uuid]) -> sqlx::Result<u64> {
    if ids.is_empty() {
        return Ok(0);
    }
    let mut tx = db.begin().await?;
    let added = sqlx::query!(
        "INSERT INTO embed_jobs (target, id) SELECT $1, unnest($2::uuid[]) ON CONFLICT DO NOTHING",
        target as Target,
        ids,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if added > 0 {
        sqlx::query!("SELECT pg_notify($1, '')", CHANNEL).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(added)
}

/// Gives up on jobs whose last claim ran out on their last attempt (their
/// worker kept dying on them, say): `claim` won't take them again. How many.
pub async fn give_up_stuck(db: &PgPool, max_attempts: i32) -> sqlx::Result<u64> {
    Ok(sqlx::query!(
        "UPDATE embed_jobs SET failed_at = now(), claimed_until = NULL,
                last_error = coalesce(last_error, 'its worker never finished it')
         WHERE failed_at IS NULL AND attempts >= $1 AND claimed_until < now()",
        max_attempts,
    )
    .execute(db)
    .await?
    .rows_affected())
}

/// How far behind the queue is (`/isalive`).
#[derive(Clone, Debug, PartialEq, sqlx::FromRow)]
pub struct Backlog {
    /// Due now, and not given up on.
    pub due: i64,
    /// How long the oldest of those has waited, in seconds.
    pub oldest_secs: Option<f64>,
    /// Given up on, after too many attempts.
    pub failed: i64,
}

pub async fn backlog(db: &PgPool) -> sqlx::Result<Backlog> {
    sqlx::query_as::<_, Backlog>(
        "SELECT count(*) FILTER (WHERE failed_at IS NULL AND run_after <= now()) AS due, \
                EXTRACT(EPOCH FROM now() - min(queued_at) FILTER (WHERE failed_at IS NULL AND run_after <= now()))::float8 \
                    AS oldest_secs, \
                count(*) FILTER (WHERE failed_at IS NOT NULL) AS failed \
         FROM embed_jobs",
    )
    .fetch_one(db)
    .await
}
