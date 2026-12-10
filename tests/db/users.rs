//! `db::users`: profiles, usernames, provider sign-ins and account deletion.

use backend::{
    actions::Actor,
    db::{self, link_sites},
};
use sqlx::{PgPool, types::Uuid};

use crate::{post, space_of, user, without_username};
use models::{
    admin::{SourceFilter, UserFilter},
    diagram::DiagramDoc,
    post::PostKind,
    slides::SlideDoc,
    space::SpaceKind,
    study::{CardInput, QuizInput, QuizQuestion},
    work_item::{WorkItemInput, WorkItemState},
};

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
async fn a_profile_saves_its_name_and_bio_together_or_not_at_all(pool: PgPool) {
    use db::users::About;

    user(&pool, "maya").await;
    let other = without_username(&pool, "other@test.invalid").await;
    let links = vec!["https://github.com/other".to_owned()];
    let domains = vec!["github.com".to_owned()];
    let about = || About { bio: Some("Draws."), links: &links, domains: &domains };

    // The name's taken: the bio isn't saved either.
    let taken = db::users::save_profile(&pool, other.id, Some("Maya"), Some(about())).await.unwrap();
    assert!(taken.is_none());
    let unchanged = db::users::find_by_id(&pool, other.id).await.unwrap().unwrap();
    assert_eq!((unchanged.username, unchanged.bio), (None, None));

    let saved = db::users::save_profile(&pool, other.id, Some("ines"), Some(about())).await.unwrap().unwrap();
    assert_eq!((saved.username.as_deref(), saved.bio.as_deref()), (Some("ines"), Some("Draws.")));
    assert_eq!(saved.social_links, links);
    let just_bio = About { bio: None, links: &[], domains: &[] };
    let saved = db::users::save_profile(&pool, other.id, None, Some(just_bio)).await.unwrap().unwrap();
    assert_eq!((saved.username.as_deref(), saved.bio), (Some("ines"), None));
    let nothing = db::users::save_profile(&pool, other.id, None, None).await.unwrap().unwrap();
    assert_eq!(nothing.id, other.id);
}

