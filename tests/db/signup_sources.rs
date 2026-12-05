//! `db::signup_sources`: which link brought someone, noted at sign-up.

use backend::db;
use sqlx::PgPool;

#[sqlx::test]
async fn a_new_account_keeps_the_first_tag(pool: PgPool) {
    let user = db::users::find_or_create_from_identity(&pool, "google", "g-1", "new@test.invalid", None)
        .await
        .unwrap()
        .user;

    db::signup_sources::record(&pool, user.id, "tiktok").await.unwrap();
    db::signup_sources::record(&pool, user.id, "reddit").await.unwrap();

    assert_eq!(db::signup_sources::find(&pool, user.id).await.unwrap().as_deref(), Some("tiktok"));
}

#[sqlx::test]
async fn an_old_account_signing_in_gets_no_tag(pool: PgPool) {
    let user = db::users::find_or_create_from_identity(&pool, "google", "g-1", "old@test.invalid", None)
        .await
        .unwrap()
        .user;
    sqlx::query("UPDATE users SET created_at = now() - interval '1 day' WHERE id = $1")
        .bind(user.id)
        .execute(&pool)
        .await
        .unwrap();

    db::signup_sources::record(&pool, user.id, "tiktok").await.unwrap();

    assert_eq!(db::signup_sources::find(&pool, user.id).await.unwrap(), None);
}

#[sqlx::test]
async fn guests_get_no_tag(pool: PgPool) {
    let guest = db::guests::create(&pool).await.unwrap();

    db::signup_sources::record(&pool, guest.id, "tiktok").await.unwrap();

    assert_eq!(db::signup_sources::find(&pool, guest.id).await.unwrap(), None);
}

#[sqlx::test]
async fn the_database_refuses_a_tag_parse_would_drop(pool: PgPool) {
    let user = db::users::find_or_create_from_identity(&pool, "google", "g-1", "x@test.invalid", None)
        .await
        .unwrap()
        .user;

    assert!(db::signup_sources::record(&pool, user.id, "Two Words").await.is_err());
}
