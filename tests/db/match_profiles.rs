//! `db::match_profiles`: Find people profiles, and who the Find people
//! list shows, filtered, and where you stand with them.

use backend::db::{
    self, blocks, friends,
    match_profiles::{self, FindFilter},
};
use models::{
    friend::Friendship,
    matching::{Listed, MatchProfile, Member},
    post::PostKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{post, user, without_username};

const MODEL: &str = "test-model";

fn ready(works_on: &str, good_at: &str) -> MatchProfile {
    MatchProfile {
        member: Some(Member::Student),
        school: "UMich".into(),
        major: "Business".into(),
        grad_year: Some(2027),
        works_on: works_on.into(),
        good_at: good_at.into(),
        utc_offset: Some(-300),
        open_to_partner: true,
    }
}

async fn listed_as(pool: &PgPool, viewer: Option<Uuid>, filter: &FindFilter<'_>) -> Vec<Listed> {
    match_profiles::find_people(pool, MODEL, viewer, None, filter, 50).await.unwrap()
}

fn names(listed: &[Listed]) -> Vec<&str> {
    listed.iter().map(|l| l.person.user.display_name()).collect()
}

#[sqlx::test]
async fn a_profile_round_trips_and_starts_empty(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    assert_eq!(match_profiles::get(&pool, maya.id).await.unwrap(), MatchProfile::default());

    let card = ready("A climate app", "Design");
    match_profiles::save(&pool, maya.id, &card).await.unwrap();
    assert_eq!(match_profiles::get(&pool, maya.id).await.unwrap(), card);

    // Saving again replaces it whole.
    let changed = MatchProfile { good_at: "Sales".into(), open_to_partner: false, ..card };
    match_profiles::save(&pool, maya.id, &changed).await.unwrap();
    assert_eq!(match_profiles::get(&pool, maya.id).await.unwrap(), changed);

    let long = MatchProfile { works_on: "x".repeat(MatchProfile::MAX_ANSWER + 1), ..changed };
    assert!(match_profiles::save(&pool, maya.id, &long).await.is_err(), "the database has the limit too");
}

#[sqlx::test]
async fn the_list_is_profiles_with_anything_on_them_with_where_you_stand(pool: PgPool) {
    let me = user(&pool, "me").await;
    let jonah = user(&pool, "jonah").await;
    let ines = user(&pool, "ines").await;
    let hidden = user(&pool, "hidden").await;
    let partial = user(&pool, "partial").await;
    let empty = user(&pool, "empty").await;
    let blocked = user(&pool, "blocked").await;
    user(&pool, "no_profile").await;
    let nameless = without_username(&pool, "nameless@test.invalid").await;
    for who in [&me, &jonah, &ines, &blocked] {
        match_profiles::save(&pool, who.id, &ready("A game", "Pixel art")).await.unwrap();
    }
    match_profiles::save(&pool, nameless.id, &ready("A game", "Pixel art")).await.unwrap();
    match_profiles::save(&pool, hidden.id, &MatchProfile { open_to_partner: false, ..ready("A game", "Art") }).await.unwrap();
    let only_good_at = MatchProfile { good_at: "Pixel art".into(), ..Default::default() };
    match_profiles::save(&pool, partial.id, &only_good_at).await.unwrap();
    // Saving filters makes a profile row with nothing on it.
    match_profiles::save_filters(&pool, empty.id, &Default::default(), true).await.unwrap();
    blocks::block(&pool, blocked.id, me.id).await.unwrap();
    friends::request(&pool, me.id, jonah.id).await.unwrap();
    friends::request(&pool, ines.id, me.id).await.unwrap();

    let shown = listed_as(&pool, Some(me.id), &FindFilter::default()).await;
    let who: Vec<_> = shown.iter().map(|l| (l.person.user.display_name(), l.person.friendship)).collect();
    assert_eq!(
        who,
        [("partial", Friendship::None), ("ines", Friendship::Incoming), ("jonah", Friendship::Requested)],
        "newest first"
    );
    assert_eq!(shown[0].card, only_good_at, "a partial profile, as it is");
    assert_eq!(shown[1].card, ready("A game", "Pixel art"));

    // Signed out: everyone listed, no standing.
    let shown = listed_as(&pool, None, &FindFilter::default()).await;
    assert_eq!(names(&shown), ["blocked", "partial", "ines", "jonah", "me"]);
    assert!(shown.iter().all(|l| l.person.friendship == Friendship::None));
}

#[sqlx::test]
async fn search_and_kind_narrow_it(pool: PgPool) {
    let me = user(&pool, "me").await;
    let jonah = user(&pool, "jonah").await;
    let ines = user(&pool, "ines_rides").await;
    match_profiles::save(&pool, jonah.id, &ready("Soil science", "Lab work")).await.unwrap();
    match_profiles::save(&pool, ines.id, &ready("A night train map, 100% open data", "Cycling")).await.unwrap();
    post(&pool, jonah.id, PostKind::Research, "Soil microbes").await;
    sqlx::query("INSERT INTO user_interests (user_id, kinds, tags) VALUES ($1, '{travel}', '{Touring}')")
        .bind(ines.id)
        .execute(&pool)
        .await
        .unwrap();

    let find = |kind: Option<PostKind>, text: Option<&'static str>| {
        let pool = pool.clone();
        async move {
            let filter = FindFilter { kind, text, ..Default::default() };
            names(&listed_as(&pool, Some(me.id), &filter).await).into_iter().map(str::to_owned).collect::<Vec<_>>()
        }
    };
    assert_eq!(find(Some(PostKind::Research), None).await, ["jonah"]);
    assert_eq!(find(Some(PostKind::Travel), None).await, ["ines_rides"]);
    assert_eq!(find(None, Some("night train")).await, ["ines_rides"], "what they want to work on");
    assert_eq!(find(None, Some("lab")).await, ["jonah"], "what they're good at");
    assert_eq!(find(None, Some("touring")).await, ["ines_rides"], "a tag");
    assert_eq!(find(None, Some("JON")).await, ["jonah"]);
    // LIKE's wildcards are taken as they're typed.
    assert_eq!(find(None, Some("100%")).await, ["ines_rides"]);
    assert_eq!(find(None, Some("_")).await, ["ines_rides"]);

    let shown = listed_as(&pool, Some(me.id), &FindFilter::default()).await;
    assert_eq!(shown.iter().find(|l| l.person.user.id == jonah.id).unwrap().person.open_posts, 1);
}