#[sqlx::test]
async fn saving_a_profile_stores_it_and_lists_its_sites(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let links = vec!["https://github.com/maya".to_owned(), "https://maya.itch.io".to_owned()];
    let domains = vec!["github.com".to_owned(), "maya.itch.io".to_owned()];

    let saved = db::users::set_profile(&pool, maya.id, Some("Makes games."), &links, &domains).await.unwrap();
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
async fn deleting_an_account_deletes_its_boards_with_everything_in_them(pool: PgPool) {
    // Deleting the user sets created_by to NULL on what they made while the
    // board's cascade deletes its spaces; that used to trip the decks' and
    // diagrams' (space_id, board_id) keys (migration 20261030000001).
    let maya = user(&pool, "maya").await;
    let board = db::boards::create(&pool, maya.id, "Study group").await.unwrap();
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let diagram = space_of(&pool, board, SpaceKind::Diagram).await;
    let slides = space_of(&pool, board, SpaceKind::Slides).await;
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    let todo = space_of(&pool, board, SpaceKind::Todo).await;
    // A deck with a quiz (documents, one belonging to the other), and
    // progress and a score on them.
    let deck = crate::study::new_deck(&pool, board, study, maya.id, "Cells", &[CardInput::text("ATP", "energy")]).await;
    let (state, as_maya) = crate::study::app_user(&pool, maya.id).await;
    let questions = vec![QuizQuestion {
        prompt: "ATP?".into(),
        choices: vec!["energy".into(), "water".into()],
        answer: 0,
        ..QuizQuestion::default()
    }];
    let quiz = crate::study::app::create_quiz(
        &Actor::app(&state, &as_maya),
        board,
        deck,
        QuizInput { title: "Quiz".into(), questions },
    )
    .await
    .unwrap();
    let card = crate::study::deck_file(&pool, board, deck).await.cards[0].id.clone();
    db::study::record_answer(&pool, board, deck, &card, maya.id, true).await.unwrap().unwrap();
    assert!(db::study::record_quiz(&pool, board, deck, maya.id, Some(quiz), 1, 1).await.unwrap());
    crate::diagrams::new_diagram(&pool, board, diagram, maya.id, "Map", &DiagramDoc::default()).await;
    crate::presentations::new_presentation(&pool, board, slides, maya.id, "Pitch", &SlideDoc::starter()).await;
    db::pages::create(&pool, board, pages, None, maya.id, "Notes", "").await.unwrap().unwrap();
    db::work_items::create(&pool, board, todo, maya.id, &WorkItemInput::new("Read".into(), WorkItemState::Todo))
        .await
        .unwrap()
        .unwrap();

    assert!(db::users::delete(&pool, maya.id).await.unwrap());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM spaces WHERE board_id = $1")
        .bind(board)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let docs: i64 = sqlx::query_scalar("SELECT count(*) FROM space_docs WHERE board_id = $1")
        .bind(board)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(docs, 0);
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

#[sqlx::test]
async fn a_provider_sign_in_says_when_it_made_the_account(pool: PgPool) {
    let first =
        db::users::find_or_create_from_identity(&pool, "google", "g-1", "maya@test.invalid", None).await.unwrap();
    assert!(first.created);
    assert!(first.user.email_verified);

    // The same identity again finds it.
    let again =
        db::users::find_or_create_from_identity(&pool, "google", "g-1", "maya@test.invalid", None).await.unwrap();
    assert!(!again.created);
    assert_eq!(again.user.id, first.user.id);

    // Another provider with the same email, in any case, links to it.
    let linked =
        db::users::find_or_create_from_identity(&pool, "apple", "001.abc", "MAYA@test.invalid", None).await.unwrap();
    assert!(!linked.created);
    assert_eq!(linked.user.id, first.user.id);
}

#[sqlx::test]
async fn a_provider_sign_in_takes_over_an_unverified_password_account(pool: PgPool) {
    let typed = without_username(&pool, "ray@test.invalid").await;
    db::sessions::create(&pool, b"session", typed.id, 1).await.unwrap();

    let owner =
        db::users::find_or_create_from_identity(&pool, "google", "g-2", "ray@test.invalid", None).await.unwrap();
    assert!(!owner.created);
    assert_eq!(owner.user.id, typed.id);
    assert!(owner.user.email_verified);
    assert!(db::passwords::find_by_user(&pool, typed.id).await.unwrap().is_none());
    assert!(db::sessions::find_user(&pool, b"session").await.unwrap().is_none());
}

#[sqlx::test]
async fn admins_list_accounts_newest_first_without_guests(pool: PgPool) {
    // Every database has a few accounts from the start (App Review's, from
    // a migration): counted from there.
    let before = db::users::counts(&pool).await.unwrap();
    let older = user(&pool, "older").await;
    let newer = user(&pool, "newer").await;
    db::boards::create(&pool, newer.id, "Study group").await.unwrap();
    db::guests::create(&pool).await.unwrap();

    let all = UserFilter::default();
    let listed = db::users::for_admin(&pool, &all, None, 10).await.unwrap();
    assert_eq!(listed.iter().take(2).map(|row| row.user.id).collect::<Vec<_>>(), [newer.id, older.id]);
    assert_eq!(listed.len() as i64, before.accounts + 2, "guests aren't listed");
    assert_eq!(listed[0].email, "newer@test.invalid");
    assert_eq!(listed[0].sign_in, ["password"]);
    assert_eq!((listed[0].boards, listed[1].boards), (1, 0));
    assert!(listed[0].last_sign_in.is_none(), "no session yet");

    // The next page goes on after the last one shown.
    let next = db::users::for_admin(&pool, &all, Some(listed[0].created_at), 10).await.unwrap();
    assert_eq!(next.first().map(|row| row.user.id), Some(older.id));
    assert_eq!(next.len(), listed.len() - 1);

    // By part of the email or username, in any case; LIKE's wildcards
    // only match themselves.
    let found = db::users::for_admin(&pool, &search("OLD"), None, 10).await.unwrap();
    assert_eq!(found.iter().map(|row| row.user.id).collect::<Vec<_>>(), [older.id]);
    assert!(db::users::for_admin(&pool, &search("%"), None, 10).await.unwrap().is_empty());

    let counts = db::users::counts(&pool).await.unwrap();
    assert_eq!(
        (counts.accounts, counts.verified, counts.new_this_week, counts.guests),
        (before.accounts + 2, before.verified, before.new_this_week + 2, before.guests + 1)
    );
}

fn search(text: &str) -> UserFilter {
    UserFilter { text: Some(text.into()), ..UserFilter::default() }
}

/// The ids `filter` lets through, of `among`.
async fn admin_ids(pool: &PgPool, filter: UserFilter, among: &[Uuid]) -> Vec<Uuid> {
    let listed = db::users::for_admin(pool, &filter, None, 100).await.unwrap();
    listed.into_iter().map(|row| row.user.id).filter(|id| among.contains(id)).collect()
}

#[sqlx::test]
async fn admins_filter_accounts_by_source_sign_in_status_and_age(pool: PgPool) {
    let tagged = db::users::find_or_create_from_identity(&pool, "google", "g-1", "tagged@test.invalid", None)
        .await
        .unwrap()
        .user;
    db::signup_sources::record(&pool, tagged.id, "tt").await.unwrap();
    let student = user(&pool, "student").await;
    sqlx::query("UPDATE users SET email = 'kim@uni.edu', email_verified = true WHERE id = $1")
        .bind(student.id)
        .execute(&pool)
        .await
        .unwrap();
    let old = user(&pool, "old").await;
    sqlx::query("UPDATE users SET created_at = now() - interval '40 days', is_superuser = true WHERE id = $1")
        .bind(old.id)
        .execute(&pool)
        .await
        .unwrap();
    let among = [tagged.id, student.id, old.id];

    let listed = db::users::for_admin(&pool, &UserFilter::default(), None, 100).await.unwrap();
    let row = listed.iter().find(|row| row.user.id == tagged.id).unwrap();
    assert_eq!(row.source.as_deref(), Some("tt"));

    let by = |source, sign_in, status, joined| UserFilter::parse("", source, sign_in, status, joined).unwrap();
    assert_eq!(admin_ids(&pool, by("tt", "", "", ""), &among).await, [tagged.id]);
    assert_eq!(admin_ids(&pool, by(SourceFilter::UNTAGGED, "", "", ""), &among).await, [student.id, old.id]);
    assert_eq!(admin_ids(&pool, by("", "google", "", ""), &among).await, [tagged.id]);
    assert_eq!(admin_ids(&pool, by("", "password", "", ""), &among).await, [student.id, old.id]);
    assert_eq!(admin_ids(&pool, by("", "", "student", ""), &among).await, [student.id]);
    assert_eq!(admin_ids(&pool, by("", "", "admin", ""), &among).await, [old.id]);
    // Newest first: `student` was made after `tagged`.
    assert_eq!(admin_ids(&pool, by("", "", "", "month"), &among).await, [student.id, tagged.id]);
    // Together, every filter has to hold.
    assert!(admin_ids(&pool, by("tt", "password", "", ""), &among).await.is_empty());
}

#[sqlx::test]
async fn an_accounts_admin_page_has_its_boards_and_counts(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let ray = user(&pool, "ray").await;
    let board = db::boards::create(&pool, maya.id, "Study group").await.unwrap();
    post(&pool, maya.id, PostKind::Game, "Looking for a designer").await;
    db::sessions::create(&pool, b"session", maya.id, 1).await.unwrap();

    let detail = db::users::admin_detail(&pool, maya.id).await.unwrap().unwrap();
    assert_eq!(detail.account.user.id, maya.id);
    assert_eq!(detail.boards.iter().map(|b| (b.id, b.members)).collect::<Vec<_>>(), [(board, 1)]);
    assert_eq!((detail.sessions, detail.posts, detail.friends), (1, 1, 0));
    assert!(detail.account.last_sign_in.is_some());

    assert!(db::users::admin_detail(&pool, ray.id).await.unwrap().unwrap().boards.is_empty());
    let guest = db::guests::create(&pool).await.unwrap();
    assert!(db::users::admin_detail(&pool, guest.id).await.unwrap().is_none(), "guests have no page");
}
