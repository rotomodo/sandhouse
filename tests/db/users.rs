//! `db::users`: profiles, usernames and account deletion.

use ant::server::db::{self, link_sites};
use sqlx::PgPool;

use crate::{post, user, without_username};
use ant::models::post::PostKind;

#[sqlx::test]
async fn profiles_are_found_by_username_in_any_case_or_by_id(pool: PgPool) {
    let maya = user(&pool, "maya").await;

    for handle in ["maya", "MAYA", &maya.id.to_string()] {
        let profile = db::users::find_profile(&pool, handle).await.unwrap();
        assert_eq!(profile.map(|p| p.user.id), Some(maya.id), "{handle}");
    }
    assert!(db::users::find_profile(&pool, "nobody").await.unwrap().is_none());
}

#[sqlx::test]
async fn users_without_a_username_have_a_profile_at_their_id(pool: PgPool) {
    let quiet = without_username(&pool, "quiet@test.invalid").await;

    let profile = db::users::find_profile(&pool, &quiet.id.to_string()).await.unwrap().unwrap();
    assert_eq!(profile.user.username, None);
    assert_eq!(profile.user.handle(), quiet.id.to_string());
}

#[sqlx::test]
async fn usernames_are_unique_ignoring_case(pool: PgPool) {
    user(&pool, "maya").await;
    let other = without_username(&pool, "other@test.invalid").await;

    let taken = db::users::set_username(&pool, other.id, "Maya").await.unwrap();
    assert!(taken.is_none());
}

#[sqlx::test]
async fn saving_a_profile_stores_it_and_lists_its_sites(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let links = vec!["https://github.com/maya".to_owned(), "https://maya.itch.io".to_owned()];
    let domains = vec!["github.com".to_owned(), "maya.itch.io".to_owned()];

    let saved = db::users::set_profile(&pool, maya.id, Some("Makes games."), &links, &domains)
        .await
        .unwrap();
    assert_eq!(saved.bio.as_deref(), Some("Makes games."));
    assert_eq!(saved.social_links, links);

    let profile = db::users::find_profile(&pool, "maya").await.unwrap().unwrap();
    assert_eq!(profile.bio.as_deref(), Some("Makes games."));
    assert_eq!(profile.social_links, links);

    // Listed for the icon lookup, not looked up yet.
    for domain in &domains {
        let site = link_sites::find(&pool, domain).await.unwrap().expect("listed");
        assert!(site.fetched_at.is_none());
    }
}

#[sqlx::test]
async fn the_database_caps_bios_and_links_too(pool: PgPool) {
    // ProfileInput::validate stops these first; the constraints are the
    // backstop for anything that skips it.
    let maya = user(&pool, "maya").await;

    let long_bio = "x".repeat(501);
    assert!(db::users::set_profile(&pool, maya.id, Some(&long_bio), &[], &[]).await.is_err());

    let links: Vec<String> = (0..7).map(|i| format!("https://site{i}.test")).collect();
    assert!(db::users::set_profile(&pool, maya.id, None, &links, &[]).await.is_err());
}

#[sqlx::test]
async fn deleting_an_account_deletes_its_posts(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let post = post(&pool, maya.id, PostKind::Game, "Co-op puzzler").await;

    assert!(db::users::delete(&pool, maya.id).await.unwrap());
    assert!(db::posts::find(&pool, None, post).await.unwrap().is_none());
    assert!(db::users::find_profile(&pool, "maya").await.unwrap().is_none());
}

#[sqlx::test]
async fn only_verified_accounts_are_made_admins(pool: PgPool) {
    let ray = user(&pool, "ray").await;
    let reload = async || db::password_resets::find_user_by_email(&pool, &ray.email).await.unwrap().unwrap();

    db::users::make_admin(&pool, ray.id).await.unwrap();
    assert!(!reload().await.is_superuser, "unverified");

    db::email_verifications::create(&pool, ray.id, &ray.email, b"token", 24).await.unwrap();
    db::email_verifications::consume(&pool, b"token").await.unwrap().expect("verified");
    db::users::make_admin(&pool, ray.id).await.unwrap();
    assert!(reload().await.is_superuser);
}
