//! Background work: keeping embeddings up to date, meeting reminders,
//! folding pages' edits into their snapshots, and pruning what's past its
//! time.
//!
//! However many processes start it (every app instance, and `worker`),
//! only one runs it at a time: whichever holds a postgres advisory lock on
//! a connection of its own. The rest wait and try again, so if the one
//! running it stops (or loses its connection, which frees the lock), another
//! takes over within `RETRY`. Each job is also safe to run twice (a
//! reminder is claimed before it's sent; pruning just deletes), so a brief
//! overlap during a handover does no harm.
//!
//! `JOBS=off` keeps a process out of the running altogether: in production,
//! the app instances can leave the jobs (and the CPU the embedding model
//! takes) to `worker`.

use std::{env, sync::Arc, time::Duration};

use sqlx::{Connection, PgConnection, PgPool};
use tokio::task::JoinHandle;

use crate::{db, embed::{self, Embedder}};

/// The advisory lock's key: any number no other lock uses ("antjobs!").
const LOCK: i64 = 0x616e_746a_6f62_7321;
/// How often a waiting process tries for the lock, and the one holding it
/// checks its connection is still there.
const RETRY: Duration = Duration::from_secs(30);
/// How long that check may take before the connection counts as gone.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether this process should take part (`JOBS`, on unless `off`).
pub fn enabled() -> bool {
    !env::var("JOBS").is_ok_and(|jobs| jobs.trim().eq_ignore_ascii_case("off"))
}

/// Takes part in running the jobs, in the background, for good.
pub fn spawn(db: PgPool, embedder: Option<Arc<Embedder>>) -> JoinHandle<()> {
    tokio::spawn(run(db, embedder))
}

/// Takes part in running the jobs, for good: waits for the lock, runs the
/// jobs while it's held, and goes back to waiting if it's lost.
pub async fn run(db: PgPool, embedder: Option<Arc<Embedder>>) {
    loop {
        match Lock::try_take(&db).await {
            Ok(Some(lock)) => {
                tracing::info!("running the background jobs");
                let jobs = start(&db, embedder.clone());
                lock.held().await;
                for job in jobs {
                    job.abort();
                }
                tracing::warn!("lost the background jobs' lock; stopped them");
            }
            // Someone else is running them.
            Ok(None) => {}
            Err(err) => tracing::warn!("trying for the background jobs' lock: {err}"),
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// The lock that says this process runs the jobs. It lives as long as its
/// connection: dropping it closes the connection, which frees the lock.
pub struct Lock(PgConnection);

impl Lock {
    /// The lock, if nobody else has it. Takes a connection out of the pool
    /// for good, since an advisory lock belongs to the connection.
    pub async fn try_take(db: &PgPool) -> sqlx::Result<Option<Lock>> {
        let mut conn = db.acquire().await?.detach();
        let got = sqlx::query_scalar!(r#"SELECT pg_try_advisory_lock($1) AS "got!""#, LOCK).fetch_one(&mut conn).await?;
        Ok(got.then_some(Lock(conn)))
    }

    /// Lets go now, rather than whenever postgres notices the connection
    /// closed.
    pub async fn release(mut self) -> sqlx::Result<()> {
        sqlx::query_scalar!(r#"SELECT pg_advisory_unlock($1) AS "released!""#, LOCK).fetch_one(&mut self.0).await?;
        self.0.close().await
    }

    /// Returns once the connection is gone (postgres restarted, the network
    /// dropped), and with it the lock.
    async fn held(mut self) {
        loop {
            tokio::time::sleep(RETRY).await;
            match tokio::time::timeout(CHECK_TIMEOUT, self.0.ping()).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    tracing::warn!("the background jobs' connection: {err}");
                    return;
                }
                Err(_) => {
                    tracing::warn!("the background jobs' connection stopped answering");
                    return;
                }
            }
        }
    }
}

fn start(db: &PgPool, embedder: Option<Arc<Embedder>>) -> Vec<JoinHandle<()>> {
    let mut jobs = vec![tokio::spawn(every_minute(db.clone())), tokio::spawn(every_day(db.clone()))];
    if let Some(embedder) = embedder {
        jobs.push(embed::worker::spawn(db.clone(), embedder));
    }
    jobs
}

/// Meetings' "starting soon" notices and folding pages' edit logs, every
/// minute, and once an hour clearing out what's past: old meetings, and
/// rate limit hits that no longer count. Each reminder goes once however many run this (see
/// `db::meetings::send_reminders`).
async fn every_minute(db: PgPool) {
    for minute in 0u64.. {
        match db::meetings::send_reminders(&db).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "sent meeting reminders"),
            Err(err) => tracing::warn!("sending meeting reminders: {err}"),
        }
        // Pages' edit logs, into their snapshots (db::page_docs).
        match db::page_docs::fold(&db).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "folded pages' edits"),
            Err(err) => tracing::warn!("folding pages' edits: {err}"),
        }
        if minute % 60 == 0 {
            if let Err(err) = db::meetings::prune(&db).await {
                tracing::warn!("pruning meetings: {err}");
            }
            if let Err(err) = db::rate_limits::prune(&db).await {
                tracing::warn!("pruning rate limit hits: {err}");
            }
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

/// Events past their retention, OAuth leftovers (abandoned sign-ins,
/// expired tokens, apps nobody approved), and guests whose session ran out,
/// once a day.
async fn every_day(db: PgPool) {
    loop {
        match db::events::prune(&db).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "pruned old events"),
            Err(err) => tracing::warn!("pruning events: {err}"),
        }
        match db::oauth::prune(&db).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "pruned old OAuth rows"),
            Err(err) => tracing::warn!("pruning OAuth rows: {err}"),
        }
        match db::guests::sweep(&db).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "deleted expired guests"),
            Err(err) => tracing::warn!("deleting expired guests: {err}"),
        }
        tokio::time::sleep(Duration::from_secs(24 * 60 * 60)).await;
    }
}
