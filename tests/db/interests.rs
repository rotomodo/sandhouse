//! `db::interests`: onboarding (how someone will use SandHouse), and
//! interests reaching the embedding worker.

use backend::db;
use models::onboarding::{Intent, StartInput};
use sqlx::PgPool;

use crate::{user, without_username};

const MODEL: &str = "test-model";

fn start(username: &str, intent: Intent) -> StartInput {
    StartInput { username: username.into(), intent }
}

#[sqlx::test]
async fn the_first_screen_saves_the_username_and_intent_and_finishes(pool: PgPool) {
    let new = without_username(&pool, "new@test.invalid").await;
    assert!(!db::interests::onboarded(&pool, new.id).await.unwrap());
    assert_eq!(db::interests::intent(&pool, new.id).await.unwrap(), None);

    let saved = db::interests::start_onboarding(&pool, new.id, &start("maya", Intent::Personal))
        .await
        .unwrap()
        .expect("username is free");
    assert_eq!(saved.username.as_deref(), Some("maya"));
    assert!(db::interests::onboarded(&pool, new.id).await.unwrap());
    assert_eq!(db::interests::intent(&pool, new.id).await.unwrap(), Some(Intent::Personal));

    // Back to it (say, from Back on the next screen): a new answer, the
    // username kept.
    let again = db::interests::start_onboarding(&pool, new.id, &start("", Intent::FindPeople)).await.unwrap().unwrap();
    assert_eq!(again.username.as_deref(), Some("maya"));
    assert_eq!(db::interests::intent(&pool, new.id).await.unwrap(), Some(Intent::FindPeople));
}

#[sqlx::test]
async fn a_taken_username_saves_nothing(pool: PgPool) {
    user(&pool, "maya").await;
    let new = without_username(&pool, "new@test.invalid").await;

    let taken = db::interests::start_onboarding(&pool, new.id, &start("MAYA", Intent::Group)).await.unwrap();
    assert!(taken.is_none());
    // All or nothing: still to do, and no answer kept.
    assert!(!db::interests::onboarded(&pool, new.id).await.unwrap());
    assert_eq!(db::interests::intent(&pool, new.id).await.unwrap(), None);
}

#[sqlx::test]
async fn settings_change_the_intent_and_the_last_screen_sets_the_bio(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    db::interests::set_intent(&pool, maya.id, Intent::Looking).await.unwrap();
    assert!(db::interests::onboarded(&pool, maya.id).await.unwrap(), "answering counts as done");
    db::interests::set_intent(&pool, maya.id, Intent::FindPeople).await.unwrap();
    assert_eq!(db::interests::intent(&pool, maya.id).await.unwrap(), Some(Intent::FindPeople));

    db::interests::set_bio(&pool, maya.id, "Makes games.").await.unwrap();
    db::interests::set_bio(&pool, maya.id, "").await.unwrap();
    let saved = db::users::find_by_id(&pool, maya.id).await.unwrap().unwrap();
    assert_eq!(saved.bio.as_deref(), Some("Makes games."), "empty leaves it alone");
}

#[sqlx::test]
async fn interests_alone_are_enough_to_embed_someone(pool: PgPool) {
    let quiet = user(&pool, "quiet").await;
    let keen = user(&pool, "keen").await;
    db::interests::set_intent(&pool, quiet.id, Intent::Personal).await.unwrap();
    sqlx::query("INSERT INTO user_interests (user_id, kinds, tags) VALUES ($1, '{music}', '{Synths}')")
        .bind(keen.id)
        .execute(&pool)
        .await
        .unwrap();

    let ids = db::embeddings::stale_users(&pool, MODEL, 10).await.unwrap();
    assert_eq!(ids, [keen.id], "nothing to embed for someone who only answered the first question");
    let stale = db::embeddings::user_sources(&pool, MODEL, &ids).await.unwrap();
    assert_eq!(stale[0].tags, ["Synths"]);
}
