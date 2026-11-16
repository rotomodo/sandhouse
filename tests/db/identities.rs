//! `db::identities`: the Apple refresh tokens kept for revoking.

use backend::db::{self, identities::RefreshToken};
use sqlx::PgPool;

fn kept(token: &str, client: &str) -> RefreshToken {
    RefreshToken { token: token.into(), client: Some(client.into()) }
}

#[sqlx::test]
async fn the_latest_refresh_token_is_kept_per_identity(pool: PgPool) {
    let user = db::users::find_or_create_from_identity(&pool, "apple", "001.abc", "x7@privaterelay.appleid.com", None)
        .await
        .unwrap()
        .user;
    db::users::find_or_create_from_identity(&pool, "google", "g-1", "x7@privaterelay.appleid.com", None)
        .await
        .unwrap();
    assert!(db::identities::refresh_tokens(&pool, user.id, "apple").await.unwrap().is_empty());

    db::identities::set_refresh_token(&pool, "apple", "001.abc", "first", "app.sandhouse").await.unwrap();
    // The Mac app's browser sign-in, with the Services ID.
    db::identities::set_refresh_token(&pool, "apple", "001.abc", "second", "app.sandhouse.web").await.unwrap();
    // Another provider's identity on the same account isn't Apple's.
    db::identities::set_refresh_token(&pool, "google", "g-1", "google-token", "google").await.unwrap();

    assert_eq!(
        db::identities::refresh_tokens(&pool, user.id, "apple").await.unwrap(),
        [kept("second", "app.sandhouse.web")]
    );
}

#[sqlx::test]
async fn tokens_kept_before_the_client_was_have_none(pool: PgPool) {
    let user = db::users::find_or_create_from_identity(&pool, "apple", "001.abc", "old@test.invalid", None)
        .await
        .unwrap()
        .user;
    sqlx::query("UPDATE user_identities SET refresh_token = 'old' WHERE subject = '001.abc'")
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(
        db::identities::refresh_tokens(&pool, user.id, "apple").await.unwrap(),
        [RefreshToken { token: "old".into(), client: None }]
    );
}

#[sqlx::test]
async fn tokens_go_with_the_account(pool: PgPool) {
    let user = db::users::find_or_create_from_identity(&pool, "apple", "001.abc", "gone@test.invalid", None)
        .await
        .unwrap()
        .user;
    db::identities::set_refresh_token(&pool, "apple", "001.abc", "token", "app.sandhouse").await.unwrap();

    db::users::delete(&pool, user.id).await.unwrap();

    assert!(db::identities::refresh_tokens(&pool, user.id, "apple").await.unwrap().is_empty());
}
