//! Background work: keeping embeddings up to date, pushes to phones
//! (`push`), meeting reminders,
//! folding pages' edits into their snapshots, the new space menu's
//! clusters, the match emails (with email set up), clearing out uploaded
//! files (and moving them to R2), snapshots of boards' spaces (`history`),
//! taking people out of voice calls they're no longer in (`voice_rooms`),
//! and pruning what's past its time.
//!
//! Embedding runs in every process that takes part, side by side: its
//! queue keeps the workers apart (see `embed::worker`), so more processes
//! embed faster. The rest must run once: however many processes start it
//! (every app instance, and `worker`), only one runs those at a time:
//! whichever holds a postgres advisory lock on a connection of its own
//! (from `Pools::direct`: through PgBouncer, a lock would stay on a server
//! connection others then get). The rest wait and try again, so if the one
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

use crate::{
    Pools, db,
    embed::{self, Embedder},
    files::{FileStore, R2},
    history, push, space_order,
    voice::{self, Livekit},
};
use models::history::SnapshotKind;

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
pub fn spawn(pools: Pools, embedder: Option<Arc<Embedder>>) -> JoinHandle<()> {
    tokio::spawn(run(pools, embedder))
}

/// Takes part in running the jobs, for good: embeds from the queue, if it
/// has the model, and meanwhile waits for the lock, runs the other jobs
/// while it's held, and goes back to waiting if it's lost.
pub async fn run(Pools { db, direct }: Pools, embedder: Option<Arc<Embedder>>) {
    let embedding = async {
        if let Some(embedder) = embedder {
            embed::worker::run(db.clone(), embedder).await;
        }
    };
    tokio::join!(embedding, run_once(db.clone(), direct));
}

