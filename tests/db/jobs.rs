//! `jobs::Lock`: however many processes take part, one runs the background
//! jobs at a time, and the lock frees when its holder goes.

use std::time::Duration;

use backend::jobs::{self, Lock};
use sqlx::PgPool;

#[sqlx::test]
async fn one_holder_at_a_time_until_it_lets_go(pool: PgPool) {
    let first = Lock::try_take(&pool).await.unwrap().expect("nobody holds it yet");
    assert!(Lock::try_take(&pool).await.unwrap().is_none(), "a second process must wait");
    first.release().await.unwrap();
    assert!(Lock::try_take(&pool).await.unwrap().is_some(), "someone else takes over");
}

#[sqlx::test]
async fn a_holder_that_goes_away_frees_it(pool: PgPool) {
    let first = Lock::try_take(&pool).await.unwrap().expect("nobody holds it yet");
    // Its connection just closes, as when the process holding it dies.
    drop(first);
    // Postgres frees it once it notices, which takes a moment.
    for _ in 0..50 {
        if Lock::try_take(&pool).await.unwrap().is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the lock was never freed");
}

#[sqlx::test]
async fn running_says_whether_anyone_holds_it(pool: PgPool) {
    assert!(!jobs::running(&pool).await.unwrap());
    let lock = Lock::try_take(&pool).await.unwrap().expect("nobody holds it yet");
    assert!(jobs::running(&pool).await.unwrap());
    lock.release().await.unwrap();
    assert!(!jobs::running(&pool).await.unwrap());
}
