//! `db::match_profiles`: match cards, and who's in the Matches pool.

use backend::db;
use models::{
    matching::{Ambition, Goal, Hours, MatchProfile, Member, Skill, Stage, strength::Level},
    onboarding::OnboardingInput,
};
use sqlx::PgPool;

use crate::user;

fn ready(brings: &[Skill], seeks: &[Skill]) -> MatchProfile {
    MatchProfile {
        member: Some(Member::Student),
        school: "UMich".into(),
        major: "Business".into(),
        grad_year: Some(2027),
        goals: vec![Goal::FindCofounder],
        brings: brings.to_vec(),
        seeks: seeks.to_vec(),
        hours: Some(Hours::From5To10),
        stage: Some(Stage::Idea),
        ambition: Some(Ambition::Venture),
        utc_offset: Some(-300),
        open_to_partner: true,
        ..Default::default()
    }
}

#[sqlx::test]
async fn a_card_round_trips_and_starts_empty(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    assert_eq!(db::match_profiles::get(&pool, maya.id).await.unwrap(), MatchProfile::default());

    let card = ready(&[Skill::Design], &[Skill::Marketing]);
    db::match_profiles::save(&pool, maya.id, &card).await.unwrap();
    assert_eq!(db::match_profiles::get(&pool, maya.id).await.unwrap(), card);

    // Saving again replaces it whole.
    let changed = MatchProfile { seeks: vec![Skill::Sales], open_to_partner: false, ..card };
    db::match_profiles::save(&pool, maya.id, &changed).await.unwrap();
    assert_eq!(db::match_profiles::get(&pool, maya.id).await.unwrap(), changed);
}

#[sqlx::test]
async fn strength_counts_interests_and_links(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (_, strength) = db::match_profiles::strength(&pool, maya.id).await.unwrap();
    assert_eq!(strength.level, Level::Incomplete);

    db::match_profiles::save(&pool, maya.id, &ready(&[Skill::Design], &[Skill::Marketing])).await.unwrap();
    let (_, strength) = db::match_profiles::strength(&pool, maya.id).await.unwrap();
    assert_eq!(strength.level, Level::MatchReady);

    let input = OnboardingInput { tags: vec!["Climate".into()], ..Default::default() };
    db::interests::finish_onboarding(&pool, maya.id, &input).await.unwrap();
    let extras = db::match_profiles::extras(&pool, maya.id).await.unwrap();
    assert!(extras.has_interests);
    assert!(!extras.has_links);
}

#[sqlx::test]
async fn the_pool_leaves_out_the_viewer_blocked_closed_and_unfinished(pool: PgPool) {
    let me = user(&pool, "me").await;
    let fits = user(&pool, "fits").await;
    let closed = user(&pool, "closed").await;
    let unfinished = user(&pool, "unfinished").await;
    let blocked = user(&pool, "blocked").await;
    let card = ready(&[Skill::Marketing], &[Skill::Design]);
    for who in [&me, &fits, &blocked] {
        db::match_profiles::save(&pool, who.id, &card).await.unwrap();
    }
    db::match_profiles::save(&pool, closed.id, &MatchProfile { open_to_partner: false, ..card.clone() }).await.unwrap();
    db::match_profiles::save(&pool, unfinished.id, &MatchProfile { hours: None, ..card.clone() }).await.unwrap();
    db::blocks::block(&pool, me.id, blocked.id).await.unwrap();

    let candidates = db::match_profiles::pool(&pool, "model", me.id, None, 50).await.unwrap();
    let names: Vec<&str> = candidates.iter().map(|c| c.person.user.display_name()).collect();
    assert_eq!(names, ["fits"]);
    assert_eq!(candidates[0].card, card);
}

#[sqlx::test]
async fn seeking_you_counts_who_needs_what_you_bring(pool: PgPool) {
    let me = user(&pool, "me").await;
    let wants_design = user(&pool, "wants").await;
    let wants_sales = user(&pool, "other").await;
    let wants_editor = user(&pool, "typed").await;
    let blocker = user(&pool, "blocker").await;
    db::match_profiles::save(&pool, wants_design.id, &ready(&[Skill::Marketing], &[Skill::Design])).await.unwrap();
    db::match_profiles::save(&pool, wants_sales.id, &ready(&[Skill::Marketing], &[Skill::Sales])).await.unwrap();
    let typed = MatchProfile { seeks: vec![], seeks_other: "a video editor".into(), ..ready(&[Skill::Marketing], &[]) };
    db::match_profiles::save(&pool, wants_editor.id, &typed).await.unwrap();
    db::match_profiles::save(&pool, blocker.id, &ready(&[Skill::Marketing], &[Skill::Design])).await.unwrap();
    db::blocks::block(&pool, blocker.id, me.id).await.unwrap();

    let card = MatchProfile { brings: vec![Skill::Design, Skill::Product], brings_other: "Video editing".into(), ..Default::default() };
    // Design, and the typed-in role; not Sales, and not someone who blocked me.
    assert_eq!(db::match_profiles::seeking_you(&pool, me.id, &card).await.unwrap(), 2);
    assert_eq!(db::match_profiles::seeking_you(&pool, me.id, &MatchProfile::default()).await.unwrap(), 0);
}

