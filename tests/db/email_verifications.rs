//! `db::email_verifications`: verification links.

use ant::server::db;
use sqlx::PgPool;

use crate::user;

#[sqlx::test]
async fn opening_a_link_verifies_the_email_once(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    assert!(!maya.email_verified);
    db::email_verifications::create(&pool, maya.id, &maya.email, b"token", 24).await.unwrap();

    let verified = db::email_verifications::consume(&pool, b"token").await.unwrap().expect("live link");
    assert_eq!(verified.id, maya.id);
    assert!(verified.email_verified);

    assert!(db::email_verifications::consume(&pool, b"token").await.unwrap().is_none());
}

#[sqlx::test]
async fn a_new_link_replaces_the_old_one(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::email_verifications::create(&pool, maya.id, &maya.email, b"first", 24).await.unwrap();
    db::email_verifications::create(&pool, maya.id, &maya.email, b"second", 24).await.unwrap();

    assert!(db::email_verifications::consume(&pool, b"first").await.unwrap().is_none());
    assert!(db::email_verifications::consume(&pool, b"second").await.unwrap().is_some());
}

#[sqlx::test]
async fn expired_links_verify_nothing(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::email_verifications::create(&pool, maya.id, &maya.email, b"token", 24).await.unwrap();
    sqlx::query("UPDATE email_verifications SET expires_at = now() - interval '1 minute'")
        .execute(&pool)
        .await
        .unwrap();

    assert!(db::email_verifications::consume(&pool, b"token").await.unwrap().is_none());
}

#[sqlx::test]
async fn a_link_to_an_old_address_stops_working_after_an_email_change(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::email_verifications::create(&pool, maya.id, &maya.email, b"token", 24).await.unwrap();
    db::users::set_email(&pool, maya.id, "new@test.invalid").await.unwrap().unwrap();

    assert!(db::email_verifications::consume(&pool, b"token").await.unwrap().is_none());
}

#[sqlx::test]
async fn links_count_as_recent_for_the_resend_cooldown(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    assert!(!db::email_verifications::sent_within(&pool, maya.id, 60.0).await.unwrap());

    db::email_verifications::create(&pool, maya.id, &maya.email, b"token", 24).await.unwrap();
    assert!(db::email_verifications::sent_within(&pool, maya.id, 60.0).await.unwrap());
}
