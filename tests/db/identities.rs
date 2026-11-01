//! `db::identities`: the Apple refresh tokens kept for revoking.

use backend::db;
use sqlx::PgPool;

#[sqlx::test]
async fn the_latest_refresh_token_is_kept_per_identity(pool: PgPool) {
    let user = db::users::find_or_create_from_identity(&pool, "apple", "001.abc", "x7@privaterelay.appleid.com", None)
        .await
        .unwrap();
    db::users::find_or_create_from_identity(&pool, "google", "g-1", "x7@privaterelay.appleid.com", None)
        .await
        .unwrap();
    assert!(db::identities::refresh_tokens(&pool, user.id, "apple").await.unwrap().is_empty());

    db::identities::set_refresh_token(&pool, "apple", "001.abc", "first").await.unwrap();
    db::identities::set_refresh_token(&pool, "apple", "001.abc", "second").await.unwrap();
    // Another provider's identity on the same account isn't Apple's.
    db::identities::set_refresh_token(&pool, "google", "g-1", "google-token").await.unwrap();

    assert_eq!(db::identities::refresh_tokens(&pool, user.id, "apple").await.unwrap(), ["second"]);
}

#[sqlx::test]
async fn tokens_go_with_the_account(pool: PgPool) {
    let user = db::users::find_or_create_from_identity(&pool, "apple", "001.abc", "gone@test.invalid", None)
        .await
        .unwrap();
    db::identities::set_refresh_token(&pool, "apple", "001.abc", "token").await.unwrap();

    db::users::delete(&pool, user.id).await.unwrap();

    assert!(db::identities::refresh_tokens(&pool, user.id, "apple").await.unwrap().is_empty());
}
