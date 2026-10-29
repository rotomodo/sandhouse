//! `db::rate_limits`: hourly caps counted in postgres, so every server
//! shares them.

use backend::db::rate_limits;
use sqlx::PgPool;

#[sqlx::test]
async fn allows_up_to_the_cap_then_refuses(pool: PgPool) {
    for _ in 0..3 {
        assert!(rate_limits::allow(&pool, "contact", "maya", 3).await.unwrap());
    }
    assert!(!rate_limits::allow(&pool, "contact", "maya", 3).await.unwrap());
    // A refusal isn't counted, so it doesn't push the next allowance back.
    let hits: i64 = sqlx::query_scalar("SELECT count(*) FROM rate_limit_hits").fetch_one(&pool).await.unwrap();
    assert_eq!(hits, 3);
}

#[sqlx::test]
async fn each_key_and_bucket_has_its_own_allowance(pool: PgPool) {
    assert!(rate_limits::allow(&pool, "contact", "maya", 1).await.unwrap());
    assert!(!rate_limits::allow(&pool, "contact", "maya", 1).await.unwrap());
    assert!(rate_limits::allow(&pool, "contact", "jonah", 1).await.unwrap());
    assert!(rate_limits::allow(&pool, "oauth_register", "maya", 1).await.unwrap());
}

#[sqlx::test]
async fn hits_count_for_an_hour_then_get_pruned(pool: PgPool) {
    assert!(rate_limits::allow(&pool, "contact", "maya", 1).await.unwrap());
    sqlx::query("UPDATE rate_limit_hits SET at = now() - interval '61 minutes'").execute(&pool).await.unwrap();
    // An hour on, the old hit no longer counts...
    assert!(rate_limits::allow(&pool, "contact", "maya", 1).await.unwrap());
    // ...and pruning drops it, keeping the new one.
    assert_eq!(rate_limits::prune(&pool).await.unwrap(), 1);
    assert!(!rate_limits::allow(&pool, "contact", "maya", 1).await.unwrap());
}

#[sqlx::test]
async fn requests_at_once_cant_go_over_the_cap(pool: PgPool) {
    let tries = (0..20).map(|_| {
        let pool = pool.clone();
        tokio::spawn(async move { rate_limits::allow(&pool, "contact", "", 5).await.unwrap() })
    });
    let mut allowed = 0;
    for task in tries {
        allowed += usize::from(task.await.unwrap());
    }
    assert_eq!(allowed, 5);
}