#[sqlx::test]
async fn the_most_sought_roles_count_people_open_to_partners(pool: PgPool) {
    let cards = [
        ("anna", ready(&[Skill::Marketing], &[Skill::Design])),
        ("bram", ready(&[Skill::Sales], &[Skill::Design, Skill::Backend])),
        ("cleo", ready(&[Skill::Design], &[Skill::Backend])),
        ("closed", MatchProfile { open_to_partner: false, ..ready(&[Skill::Design], &[Skill::Sales]) }),
    ];
    for (name, card) in &cards {
        let who = user(&pool, name).await;
        db::match_profiles::save(&pool, who.id, card).await.unwrap();
    }
    let sought = db::match_profiles::most_sought(&pool, 3).await.unwrap();
    assert_eq!(sought, [(Skill::Backend, 2), (Skill::Design, 2)], "ties by slug; nobody closed counted");
    assert_eq!(db::match_profiles::most_sought(&pool, 1).await.unwrap().len(), 1);
}

/// The database's `match_card_ready` and Rust's `is_match_ready` are the
/// same rule: the pool includes exactly the cards Rust calls match-ready.
#[sqlx::test]
async fn the_pool_and_rust_agree_on_match_ready(pool: PgPool) {
    let me = user(&pool, "me").await;
    let base = ready(&[Skill::Design], &[Skill::Marketing]);
    let cards = [
        base.clone(),
        MatchProfile { brings: vec![], brings_other: "Hardware".into(), ..base.clone() },
        MatchProfile { brings: vec![], ..base.clone() },
        MatchProfile { seeks: vec![], ..base.clone() },
        MatchProfile { seeks: vec![], goals: vec![Goal::MeetPeople], ..base.clone() },
        MatchProfile { seeks: vec![], seeks_other: "Legal".into(), ..base.clone() },
        MatchProfile { goals: vec![], ..base.clone() },
        MatchProfile { member: None, ..base.clone() },
        MatchProfile { hours: None, ..base.clone() },
        MatchProfile { stage: None, ..base.clone() },
        MatchProfile { ambition: None, ..base.clone() },
    ];
    let mut expected = Vec::new();
    for (i, card) in cards.iter().enumerate() {
        let who = user(&pool, &format!("p{i}")).await;
        db::match_profiles::save(&pool, who.id, card).await.unwrap();
        if card.is_match_ready() {
            expected.push(who.id);
        }
    }
    let mut got: Vec<_> = db::match_profiles::pool(&pool, "", me.id, None, 100).await.unwrap().iter().map(|c| c.person.user.id).collect();
    got.sort();
    expected.sort();
    assert_eq!(got, expected);
    assert_eq!(expected.len(), 4, "the full card, typed-in brings, typed-in seeks, and meeting people without seeks");
}

#[sqlx::test]
async fn skipping_keeps_what_was_picked(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let input = OnboardingInput { tags: vec!["Rust".into()], ..Default::default() };
    db::interests::finish_onboarding(&pool, maya.id, &input).await.unwrap();
    db::interests::skip_onboarding(&pool, maya.id).await.unwrap();
    assert!(db::interests::onboarded(&pool, maya.id).await.unwrap());
    assert_eq!(db::interests::get(&pool, maya.id).await.unwrap().1, ["Rust"]);
}

#[sqlx::test]
async fn typed_in_roles_save_and_count_toward_the_limit(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let leo = user(&pool, "leo").await;
    let card = MatchProfile { seeks_other: "Video editing".into(), ..ready(&[Skill::Design], &[]) };
    db::match_profiles::save(&pool, maya.id, &card).await.unwrap();
    assert_eq!(db::match_profiles::get(&pool, maya.id).await.unwrap(), card);

    // Someone who only brings a typed-in role is still in the pool.
    let editor = MatchProfile { brings_other: "Video editor".into(), ..ready(&[], &[Skill::Design]) };
    db::match_profiles::save(&pool, leo.id, &editor).await.unwrap();
    let matches = db::match_profiles::matches_for(&pool, "model", maya.id).await.unwrap().unwrap();
    assert_eq!(matches.exact.len(), 1);
    assert_eq!(matches.exact[0].card.brings_other, "Video editor");

    let four = MatchProfile { brings_other: "Legal".into(), ..ready(&[Skill::Design, Skill::Ops, Skill::Sales], &[]) };
    assert!(db::match_profiles::save(&pool, maya.id, &four).await.is_err(), "the database counts Other too");
}