/// The jobs that must run in one process at a time, under the lock (taken
/// on `direct`); the jobs themselves use `db`.
async fn run_once(db: PgPool, direct: PgPool) {
    loop {
        match Lock::try_take(&direct).await {
            Ok(Some(lock)) => {
                tracing::info!("running the background jobs");
                let jobs = start(&db, &direct);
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

/// Whether some process, anywhere, holds the lock and so runs the jobs:
/// in production, the worker (`/isalive`).
pub async fn running(db: &PgPool) -> sqlx::Result<bool> {
    // A bigint key is kept as two halves, `objsubid` 1. pg_locks shows the
    // whole server's, so only this database's.
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory' AND granted AND objsubid = 1 \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database()) \
         AND (classid::bigint << 32 | objid::bigint) = $1)",
    )
    .bind(LOCK)
    .fetch_one(db)
    .await
}

/// The lock that says this process runs the jobs. It lives as long as its
/// connection: dropping it closes the connection, which frees the lock.
pub struct Lock(PgConnection);

impl Lock {
    /// The lock, if nobody else has it. Takes a connection out of the pool
    /// for good, since an advisory lock belongs to the connection.
    pub async fn try_take(db: &PgPool) -> sqlx::Result<Option<Lock>> {
        let mut conn = db.acquire().await?.detach();
        let got =
            sqlx::query_scalar!(r#"SELECT pg_try_advisory_lock($1) AS "got!""#, LOCK).fetch_one(&mut conn).await?;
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

fn start(db: &PgPool, direct: &PgPool) -> Vec<JoinHandle<()>> {
    let mut jobs = vec![
        tokio::spawn(every_minute(db.clone())),
        tokio::spawn(every_day(db.clone())),
        tokio::spawn(push::run(db.clone(), direct.clone())),
    ];
    match FileStore::from_env(db.clone()) {
        Ok(files) => {
            let files = Arc::new(files);
            jobs.push(tokio::spawn(stored_files(db.clone(), files.clone())));
            jobs.push(tokio::spawn(board_history(db.clone(), files)));
        }
        Err(err) => tracing::warn!("not clearing out uploaded files, nor keeping boards' history: {err:#}"),
    }
    match Livekit::from_env("") {
        Ok(livekit) if livekit.is_set_up() => jobs.push(tokio::spawn(voice_rooms(db.clone(), livekit))),
        Ok(_) => {}
        Err(err) => tracing::warn!("not sweeping voice calls: {err:#}"),
    }
    jobs
}

/// Voice calls, every few seconds: takes anyone out of a channel's room
/// (LiveKit's) who isn't in the channel as the board sees it: they left
/// or moved and the app's hang-up didn't get through, their app stopped
/// checking in, or they were taken off the board. So nobody listens in
/// without showing up, for longer than this and `VOICE_TIMEOUT_SECS`.
async fn voice_rooms(db: PgPool, livekit: Livekit) {
    loop {
        if let Err(err) = sweep_voice_rooms(&db, &livekit).await {
            tracing::warn!("sweeping voice calls: {err}");
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

async fn sweep_voice_rooms(db: &PgPool, livekit: &Livekit) -> anyhow::Result<()> {
    let rooms: Vec<String> =
        livekit.rooms().await?.into_iter().filter(|room| room.num_participants > 0).map(|room| room.name).collect();
    if rooms.is_empty() {
        return Ok(());
    }
    let channels: Vec<uuid::Uuid> = rooms.iter().filter_map(|room| room.parse().ok()).collect();
    let present = db::channels::voice_present(db, &channels).await?;
    for room in rooms {
        let Ok(channel) = room.parse::<uuid::Uuid>() else {
            // Not a channel's: nothing the app lets anyone into.
            tracing::info!(%room, "ending a voice room no channel has");
            livekit.end_room(&room).await?;
            continue;
        };
        let allowed = present.get(&channel).map_or(&[][..], Vec::as_slice);
        for identity in voice::intruders(livekit.participants(&room).await?, allowed) {
            tracing::info!(%room, %identity, "taking someone out of a voice call they're no longer in");
            livekit.remove_from(&room, &identity).await?;
        }
    }
    Ok(())
}

/// Boards' history (`history`), every five minutes: a snapshot of each
/// board whose spaces changed, at most every 15 minutes a board (its first
/// of the day kept for good); once an hour, pruning recent ones past two
/// weeks and the packs nothing reads any more.
async fn board_history(db: PgPool, files: Arc<FileStore>) {
    const BATCH: i64 = 50;
    for pass in 0u64.. {
        match db::history::due(&db, BATCH).await {
            Ok(due) => {
                let mut taken = 0;
                for board in due {
                    let kind = if board.daily { SnapshotKind::Daily } else { SnapshotKind::Recent };
                    match history::take(&files, &db, board.board_id, kind).await {
                        Ok(Some(_)) => taken += 1,
                        Ok(None) => {}
                        Err(err) => tracing::warn!(board = %board.board_id, "taking a snapshot: {err}"),
                    }
                }
                if taken > 0 {
                    tracing::info!(count = taken, "took snapshots of boards");
                }
            }
            Err(err) => tracing::warn!("finding boards to snapshot: {err}"),
        }
        if pass % 12 == 0 {
            match db::history::prune(&db, history::RECENT_DAYS).await {
                Ok((0, 0)) => {}
                Ok((snapshots, packs)) => tracing::info!(snapshots, packs, "pruned boards' history"),
                Err(err) => tracing::warn!("pruning boards' history: {err}"),
            }
        }
        tokio::time::sleep(Duration::from_secs(5 * 60)).await;
    }
}

/// Uploaded files, every ten minutes: deletes files uploaded to channels
/// but never sent within a day; with R2, moves there whatever is still
/// kept in Postgres (files from before R2 was set up); and deletes the
/// objects whose rows went over an hour ago and that nothing can bring
/// back (`FileStore::clear_gone`). One that won't move or delete stays for
/// next time.
async fn stored_files(db: PgPool, files: Arc<FileStore>) {
    loop {
        match db::channel_files::prune_unsent(&db).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "deleted channel files never sent"),
            Err(err) => tracing::warn!("deleting channel files never sent: {err}"),
        }
        if let Some(r2) = files.r2() {
            match move_to_r2(&db, r2).await {
                Ok(0) => {}
                Ok(count) => tracing::info!(count, "moved files from Postgres to R2"),
                Err(err) => tracing::warn!("moving files from Postgres to R2: {err:#}"),
            }
        }
        match files.clear_gone(Duration::from_secs(60 * 60)).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "deleted files nothing uses any more"),
            Err(err) => tracing::warn!("deleting files nothing uses any more: {err}"),
        }
        tokio::time::sleep(Duration::from_secs(10 * 60)).await;
    }
}

/// Moves every object kept in Postgres to R2, one at a time, each deleted
/// from Postgres in the transaction that locked it once R2 has it (see
/// `db::stored_objects::next_to_move`). One R2 won't take is left for next
/// time. Returns how many moved.
async fn move_to_r2(db: &PgPool, r2: &R2) -> sqlx::Result<u64> {
    let mut moved = 0;
    let mut failed = Vec::new();
    loop {
        let mut tx = db.begin().await?;
        let Some(object) = db::stored_objects::next_to_move(&mut tx, &failed).await? else {
            return Ok(moved);
        };
        if let Err(err) = r2.put(&object.key, &object.content_type, object.data).await {
            tracing::warn!("moving {} to R2: {err:#}", object.key);
            failed.push(object.key);
            continue;
        }
        db::stored_objects::moved(&mut tx, &object.key).await?;
        tx.commit().await?;
        moved += 1;
    }
}

/// Meetings' "starting soon" notices and folding space documents' edit
/// logs, every minute; every five, the embedding queue's sweep; and
/// once an hour clearing out what's past: old meetings, and rate limit hits
/// that no longer count. Each reminder goes once however many run this (see
/// `db::meetings::send_reminders`).
async fn every_minute(db: PgPool) {
    for minute in 0u64.. {
        match db::meetings::send_reminders(&db).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "sent meeting reminders"),
            Err(err) => tracing::warn!("sending meeting reminders: {err}"),
        }
        // Space documents' edit logs, into their snapshots
        // (db::space_docs).
        match db::space_docs::fold(&db).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "folded space documents' edits"),
            Err(err) => tracing::warn!("folding space documents' edits: {err}"),
        }
        // Whatever the embedding queue's triggers missed (embed::worker).
        if minute % 5 == 0 {
            match embed::worker::sweep(&db).await {
                Ok(0) => {}
                Ok(count) => tracing::info!(count, "queued stale vectors"),
                Err(err) => tracing::warn!("sweeping for stale vectors: {err:#}"),
            }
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

/// The new space menu's clusters made again (`space_order::rebuild`), and
/// pruning: events past their retention, OAuth leftovers (abandoned
/// sign-ins, expired tokens, apps nobody approved), guests whose session
/// ran out, and spaces' activity older than it counts. Once a day, and at
/// start.
async fn every_day(db: PgPool) {
    loop {
        match space_order::rebuild(&db).await {
            Ok(count) => tracing::info!(count, "grouped boards for the new space menu"),
            Err(err) => tracing::warn!("grouping boards for the new space menu: {err}"),
        }
        match db::space_order::prune_activity(&db, space_order::ACTIVE_DAYS).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "pruned old space activity"),
            Err(err) => tracing::warn!("pruning space activity: {err}"),
        }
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
