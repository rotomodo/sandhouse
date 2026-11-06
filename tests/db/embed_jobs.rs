//! `db::embed_jobs`: the embedding queue. Changes queue themselves, workers
//! claim different jobs, a job queued again while it runs runs again, and
//! failures wait and then give up.

use backend::db::{
    boards,
    embed_jobs::{self, Job, Target},
};
use sqlx::{PgPool, types::Uuid};

use crate::{post, user};
use models::post::PostKind;

const MAX: i32 = 5;

async fn waiting(pool: &PgPool, target: Target) -> Vec<Uuid> {
    sqlx::query_scalar!(
        "SELECT id FROM embed_jobs WHERE target = $1 AND failed_at IS NULL ORDER BY id",
        target as Target,
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn ticket(pool: &PgPool, target: Target, id: Uuid) -> i64 {
    sqlx::query_scalar!("SELECT ticket FROM embed_jobs WHERE target = $1 AND id = $2", target as Target, id)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Everything waiting taken off, as if done.
async fn clear(pool: &PgPool) {
    sqlx::query!("DELETE FROM embed_jobs").execute(pool).await.unwrap();
}

#[sqlx::test]
async fn changes_that_alter_the_text_queue_themselves(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Synth club").await.unwrap();
    assert_eq!(waiting(&pool, Target::Board).await, [board], "a new board");

    let before = ticket(&pool, Target::Board, board).await;
    sqlx::query!("UPDATE boards SET description = 'Patching modular synths' WHERE id = $1", board)
        .execute(&pool)
        .await
        .unwrap();
    assert!(ticket(&pool, Target::Board, board).await > before, "queued again, so a worker on it runs it again");

    clear(&pool).await;
    sqlx::query!("UPDATE boards SET color = 2 WHERE id = $1", board).execute(&pool).await.unwrap();
    assert!(waiting(&pool, Target::Board).await.is_empty(), "nothing it embeds changed");

    // A post is its own text, and part of its author's.
    let synth = post(&pool, maya.id, PostKind::Music, "Modular jam").await;
    assert_eq!(waiting(&pool, Target::Post).await, [synth]);
    assert_eq!(waiting(&pool, Target::User).await, [maya.id]);
    clear(&pool).await;
    sqlx::query!("UPDATE users SET bio = 'Knob twiddler' WHERE id = $1", maya.id).execute(&pool).await.unwrap();
    assert_eq!(waiting(&pool, Target::User).await, [maya.id]);
}

#[sqlx::test]
async fn workers_claim_different_jobs_and_expired_claims_go_back(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    for name in ["One", "Two", "Three"] {
        boards::create(&pool, maya.id, name).await.unwrap();
    }
    let first = embed_jobs::claim(&pool, 2, 60.0, MAX).await.unwrap();
    let second = embed_jobs::claim(&pool, 2, 60.0, MAX).await.unwrap();
    assert_eq!((first.len(), second.len()), (2, 1));
    assert!(second.iter().all(|job| first.iter().all(|other| other.id != job.id)));
    assert!(embed_jobs::claim(&pool, 2, 60.0, MAX).await.unwrap().is_empty(), "all claimed");

    // A claim that runs out (its worker died) goes to the next one asking.
    clear(&pool).await;
    let board = boards::create(&pool, maya.id, "Four").await.unwrap();
    let lapsed = embed_jobs::claim(&pool, 1, -1.0, MAX).await.unwrap();
    let again = embed_jobs::claim(&pool, 1, 60.0, MAX).await.unwrap();
    assert_eq!((lapsed[0].id, again[0].id), (board, board));
}

#[sqlx::test]
async fn a_job_queued_again_while_it_runs_runs_again(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Synth club").await.unwrap();
    let job = embed_jobs::claim(&pool, 1, 60.0, MAX).await.unwrap().remove(0);
    sqlx::query!("UPDATE boards SET name = 'Synth society' WHERE id = $1", board).execute(&pool).await.unwrap();
    embed_jobs::done(&pool, &job).await.unwrap();
    let next = embed_jobs::claim(&pool, 1, 60.0, MAX).await.unwrap();
    assert_eq!(next.len(), 1, "the rename still needs embedding");
    embed_jobs::done(&pool, &next[0]).await.unwrap();
    assert!(waiting(&pool, Target::Board).await.is_empty());
}

#[sqlx::test]
async fn failures_wait_then_give_up(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Synth club").await.unwrap();
    let job = embed_jobs::claim(&pool, 1, 60.0, 2).await.unwrap().remove(0);
    embed_jobs::failed(&pool, &job, "model fell over", 2).await.unwrap();
    assert!(embed_jobs::claim(&pool, 1, 60.0, 2).await.unwrap().is_empty(), "waits before trying again");

    // Due again: the second try fails too, and that's the last.
    sqlx::query!("UPDATE embed_jobs SET run_after = now()").execute(&pool).await.unwrap();
    let job = embed_jobs::claim(&pool, 1, 60.0, 2).await.unwrap().remove(0);
    embed_jobs::failed(&pool, &job, "model fell over", 2).await.unwrap();
    sqlx::query!("UPDATE embed_jobs SET run_after = now()").execute(&pool).await.unwrap();
    assert!(embed_jobs::claim(&pool, 1, 60.0, 2).await.unwrap().is_empty());
    assert!(waiting(&pool, Target::Board).await.is_empty(), "given up on");

    // A new change starts it over.
    sqlx::query!("UPDATE boards SET name = 'Synth society' WHERE id = $1", board).execute(&pool).await.unwrap();
    assert_eq!(embed_jobs::claim(&pool, 1, 60.0, 2).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn a_job_whose_worker_keeps_dying_is_given_up_on(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    boards::create(&pool, maya.id, "Synth club").await.unwrap();
    // Claimed, and the worker gone, as often as it's allowed.
    let job: Job = embed_jobs::claim(&pool, 1, -1.0, 1).await.unwrap().remove(0);
    assert!(embed_jobs::claim(&pool, 1, 60.0, 1).await.unwrap().is_empty(), "no more tries");
    assert_eq!(embed_jobs::give_up_stuck(&pool, 1).await.unwrap(), 1);
    assert!(waiting(&pool, job.target).await.is_empty());
}

#[sqlx::test]
async fn the_sweep_adds_whats_missing_without_renewing_whats_there(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Synth club").await.unwrap();
    let before = ticket(&pool, Target::Board, board).await;
    let other = Uuid::new_v4();
    assert_eq!(embed_jobs::queue(&pool, Target::Board, &[board, other]).await.unwrap(), 1);
    assert_eq!(ticket(&pool, Target::Board, board).await, before);
    assert_eq!(embed_jobs::queue(&pool, Target::Board, &[]).await.unwrap(), 0);
}

#[sqlx::test]
async fn the_backlog_counts_whats_due_and_whats_given_up(pool: PgPool) {
    clear(&pool).await;
    let empty = embed_jobs::backlog(&pool).await.unwrap();
    assert_eq!((empty.due, empty.failed, empty.oldest_secs), (0, 0, None));

    let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    embed_jobs::queue(&pool, Target::User, &ids).await.unwrap();
    sqlx::query("UPDATE embed_jobs SET queued_at = now() - interval '20 minutes' WHERE id = $1")
        .bind(ids[0])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE embed_jobs SET failed_at = now() WHERE id = $1").bind(ids[1]).execute(&pool).await.unwrap();

    let backlog = embed_jobs::backlog(&pool).await.unwrap();
    assert_eq!((backlog.due, backlog.failed), (2, 1));
    assert!(backlog.oldest_secs.is_some_and(|secs| secs >= 20.0 * 60.0), "{backlog:?}");
}
