//! `db::match_mail`, and the match settings in `db::match_profiles` they
//! sit beside: filters, the Verified student badge, the reminder and
//! "Tell me when one joins".

use backend::db;
use models::matching::{Ambition, Goal, Hours, MatchProfile, Member, Skill, Stage, filters::MatchFilters};
use sqlx::{PgPool, types::Uuid};

use crate::{user, without_username};

fn ready(brings: &[Skill], seeks: &[Skill]) -> MatchProfile {
    MatchProfile {
        member: Some(Member::Student),
        school: "UMich".into(),
        goals: vec![Goal::FindCofounder],
        brings: brings.to_vec(),
        seeks: seeks.to_vec(),
        hours: Some(Hours::From5To10),
        stage: Some(Stage::Idea),
        ambition: Some(Ambition::Venture),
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

    let card = ready(&[Skill::Design], &[Skill::Marketing]);
    db::match_profiles::save(&pool, maya.id, &card).await.unwrap();
    let filters = MatchFilters { verified_only: true, max_gap_hours: Some(2), min_hours: Some(Hours::FullTime), ..Default::default() };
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
        db::match_profiles::save(&pool, who, &ready(&[Skill::Design], &[Skill::Marketing])).await.unwrap();
    }
    assert!(!db::match_profiles::verified_student(&pool, edu.id).await.unwrap(), "not confirmed yet");
    confirmed_days_ago(&pool, edu.id, 0).await;
    confirmed_days_ago(&pool, gmail.id, 0).await;
    assert!(db::match_profiles::verified_student(&pool, edu.id).await.unwrap());
    assert!(!db::match_profiles::verified_student(&pool, gmail.id).await.unwrap());

    let founder = MatchProfile { member: Some(Member::Founder), ..ready(&[Skill::Design], &[]) };
    db::match_profiles::save(&pool, edu.id, &founder).await.unwrap();
    assert!(!db::match_profiles::verified_student(&pool, edu.id).await.unwrap(), "students only");
}

#[sqlx::test]
async fn reminders_go_once_to_confirmed_incomplete_signups_two_days_in(pool: PgPool) {
    let due = user(&pool, "due").await;
    let too_new = user(&pool, "new").await;
    let too_old = user(&pool, "old").await;
    let finished = user(&pool, "finished").await;
    let unconfirmed = user(&pool, "unconfirmed").await;
    confirmed_days_ago(&pool, due.id, 3).await;
    confirmed_days_ago(&pool, too_new.id, 1).await;
    confirmed_days_ago(&pool, too_old.id, 10).await;
    confirmed_days_ago(&pool, finished.id, 3).await;
    db::match_profiles::save(&pool, finished.id, &ready(&[Skill::Design], &[Skill::Marketing])).await.unwrap();
    sqlx::query("UPDATE users SET created_at = now() - interval '3 days' WHERE id = $1")
        .bind(unconfirmed.id)
        .execute(&pool)
        .await
        .unwrap();
    // Half a card is still incomplete.
    db::match_profiles::save(&pool, due.id, &MatchProfile { member: Some(Member::Student), ..Default::default() })
        .await
        .unwrap();

    let sent = db::match_mail::claim_reminders(&pool, 50).await.unwrap();
    let names: Vec<_> = sent.iter().map(|r| r.username.as_deref().unwrap()).collect();
    assert_eq!(names, ["due"]);
    assert!(db::match_mail::claim_reminders(&pool, 50).await.unwrap().is_empty(), "only once");
}

