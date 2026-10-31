//! Keeps stored vectors in step with posts, people and boards, from the
//! embedding queue (`db::embed_jobs`): triggers queue whatever changed, in
//! the same transaction as the change, and workers here claim jobs a batch
//! at a time, embed what needs it, and finish them.
//!
//! * **Any number of workers.** Each process running the jobs runs one per
//!   copy of the model (`Embedder::copies`), and claiming keeps them all
//!   apart, so adding processes adds workers. Unlike the other jobs, this
//!   doesn't wait for the jobs' lock.
//! * **Woken, not polling.** One listener per process hears `NOTIFY
//!   embed_jobs` and wakes its workers. They also look every `POLL`, and
//!   whenever the listener (re)connects, since a notification sent while
//!   it wasn't listening is gone.
//! * **Nothing is lost.** The queue is only what to look at: a worker reads
//!   the thing as it is, and a job done twice changes nothing (a vector is
//!   kept by its text's hash). A claim lasts `CLAIM`, so a worker that dies
//!   lets its jobs go. Failures are tried again later, `MAX_ATTEMPTS` times.
//!   And `sweep`, every few minutes, queues anything whose vector is missing
//!   or stale that the triggers missed: rows from before the queue, a new
//!   model, an edit some trigger doesn't watch.

use std::{collections::HashMap, sync::Arc, time::Duration};

use sqlx::{PgPool, postgres::PgListener, types::Uuid};
use tokio::{sync::Notify, task::JoinSet};

use super::{Embedder, MODEL_ID, text};
use crate::{
    db::{
        self,
        embed_jobs::{CHANNEL, Job, Target},
    },
    space_order,
};
use models::matching::{MatchProfile, from_slugs};

/// Jobs per claim, and so texts per model call: small, so a burst can't
/// hold the model for long.
const BATCH: i64 = 8;
/// A person's newest open posts that go into their profile text.
const PERSON_POSTS: i64 = 10;
/// How long a claim lasts: far longer than a batch takes.
const CLAIM: Duration = Duration::from_secs(120);
pub const MAX_ATTEMPTS: i32 = 5;
/// How often workers look without being woken.
const POLL: Duration = Duration::from_secs(30);
/// After a database error, or losing the listener.
const AFTER_ERROR: Duration = Duration::from_secs(5);
/// How many stale things of each kind one sweep queues.
const SWEEP: i64 = 500;

/// Runs this process's listener and workers, for good.
pub async fn run(db: PgPool, embedder: Arc<Embedder>) {
    let wake = Arc::new(Notify::new());
    let mut tasks = JoinSet::new();
    tasks.spawn(listen(db.clone(), wake.clone()));
    for _ in 0..embedder.copies() {
        tasks.spawn(work(db.clone(), embedder.clone(), wake.clone()));
    }
    tracing::info!(workers = embedder.copies(), "embedding from the queue");
    // None of them ever returns; if one panics, the rest go on.
    while let Some(ended) = tasks.join_next().await {
        if let Err(err) = ended {
            tracing::error!("an embedding task stopped: {err}");
        }
    }
}

/// Wakes the workers whenever a job's queued, and when it (re)connects.
async fn listen(db: PgPool, wake: Arc<Notify>) {
    loop {
        match PgListener::connect_with(&db).await {
            Ok(mut listener) => match listener.listen(CHANNEL).await {
                Ok(()) => {
                    wake.notify_waiters();
                    loop {
                        match listener.try_recv().await {
                            Ok(Some(_)) => wake.notify_waiters(),
                            // Dropped: the next `try_recv` reconnects, and
                            // what came meanwhile is gone, so look now.
                            Ok(None) => {
                                tracing::warn!("lost the embedding queue's listener; reconnecting");
                                wake.notify_waiters();
                            }
                            Err(err) => {
                                tracing::warn!("hearing of embedding jobs: {err}");
                                break;
                            }
                        }
                    }
                }
                Err(err) => tracing::warn!("listening for embedding jobs: {err}"),
            },
            Err(err) => tracing::warn!("connecting to listen for embedding jobs: {err}"),
        }
        // Without it the workers still look every `POLL`.
        wake.notify_waiters();
        tokio::time::sleep(AFTER_ERROR).await;
    }
}

/// One worker: claims a batch, does it, and again; waits when there's none.
async fn work(db: PgPool, embedder: Arc<Embedder>, wake: Arc<Notify>) {
    loop {
        // Ready for a wake-up before looking, so one that comes while
        // looking isn't missed.
        let woken = wake.notified();
        tokio::pin!(woken);
        woken.as_mut().enable();
        match round(&db, &embedder).await {
            Ok(0) => {
                tokio::select! {
                    () = &mut woken => {}
                    () = tokio::time::sleep(POLL) => {}
                }
            }
            // More may be waiting.
            Ok(_) => {}
            Err(err) => {
                tracing::warn!("embedding queue: {err:#}");
                tokio::time::sleep(AFTER_ERROR).await;
            }
        }
    }
}

