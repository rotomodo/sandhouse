//! The match settings in `db::match_profiles`: filters and the Verified
//! student badge.

use backend::db::{self, match_profiles::FindFilter};
use models::matching::{MatchProfile, Member, filters::MatchFilters};
use sqlx::{PgPool, types::Uuid};

use crate::{user, without_username};

fn ready() -> MatchProfile {
    MatchProfile {
        member: Some(Member::Student),
        school: "UMich".into(),
        works_on: "A climate app".into(),
        good_at: "Design".into(),
        ..Default::default()
    }
}

/// A state the app reaches over time: confirmed, signed up `days` ago.
async fn confirmed_days_ago(pool: &PgPool, user: Uuid, days: i32) {
    sqlx::query("UPDATE users SET email_verified = true, created_at = now() - make_interval(days => $2) WHERE id = $1")
        .bind(user)
        .bind(days)
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test]
async fn filters_save_apart_from_the_card(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    assert_eq!(db::match_profiles::filters(&pool, maya.id).await.unwrap(), MatchFilters::default());

    let card = ready();
    db::match_profiles::save(&pool, maya.id, &card).await.unwrap();
    let filters = MatchFilters { verified_only: true, max_gap_hours: Some(2), ..Default::default() };
    db::match_profiles::save_filters(&pool, maya.id, &filters, true).await.unwrap();
    assert_eq!(db::match_profiles::filters(&pool, maya.id).await.unwrap(), filters);
    assert_eq!(db::match_profiles::get(&pool, maya.id).await.unwrap(), card);

    // Saving the card again keeps the filters.
    db::match_profiles::save(&pool, maya.id, &MatchProfile { open_to_partner: false, ..card }).await.unwrap();
    assert_eq!(db::match_profiles::filters(&pool, maya.id).await.unwrap(), filters);
}

#[sqlx::test]
async fn only_confirmed_edu_students_are_verified(pool: PgPool) {
    let edu = without_username(&pool, "maya@umich.edu").await;
    let gmail = without_username(&pool, "jonah@gmail.com").await;
    for who in [edu.id, gmail.id] {
        db::match_profiles::save(&pool, who, &ready()).await.unwrap();
    }
    assert!(!db::match_profiles::verified_student(&pool, edu.id).await.unwrap(), "not confirmed yet");
    confirmed_days_ago(&pool, edu.id, 0).await;
    confirmed_days_ago(&pool, gmail.id, 0).await;
    assert!(db::match_profiles::verified_student(&pool, edu.id).await.unwrap());
    assert!(!db::match_profiles::verified_student(&pool, gmail.id).await.unwrap());

    let founder = MatchProfile { member: Some(Member::Founder), ..ready() };
    db::match_profiles::save(&pool, edu.id, &founder).await.unwrap();
    assert!(!db::match_profiles::verified_student(&pool, edu.id).await.unwrap(), "students only");
}

#[sqlx::test]
async fn only_verified_students_shows_confirmed_edu_students(pool: PgPool) {
    let me = user(&pool, "me").await;
    let edu = without_username(&pool, "maya@umich.edu").await;
    db::users::set_username(&pool, edu.id, "maya").await.unwrap().unwrap();
    let leo = user(&pool, "leo").await;
    for who in [edu.id, leo.id] {
        db::match_profiles::save(&pool, who, &ready()).await.unwrap();
    }
    confirmed_days_ago(&pool, edu.id, 0).await;

    let filter = FindFilter { mine: MatchFilters { verified_only: true, ..Default::default() }, ..Default::default() };
    let shown = db::match_profiles::find_people(&pool, "model", Some(me.id), None, &filter, 10).await.unwrap();
    let who: Vec<_> = shown.iter().map(|l| (l.person.user.display_name(), l.verified_student)).collect();
    assert_eq!(who, [("maya", true)]);
}