#[sqlx::test]
async fn an_alert_waits_until_claimed_and_can_start_over(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    confirmed_days_ago(&pool, maya.id, 0).await;
    assert!(!db::match_mail::alert_waiting(&pool, maya.id).await.unwrap());

    db::match_mail::set_alert(&pool, maya.id).await.unwrap();
    assert!(db::match_mail::alert_waiting(&pool, maya.id).await.unwrap());
    assert_eq!(db::match_mail::alerts_to_check(&pool, 10).await.unwrap().len(), 1);

    assert!(db::match_mail::claim_alert(&pool, maya.id).await.unwrap());
    assert!(!db::match_mail::claim_alert(&pool, maya.id).await.unwrap(), "only once");
    assert!(db::match_mail::alerts_to_check(&pool, 10).await.unwrap().is_empty());

    db::match_mail::set_alert(&pool, maya.id).await.unwrap();
    assert!(db::match_mail::alert_waiting(&pool, maya.id).await.unwrap());
}

#[sqlx::test]
async fn matches_follow_the_viewers_filters(pool: PgPool) {
    let me = user(&pool, "me").await;
    let leo = user(&pool, "leo").await;
    db::match_profiles::save(&pool, me.id, &ready(&[Skill::Design], &[Skill::Marketing])).await.unwrap();
    db::match_profiles::save(&pool, leo.id, &ready(&[Skill::Marketing], &[Skill::Design])).await.unwrap();

    let matches = db::match_profiles::matches_for(&pool, "model", me.id).await.unwrap().unwrap();
    assert_eq!(matches.exact.len(), 1);
    assert!(!matches.filtered);

    let only_verified = MatchFilters { verified_only: true, ..Default::default() };
    db::match_profiles::save_filters(&pool, me.id, &only_verified, true).await.unwrap();
    db::match_mail::set_alert(&pool, me.id).await.unwrap();
    let matches = db::match_profiles::matches_for(&pool, "model", me.id).await.unwrap().unwrap();
    assert!(matches.exact.is_empty() && matches.more.is_empty());
    assert!(matches.filtered);
    assert!(matches.alert_set);

    let nobody = user(&pool, "nobody").await;
    assert_eq!(db::match_profiles::matches_for(&pool, "model", nobody.id).await.unwrap(), None);
}

#[sqlx::test]
async fn checked_alerts_wait_for_a_card_to_change_and_go_last(pool: PgPool) {
    let (maya, sam) = (user(&pool, "maya").await, user(&pool, "sam").await);
    for who in [maya.id, sam.id] {
        confirmed_days_ago(&pool, who, 0).await;
        db::match_mail::set_alert(&pool, who).await.unwrap();
    }
    let first = |list: Vec<db::match_mail::Recipient>| list.first().map(|r| r.id);

    // Maya asked first, so she's looked at first; once she has been, she
    // waits behind Sam, and with no card saved since, she isn't due at all.
    assert_eq!(first(db::match_mail::alerts_to_check(&pool, 1).await.unwrap()), Some(maya.id));
    db::match_mail::checked_alert(&pool, maya.id).await.unwrap();
    assert_eq!(first(db::match_mail::alerts_to_check(&pool, 1).await.unwrap()), Some(sam.id));
    db::match_mail::checked_alert(&pool, sam.id).await.unwrap();
    assert!(db::match_mail::alerts_to_check(&pool, 10).await.unwrap().is_empty());

    // Someone saving a card makes both due again.
    let leo = user(&pool, "leo").await;
    db::match_profiles::save(&pool, leo.id, &ready(&[Skill::Marketing], &[Skill::Design])).await.unwrap();
    assert_eq!(db::match_mail::alerts_to_check(&pool, 10).await.unwrap().len(), 2);
}

#[sqlx::test]
async fn a_typed_in_role_is_enough_to_skip_the_reminder(pool: PgPool) {
    let editor = user(&pool, "editor").await;
    confirmed_days_ago(&pool, editor.id, 3).await;
    let card = MatchProfile { brings: vec![], brings_other: "Video editor".into(), ..ready(&[Skill::Design], &[Skill::Marketing]) };
    db::match_profiles::save(&pool, editor.id, &card).await.unwrap();
    assert!(card.is_match_ready());
    assert!(db::match_mail::claim_reminders(&pool, 50).await.unwrap().is_empty());
}
