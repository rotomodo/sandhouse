//! `db::interests`: onboarding, and interests reaching the embedding worker.

use ant::{
    models::{onboarding::OnboardingInput, post::PostKind},
    server::db,
};
use sqlx::PgPool;

use crate::{user, without_username};

const MODEL: &str = "test-model";

fn input(username: &str, kinds: &[PostKind], tags: &[&str], bio: &str) -> OnboardingInput {
    OnboardingInput {
        username: username.into(),
        kinds: kinds.to_vec(),
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
        bio: bio.into(),
    }
}

#[sqlx::test]
async fn new_accounts_are_onboarded_once_they_finish(pool: PgPool) {
    let new = without_username(&pool, "new@test.invalid").await;
    assert!(!db::interests::onboarded(&pool, new.id).await.unwrap());

    db::interests::finish_onboarding(&pool, new.id, &OnboardingInput::default())
        .await
        .unwrap()
        .expect("nothing to conflict");
    assert!(db::interests::onboarded(&pool, new.id).await.unwrap());
    // Skipped: done, with nothing picked.
    assert!(db::interests::kinds(&pool, new.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn finishing_saves_the_username_bio_and_interests(pool: PgPool) {
    let new = without_username(&pool, "new@test.invalid").await;

    let saved = db::interests::finish_onboarding(
        &pool,
        new.id,
        &input("maya", &[PostKind::Music, PostKind::Travel], &["Synths"], "I make noise."),
    )
    .await
    .unwrap()
    .expect("username is free");
    assert_eq!(saved.username.as_deref(), Some("maya"));
    assert_eq!(saved.bio.as_deref(), Some("I make noise."));
    assert_eq!(db::interests::kinds(&pool, new.id).await.unwrap(), [PostKind::Music, PostKind::Travel]);
}

#[sqlx::test]
async fn blanks_leave_the_username_and_bio_alone(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::users::set_profile(&pool, maya.id, Some("Makes games."), &[], &[]).await.unwrap();

    let saved = db::interests::finish_onboarding(&pool, maya.id, &input("", &[PostKind::Game], &[], ""))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.username.as_deref(), Some("maya"));
    assert_eq!(saved.bio.as_deref(), Some("Makes games."));
}

#[sqlx::test]
async fn a_taken_username_saves_nothing(pool: PgPool) {
    user(&pool, "maya").await;
    let new = without_username(&pool, "new@test.invalid").await;

    let taken = db::interests::finish_onboarding(&pool, new.id, &input("MAYA", &[PostKind::Art], &[], "Hello."))
        .await
        .unwrap();
    assert!(taken.is_none());
    // All or nothing: still to do, and the bio wasn't kept either.
    assert!(!db::interests::onboarded(&pool, new.id).await.unwrap());
    let unchanged = db::users::find_by_id(&pool, new.id).await.unwrap().unwrap();
    assert_eq!(unchanged.bio, None);
}

#[sqlx::test]
async fn finishing_again_replaces_the_interests(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::interests::finish_onboarding(&pool, maya.id, &input("", &[PostKind::Art, PostKind::Game], &[], ""))
        .await
        .unwrap();
    db::interests::finish_onboarding(&pool, maya.id, &input("", &[PostKind::Research], &[], ""))
        .await
        .unwrap();
    assert_eq!(db::interests::kinds(&pool, maya.id).await.unwrap(), [PostKind::Research]);
}

#[sqlx::test]
async fn interests_alone_are_enough_to_embed_someone(pool: PgPool) {
    let quiet = user(&pool, "quiet").await;
    let keen = user(&pool, "keen").await;
    db::interests::finish_onboarding(&pool, quiet.id, &OnboardingInput::default()).await.unwrap();
    db::interests::finish_onboarding(&pool, keen.id, &input("", &[PostKind::Music], &["Synths"], ""))
        .await
        .unwrap();

    let stale = db::embeddings::stale_users(&pool, MODEL, 10).await.unwrap();
    let ids: Vec<_> = stale.iter().map(|user| user.id).collect();
    assert_eq!(ids, [keen.id], "nothing to embed for someone who skipped");
    assert_eq!(stale[0].kinds, [PostKind::Music]);
    assert_eq!(stale[0].tags, ["Synths"]);
}
