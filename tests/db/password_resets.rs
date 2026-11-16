//! `db::password_resets`: "Forgot password?" links.

use backend::db;
use sqlx::PgPool;

use crate::{user, without_username};

#[sqlx::test]
async fn finds_any_account_by_email_in_any_case(pool: PgPool) {
    let maya = user(&pool, "maya").await;

    let found = db::password_resets::find_user_by_email(&pool, "MAYA@test.invalid").await.unwrap();
    assert_eq!(found.map(|u| u.id), Some(maya.id));
    assert!(db::password_resets::find_user_by_email(&pool, "nobody@test.invalid").await.unwrap().is_none());
}

#[sqlx::test]
async fn a_reset_sets_the_password_verifies_the_email_and_signs_out_everywhere(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::sessions::create(&pool, b"session", maya.id, 30).await.unwrap();
    db::password_resets::create(&pool, maya.id, &maya.email, b"token", 60).await.unwrap();

    let reset = db::password_resets::consume(&pool, b"token", "new-hash").await.unwrap().expect("live link");
    assert_eq!(reset.id, maya.id);
    assert!(reset.email_verified);
    assert_eq!(db::passwords::find_by_user(&pool, maya.id).await.unwrap().as_deref(), Some("new-hash"));
    assert!(db::sessions::find_user(&pool, b"session").await.unwrap().is_none());

    // Single use.
    assert!(db::password_resets::consume(&pool, b"token", "other").await.unwrap().is_none());
}

#[sqlx::test]
async fn a_reset_gives_a_google_only_account_a_password(pool: PgPool) {
    let maya = db::users::find_or_create_from_identity(&pool, "google", "sub-1", "maya@test.invalid", None)
        .await
        .unwrap()
        .user;
    assert!(db::passwords::find_by_user(&pool, maya.id).await.unwrap().is_none());
    db::password_resets::create(&pool, maya.id, &maya.email, b"token", 60).await.unwrap();

    db::password_resets::consume(&pool, b"token", "new-hash").await.unwrap().expect("live link");
    assert!(db::passwords::find_by_user(&pool, maya.id).await.unwrap().is_some());
}

#[sqlx::test]
async fn expired_or_replaced_links_change_nothing(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::password_resets::create(&pool, maya.id, &maya.email, b"first", 60).await.unwrap();
    db::password_resets::create(&pool, maya.id, &maya.email, b"second", 60).await.unwrap();
    assert!(db::password_resets::consume(&pool, b"first", "x").await.unwrap().is_none());

    sqlx::query("UPDATE password_resets SET expires_at = now() - interval '1 minute'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(db::password_resets::consume(&pool, b"second", "x").await.unwrap().is_none());
    assert_eq!(db::passwords::find_by_user(&pool, maya.id).await.unwrap().as_deref(), Some("not-a-real-hash"));
}

#[sqlx::test]
async fn a_link_to_an_old_address_dies_after_an_email_change(pool: PgPool) {
    let quiet = without_username(&pool, "old@test.invalid").await;
    db::password_resets::create(&pool, quiet.id, &quiet.email, b"token", 60).await.unwrap();
    db::users::set_email(&pool, quiet.id, "new@test.invalid").await.unwrap().unwrap();

    assert!(db::password_resets::consume(&pool, b"token", "x").await.unwrap().is_none());
    assert_eq!(db::passwords::find_by_user(&pool, quiet.id).await.unwrap().as_deref(), Some("not-a-real-hash"));
}

#[sqlx::test]
async fn links_count_as_recent_for_the_resend_cooldown(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    assert!(!db::password_resets::sent_within(&pool, maya.id, 60.0).await.unwrap());
    db::password_resets::create(&pool, maya.id, &maya.email, b"token", 60).await.unwrap();
    assert!(db::password_resets::sent_within(&pool, maya.id, 60.0).await.unwrap());
}