#[sqlx::test]
async fn the_viewers_filters_leave_people_out(pool: PgPool) {
    let me = user(&pool, "me").await;
    let near = user(&pool, "near").await;
    let far = user(&pool, "far").await;
    let elsewhere = user(&pool, "elsewhere").await;
    let unknown = user(&pool, "unknown").await;
    match_profiles::save(&pool, near.id, &ready("A game", "Art")).await.unwrap();
    match_profiles::save(&pool, far.id, &MatchProfile { utc_offset: Some(480), ..ready("A game", "Art") }).await.unwrap();
    let other_school = MatchProfile { school: "UCLA".into(), utc_offset: Some(-420), ..ready("A game", "Art") };
    match_profiles::save(&pool, elsewhere.id, &other_school).await.unwrap();
    match_profiles::save(&pool, unknown.id, &MatchProfile { utc_offset: None, ..ready("A game", "Art") }).await.unwrap();

    let within = |hours| FindFilter {
        mine: models::matching::filters::MatchFilters { max_gap_hours: Some(hours), ..Default::default() },
        my_offset: Some(-300),
        ..Default::default()
    };
    assert_eq!(names(&listed_as(&pool, Some(me.id), &within(0)).await), ["unknown", "near"], "an unknown zone isn't left out");
    assert_eq!(names(&listed_as(&pool, Some(me.id), &within(2)).await), ["unknown", "elsewhere", "near"]);

    let school = FindFilter {
        mine: models::matching::filters::MatchFilters { same_school_only: true, ..Default::default() },
        my_school: "umich",
        ..Default::default()
    };
    assert_eq!(names(&listed_as(&pool, Some(me.id), &school).await), ["unknown", "far", "near"]);

    // Nobody here has a confirmed .edu email.
    let verified = FindFilter {
        mine: models::matching::filters::MatchFilters { verified_only: true, ..Default::default() },
        ..Default::default()
    };
    assert!(listed_as(&pool, Some(me.id), &verified).await.is_empty());
}

/// The database's `match_card_listed` and Rust's `is_listed` are the same
/// rule: listed are exactly the profiles Rust calls listed.
#[sqlx::test]
async fn the_database_and_rust_agree_on_listed(pool: PgPool) {
    let base = ready("A game", "Art");
    let empty = MatchProfile::default();
    let cards = [
        base.clone(),
        MatchProfile { member: Some(Member::Founder), school: String::new(), grad_year: None, ..base.clone() },
        MatchProfile { member: None, ..base.clone() },
        MatchProfile { works_on: String::new(), ..base.clone() },
        MatchProfile { member: Some(Member::Builder), ..empty.clone() },
        MatchProfile { works_on: "A game".into(), ..empty.clone() },
        MatchProfile { good_at: "Art".into(), ..empty.clone() },
        MatchProfile { school: "UMich".into(), major: "Art".into(), grad_year: Some(2027), ..empty.clone() },
        empty,
    ];
    for (i, card) in cards.iter().enumerate() {
        let who = user(&pool, &format!("p{i}")).await;
        match_profiles::save(&pool, who.id, card).await.unwrap();
        assert_eq!(match_profiles::listed(&pool, who.id).await.unwrap(), card.is_listed(), "{card:?}");
    }
    assert_eq!(cards.iter().filter(|card| card.is_listed()).count(), 7);
}

#[sqlx::test]
async fn the_answers_reach_the_embedding_worker(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    match_profiles::save(&pool, maya.id, &ready("A climate app", "Design")).await.unwrap();
    let ids = db::embeddings::stale_users(&pool, MODEL, 10).await.unwrap();
    assert_eq!(ids, [maya.id]);
    let stale = db::embeddings::user_sources(&pool, MODEL, &ids).await.unwrap();
    assert_eq!((stale[0].works_on.as_str(), stale[0].good_at.as_str()), ("A climate app", "Design"));
}