/// Claims and does one batch; how many jobs it had.
async fn round(db: &PgPool, embedder: &Arc<Embedder>) -> anyhow::Result<usize> {
    let jobs = db::embed_jobs::claim(db, BATCH, CLAIM.as_secs_f64(), MAX_ATTEMPTS).await?;
    let mut by_target: HashMap<Target, Vec<Job>> = HashMap::new();
    for job in &jobs {
        by_target.entry(job.target).or_default().push(job.clone());
    }
    for (target, group) in by_target {
        let ids: Vec<Uuid> = group.iter().map(|job| job.id).collect();
        let result = match target {
            Target::Post => posts(db, embedder, &ids).await,
            Target::User => people(db, embedder, &ids).await,
            Target::Board => boards(db, embedder, &ids).await,
        };
        match result {
            Ok(()) => {
                for job in &group {
                    db::embed_jobs::done(db, job).await?;
                }
            }
            Err(err) => {
                tracing::warn!(?target, count = group.len(), "embedding: {err:#}");
                let error = format!("{err:#}");
                for job in &group {
                    db::embed_jobs::failed(db, job, &error, MAX_ATTEMPTS).await?;
                }
            }
        }
    }
    Ok(jobs.len())
}

async fn posts(db: &PgPool, embedder: &Arc<Embedder>, ids: &[Uuid]) -> anyhow::Result<()> {
    let sources = db::embeddings::post_sources(db, MODEL_ID, ids).await?;
    let mut changed = Vec::new();
    for post in &sources {
        let doc = text::post(post.kind, &post.title, &post.looking_for, &post.body);
        let hash = text::content_hash(&doc);
        if post.content_hash.as_deref() == Some(hash.as_slice()) {
            db::embeddings::check_post(db, post.id, MODEL_ID, post.updated_at).await?;
        } else {
            changed.push((post, doc, hash));
        }
    }
    if !changed.is_empty() {
        let vectors = embedder.embed(changed.iter().map(|(_, doc, _)| doc.clone()).collect()).await?;
        for ((post, _, hash), vector) in changed.iter().zip(&vectors) {
            db::embeddings::save_post(db, post.id, MODEL_ID, hash, post.updated_at, vector).await?;
        }
        tracing::debug!(count = changed.len(), "embedded posts");
    }
    Ok(())
}

async fn people(db: &PgPool, embedder: &Arc<Embedder>, ids: &[Uuid]) -> anyhow::Result<()> {
    let sources = db::embeddings::user_sources(db, MODEL_ID, ids).await?;
    let mut changed = Vec::new();
    for user in &sources {
        let posts = db::embeddings::open_posts_of(db, user.id, PERSON_POSTS).await?;
        let card = MatchProfile {
            brings: from_slugs(&user.brings),
            brings_other: user.brings_other.clone(),
            ..Default::default()
        };
        let card = text::card(&card.brings_labels(), &user.major);
        let Some(doc) = text::person(user.bio.as_deref(), &user.kinds, &user.tags, &card, &posts) else {
            db::embeddings::delete_user(db, user.id, MODEL_ID).await?;
            continue;
        };
        let hash = text::content_hash(&doc);
        if user.content_hash.as_deref() == Some(hash.as_slice()) {
            db::embeddings::check_user(db, user.id, MODEL_ID, user.version).await?;
        } else {
            changed.push((user, doc, hash));
        }
    }
    if !changed.is_empty() {
        let vectors = embedder.embed(changed.iter().map(|(_, doc, _)| doc.clone()).collect()).await?;
        for ((user, _, hash), vector) in changed.iter().zip(&vectors) {
            db::embeddings::save_user(db, user.id, MODEL_ID, hash, user.version, vector).await?;
        }
        tracing::debug!(count = changed.len(), "embedded people");
    }
    Ok(())
}

/// Boards, and then their place among the clusters (`space_order`).
async fn boards(db: &PgPool, embedder: &Arc<Embedder>, ids: &[Uuid]) -> anyhow::Result<()> {
    let sources = db::embeddings::board_sources(db, MODEL_ID, ids).await?;
    let mut changed = Vec::new();
    for board in &sources {
        let doc = text::board(&board.name, &board.description);
        let hash = text::content_hash(&doc);
        if board.content_hash.as_deref() == Some(hash.as_slice()) {
            db::embeddings::check_board(db, board.id, MODEL_ID, board.updated_at).await?;
        } else {
            changed.push((board, doc, hash));
        }
    }
    if !changed.is_empty() {
        let vectors = embedder.embed(changed.iter().map(|(_, doc, _)| doc.clone()).collect()).await?;
        let mut placed = Vec::with_capacity(changed.len());
        for ((board, _, hash), vector) in changed.iter().zip(vectors) {
            db::embeddings::save_board(db, board.id, MODEL_ID, hash, board.updated_at, &vector).await?;
            placed.push((board.id, vector));
        }
        space_order::place(db, &placed).await?;
        tracing::debug!(count = changed.len(), "embedded boards");
    }
    Ok(())
}

/// Queues what's missing a vector or has a stale one, which the triggers
/// should have queued already, and gives up on jobs whose worker kept
/// dying: one of the jobs that runs on its own (under the jobs' lock), every
/// few minutes. How many it queued.
pub async fn sweep(db: &PgPool) -> anyhow::Result<u64> {
    let mut queued = 0;
    queued += db::embed_jobs::queue(db, Target::Post, &db::embeddings::stale_posts(db, MODEL_ID, SWEEP).await?).await?;
    queued += db::embed_jobs::queue(db, Target::User, &db::embeddings::stale_users(db, MODEL_ID, SWEEP).await?).await?;
    queued += db::embed_jobs::queue(db, Target::Board, &db::embeddings::stale_boards(db, MODEL_ID, SWEEP).await?).await?;
    let stuck = db::embed_jobs::give_up_stuck(db, MAX_ATTEMPTS).await?;
    if stuck > 0 {
        tracing::warn!(count = stuck, "gave up on embedding jobs whose worker never finished them");
    }
    Ok(queued)
}
