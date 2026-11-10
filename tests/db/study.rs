//! `db::study` and `actions::study`: decks and cards (kept in deck
//! documents, `db::space_docs`), each member's progress through them,
//! quizzes (quick and saved), the trash (with the shared `trash` tests),
//! and keeping each board's decks to itself.

use backend::{
    actions::{self, ActionError, ActionResult, Actor},
    auth::session::CurrentUser,
    db::{
        self, boards,
        spaces::{self, Holder, Sight},
        study,
    },
    state::AppState,
};
use chrono::Utc;
use models::{
    space::SpaceKind,
    study::{CardInput, QuizInput, QuizQuestion, TOP_BOX, interval},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    ANYONE,
    actions::{signed_in, state},
    space_of,
    trash::{Kind, new_space, trash_contract},
    user,
};

/// The state actions need, and `by` signed in to the app:
/// `Actor::app(&state, &by)`.
pub(crate) async fn app_user(pool: &PgPool, by: Uuid) -> (AppState, CurrentUser) {
    let found = db::users::find_by_id(pool, by).await.unwrap().expect("user exists");
    (state(pool), signed_in(found))
}

/// A new deck in `space` by `by`, with `cards`, through the app.
pub(crate) async fn new_deck(
    pool: &PgPool,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    title: &str,
    cards: &[CardInput],
) -> Uuid {
    let (state, by) = app_user(pool, by).await;
    actions::study::create_deck(&Actor::app(&state, &by), board, space, title, "", cards).await.unwrap()
}

/// Whether an action found what it was for: `Ok` or `NotFound`.
fn found(result: ActionResult<()>) -> bool {
    match result {
        Ok(()) => true,
        Err(ActionError::NotFound(_)) => false,
        Err(other) => panic!("expected done or not found, got {other:?}"),
    }
}

/// An action refused for want of what it was for.
fn gone<T: std::fmt::Debug>(result: ActionResult<T>) {
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
}

/// The board's owner, acting on it through the app.
async fn owner_does<F>(pool: &PgPool, board: Uuid, act: F) -> bool
where
    F: AsyncFnOnce(&Actor<'_>) -> ActionResult<()>,
{
    let owner = boards::owner(pool, board).await.unwrap().expect("board exists");
    let (state, owner) = app_user(pool, owner).await;
    found(act(&Actor::app(&state, &owner)).await)
}

struct Decks;

impl Kind for Decks {
    type Key = Uuid;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
        let space = new_space(pool, board, SpaceKind::Study, by, private).await;
        (new_deck(pool, board, space, by, "Cells", &[]).await, space)
    }
    async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
        let (state, by) = app_user(pool, by).await;
        found(actions::study::trash_deck(&Actor::app(&state, &by), board, id).await)
    }
    async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        owner_does(pool, board, async |actor| actions::study::restore_deck(actor, board, id).await).await
    }
    async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        owner_does(pool, board, async |actor| actions::study::delete_deck(actor, board, id).await).await
    }
    async fn trashed(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
        let trashed = study::trashed_decks(pool, board, viewer).await.unwrap();
        trashed.into_iter().map(|d| (d.id, d.trashed_by.map(|by| by.id))).collect()
    }
    async fn listed(pool: &PgPool, board: Uuid, space: Uuid, viewer: Uuid) -> Vec<Uuid> {
        study::decks(pool, board, space, viewer).await.unwrap().into_iter().map(|d| d.id).collect()
    }
    async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
        study::deck(pool, board, id, Uuid::nil()).await.unwrap().map(|d| d.trashed_at.is_some())
    }
}

trash_contract!(Decks in a space);

/// Cards from pairs, as `add_cards` takes them.
fn cards(pairs: &[(&str, &str)]) -> Vec<CardInput> {
    pairs.iter().map(|(front, back)| CardInput::text(*front, *back)).collect()
}

/// A board of `actor`'s with a study space and a deck of three cards in
/// it, and the cards' ids.
async fn deck_of_three(pool: &PgPool, actor: &Actor<'_>) -> (Uuid, Uuid, Uuid, Vec<String>) {
    let board = boards::create(pool, actor.user, "Biology study group").await.unwrap();
    let space = space_of(pool, board, SpaceKind::Study).await;
    let three = cards(&[("ATP", "energy"), ("Mitosis", "division"), ("Osmosis", "water")]);
    let deck = actions::study::create_deck(actor, board, space, "Cells", "Unit 1", &three).await.unwrap();
    let ids = study::deck(pool, board, deck, actor.user).await.unwrap().unwrap().cards;
    (board, space, deck, ids.into_iter().map(|card| card.id).collect())
}

#[sqlx::test]
async fn decks_list_with_your_own_due_and_learned_counts(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;
    let later = actions::study::create_deck(&app, board, space, "Genetics", "", &[]).await.unwrap();

    let listed = study::decks(&pool, board, space, maya.id).await.unwrap();
    assert_eq!(
        listed.iter().map(|d| (d.id, d.cards, d.due, d.learned)).collect::<Vec<_>>(),
        [(deck, 3, 3, 0), (later, 0, 0, 0)]
    );
    assert_eq!(listed[0].description, "Unit 1");

    // Right once: box 2, not due for a while.
    let progress = study::record_answer(&pool, board, deck, &ids[0], maya.id, true).await.unwrap().unwrap();
    assert_eq!((progress.box_, progress.reviews, progress.lapses), (2, 1, 0));
    assert!(progress.due_at > Utc::now() + interval(2) - chrono::Duration::minutes(1));
    // Missed: box 1, due at once.
    let progress = study::record_answer(&pool, board, deck, &ids[1], maya.id, false).await.unwrap().unwrap();
    assert_eq!(progress.box_, 1);
    assert!(progress.due_at <= Utc::now());

    let listed = study::decks(&pool, board, space, maya.id).await.unwrap();
    assert_eq!((listed[0].due, listed[0].learned), (2, 0), "the missed one and the unseen one");

    // Someone else's progress is their own.
    let jonah = user(&pool, "jonah").await;
    assert_eq!(study::decks(&pool, board, space, jonah.id).await.unwrap()[0].due, 3);
}

#[sqlx::test]
async fn cards_climb_the_boxes_and_misses_count_once_learned(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;

    let mut last = None;
    for _ in 0..6 {
        last = study::record_answer(&pool, board, deck, &ids[0], maya.id, true).await.unwrap();
    }
    let top = last.unwrap();
    assert_eq!((top.box_, top.reviews, top.lapses), (TOP_BOX, 6, 0), "stops at the top");
    assert_eq!(study::decks(&pool, board, space, maya.id).await.unwrap()[0].learned, 1);

    // A miss from the top is a lapse; a miss of a new card isn't.
    let missed = study::record_answer(&pool, board, deck, &ids[0], maya.id, false).await.unwrap().unwrap();
    assert_eq!((missed.box_, missed.reviews, missed.lapses), (1, 7, 1));
    let new = study::record_answer(&pool, board, deck, &ids[1], maya.id, false).await.unwrap().unwrap();
    assert_eq!(new.lapses, 0);
    // Not a card of the deck's.
    assert!(study::record_answer(&pool, board, deck, "nope", maya.id, true).await.unwrap().is_none());

    // The deck shows it, card by card, in the order added.
    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    assert_eq!(full.cards.iter().map(|card| card.front.as_str()).collect::<Vec<_>>(), ["ATP", "Mitosis", "Osmosis"]);
    assert_eq!(full.cards[0].progress.unwrap().box_, 1);
    assert!(full.cards[2].progress.is_none());

    // Starting over forgets it all.
    assert!(study::reset_progress(&pool, board, deck, maya.id).await.unwrap());
    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    assert!(full.cards.iter().all(|card| card.progress.is_none()));
    assert!(full.members.is_empty());
}

#[sqlx::test]
async fn cards_are_added_in_order_and_edited_or_deleted(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;
    let more =
        actions::study::add_cards(&app, board, deck, &cards(&[("DNA", "genes"), ("RNA", "messenger")])).await.unwrap();
    assert_eq!(more.iter().map(|card| card.front.as_str()).collect::<Vec<_>>(), ["DNA", "RNA"]);

    let saved = actions::study::update_card(&app, board, deck, &ids[1], CardInput::text(" Mitosis ", "cell division"))
        .await
        .unwrap();
    assert_eq!(saved.front, "Mitosis", "trimmed");
    study::record_answer(&pool, board, deck, &ids[2], maya.id, true).await.unwrap().unwrap();
    actions::study::delete_card(&app, board, deck, &ids[2]).await.unwrap();
    gone(actions::study::delete_card(&app, board, deck, &ids[2]).await);
    gone(actions::study::update_card(&app, board, deck, &ids[2], CardInput::text("a", "b")).await);

    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    let shown: Vec<_> = full.cards.iter().map(|card| (card.front.as_str(), card.back.as_str())).collect();
    assert_eq!(shown, [("ATP", "energy"), ("Mitosis", "cell division"), ("DNA", "genes"), ("RNA", "messenger")]);
    // The deleted card's progress no longer counts, nor can it be studied.
    assert!(full.members.is_empty());
    let listed = study::decks(&pool, board, space, maya.id).await.unwrap();
    assert_eq!((listed[0].cards, listed[0].due), (4, 4));
    assert!(study::record_answer(&pool, board, deck, &ids[2], maya.id, true).await.unwrap().is_none());

    actions::study::update_deck(&app, board, deck, "Cells and energy", "Units 1–2").await.unwrap();
    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    assert_eq!((full.title.as_str(), full.description.as_str()), ("Cells and energy", "Units 1–2"));
    assert_eq!(full.created_by.unwrap().id, maya.id);
}

#[sqlx::test]
async fn members_progress_shows_who_studied_and_their_last_quiz(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, _, deck, ids) = deck_of_three(&pool, &app).await;
    assert!(boards::request(&pool, board, jonah.id).await.unwrap());
    assert!(boards::accept(&pool, board, maya.id, jonah.id).await.unwrap());

    for _ in 0..4 {
        study::record_answer(&pool, board, deck, &ids[0], jonah.id, true).await.unwrap();
    }
    study::record_answer(&pool, board, deck, &ids[1], jonah.id, true).await.unwrap();
    assert!(study::record_quiz(&pool, board, deck, maya.id, None, 1, 3).await.unwrap());
    assert!(study::record_quiz(&pool, board, deck, maya.id, None, 3, 3).await.unwrap());

    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    let shown: Vec<_> = full.members.iter().map(|m| (m.user.id, m.seen, m.learned, m.last_quiz)).collect();
    assert_eq!(shown, [(jonah.id, 2, 1, None), (maya.id, 0, 0, Some((3, 3)))]);
    assert!(full.members.iter().all(|m| m.last_studied.is_some()));

    // Someone who's left the board isn't listed.
    assert!(boards::remove(&pool, board, jonah.id).await.unwrap());
    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    assert_eq!(full.members.iter().map(|m| m.user.id).collect::<Vec<_>>(), [maya.id]);
}

#[sqlx::test]
async fn decks_in_the_trash_cant_be_changed_or_studied(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;

    actions::study::trash_deck(&app, board, deck).await.unwrap();

    // Still opens, cards and all, says so, and can't be changed or studied.
    let found = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    assert!(found.trashed_at.is_some());
    assert_eq!(found.cards.len(), 3);
    gone(actions::study::update_deck(&app, board, deck, "Late", "").await);
    gone(actions::study::add_cards(&app, board, deck, &cards(&[("a", "b")])).await);
    gone(actions::study::update_card(&app, board, deck, &ids[0], CardInput::text("a", "b")).await);
    gone(actions::study::delete_card(&app, board, deck, &ids[0]).await);
    assert!(study::record_answer(&pool, board, deck, &ids[0], maya.id, true).await.unwrap().is_none());
    assert!(!study::record_quiz(&pool, board, deck, maya.id, None, 1, 1).await.unwrap());

    // The trash counts its cards.
    let trashed = study::trashed_decks(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trashed.iter().map(|d| (d.id, d.cards)).collect::<Vec<_>>(), [(deck, 3)]);
    actions::study::restore_deck(&app, board, deck).await.unwrap();
    assert_eq!(study::decks(&pool, board, space, maya.id).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn a_trashed_space_takes_its_decks_out_of_sight(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;

    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    gone(actions::study::create_deck(&app, board, space, "New", "", &[]).await);
    assert!(study::record_answer(&pool, board, deck, &ids[0], maya.id, true).await.unwrap().is_none());
    gone(actions::study::update_deck(&app, board, deck, "Late", "").await);

    assert!(spaces::restore(&pool, board, space).await.unwrap());
    assert_eq!(
        study::decks(&pool, board, space, maya.id).await.unwrap().iter().map(|d| d.id).collect::<Vec<_>>(),
        [deck]
    );
}

#[sqlx::test]
async fn decks_go_only_in_study_spaces(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let board = boards::create(&pool, maya.id, "Biology study group").await.unwrap();
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    let result = actions::study::create_deck(&app, board, pages, "Cells", "", &[]).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");
    assert!(study::decks(&pool, board, pages, maya.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn one_boards_decks_cant_be_reached_through_another(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    gone(actions::study::create_deck(&app, zine, space, "Sneaky", "", &[]).await);
    assert!(study::decks(&pool, zine, space, maya.id).await.unwrap().is_empty());
    assert!(study::deck(&pool, zine, deck, maya.id).await.unwrap().is_none());
    gone(actions::study::update_deck(&app, zine, deck, "Sneaky", "").await);
    gone(actions::study::add_cards(&app, zine, deck, &cards(&[("a", "b")])).await);
    gone(actions::study::update_card(&app, zine, deck, &ids[0], CardInput::text("a", "b")).await);
    gone(actions::study::delete_card(&app, zine, deck, &ids[0]).await);
    assert!(study::record_answer(&pool, zine, deck, &ids[0], maya.id, true).await.unwrap().is_none());
    assert!(!study::record_quiz(&pool, zine, deck, maya.id, None, 1, 1).await.unwrap());
    assert!(!study::reset_progress(&pool, zine, deck, maya.id).await.unwrap());
    let found = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    assert_eq!((found.title.as_str(), found.cards.len()), ("Cells", 3));
}

#[sqlx::test]
async fn cards_keep_their_drawings_and_pictures_stay_on_the_board(pool: PgPool) {
    use models::diagram::{DiagramDoc, Shape, ShapeKind};

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, _space, deck, ids) = deck_of_three(&pool, &app).await;
    let drawing = DiagramDoc { shapes: vec![Shape::new(ShapeKind::Ellipse, 0.0, 0.0, 80.0, 40.0)], edges: vec![] };

    // A back that's only a drawing.
    let card = CardInput { back_diagram: Some(drawing.clone()), ..CardInput::text("What's this cell part?", "") };
    let added =
        actions::study::add_cards(&app, board, deck, &[card.clone(), CardInput::text("plain", "card")]).await.unwrap();
    assert_eq!(added[0].back_diagram.as_ref(), Some(&drawing));
    assert_eq!(added[1].front, "plain");
    let found = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    let stored = found.cards.iter().find(|c| c.id == added[0].id).unwrap();
    assert_eq!((stored.back.as_str(), stored.back_diagram.as_ref()), ("", Some(&drawing)));

    // Changing the text alone in the file (as MCP does) leaves the drawing be.
    let read = actions::space_docs::read(&app, board, deck).await.unwrap();
    let mut file = read.value.clone();
    let card =
        file["cards"].as_array_mut().unwrap().iter_mut().find(|card| card["id"] == added[0].id.as_str()).unwrap();
    card["front"] = "Renamed".into();
    card["back"] = "nucleus".into();
    actions::space_docs::write(&app, board, deck, Some(&read.version), file).await.unwrap();
    let found = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    let stored = found.cards.iter().find(|c| c.id == added[0].id).unwrap();
    assert_eq!((stored.front.as_str(), stored.back_diagram.is_some()), ("Renamed", true));

    // A full update can put one on or take it off; a side with neither is
    // refused.
    let input = CardInput { front_diagram: Some(drawing), ..CardInput::text("", "back") };
    actions::study::update_card(&app, board, deck, &ids[0], input).await.unwrap();
    let result = actions::study::update_card(&app, board, deck, &ids[0], CardInput::text("", "back")).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // Pictures: only the board's members see them.
    let picture = Uuid::new_v4();
    let key = backend::files::keys::picture(board, picture);
    study::save_card_image(&pool, picture, board, maya.id, "image/png", &key).await.unwrap();
    assert_eq!(study::card_images_last_hour(&pool, maya.id).await.unwrap(), 1);
    assert_eq!(study::card_image(&pool, picture, Some(maya.id)).await.unwrap(), Some(("image/png".into(), key)));
    let stranger = user(&pool, "stranger").await;
    assert_eq!(study::card_image(&pool, picture, Some(stranger.id)).await.unwrap(), None);
    assert_eq!(study::card_image(&pool, Uuid::nil(), Some(maya.id)).await.unwrap(), None);
}

/// A quiz of `n` questions, each with two choices, the second right.
fn quiz_of(title: &str, n: usize) -> QuizInput {
    let questions = (1..=n)
        .map(|i| QuizQuestion {
            prompt: format!("Question {i}?"),
            choices: vec!["No".into(), "Yes".into()],
            answer: 1,
            ..QuizQuestion::default()
        })
        .collect();
    QuizInput { title: title.into(), questions }
}

#[sqlx::test]
async fn quizzes_are_saved_listed_scored_changed_and_deleted(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, _) = deck_of_three(&pool, &app).await;
    let other_deck = actions::study::create_deck(&app, board, space, "Genetics", "", &[]).await.unwrap();

    let first = actions::study::create_quiz(&app, board, deck, quiz_of("Unit 1", 3)).await.unwrap();
    let second = actions::study::create_quiz(&app, board, deck, quiz_of("Unit 2", 2)).await.unwrap();
    let listed = study::quizzes(&pool, board, deck, maya.id).await.unwrap();
    let shown: Vec<_> = listed.iter().map(|q| (q.id, q.title.as_str(), q.questions, q.taken, q.last_score)).collect();
    assert_eq!(shown, [(first, "Unit 1", 3, 0, None), (second, "Unit 2", 2, 0, None)]);
    assert_eq!(listed[0].created_by.as_ref().map(|by| by.id), Some(maya.id));
    assert!(study::quizzes(&pool, board, other_deck, maya.id).await.unwrap().is_empty());

    let full = study::quiz(&pool, board, first).await.unwrap().unwrap();
    assert_eq!((full.deck_id, full.questions), (deck, quiz_of("Unit 1", 3).questions));

    // Scores: the latest one is yours; a score bigger than the quiz, or
    // for another deck's quiz, isn't kept.
    assert!(study::record_quiz(&pool, board, deck, maya.id, Some(first), 1, 3).await.unwrap());
    assert!(study::record_quiz(&pool, board, deck, maya.id, Some(first), 3, 3).await.unwrap());
    assert!(!study::record_quiz(&pool, board, deck, maya.id, Some(second), 3, 3).await.unwrap());
    assert!(!study::record_quiz(&pool, board, other_deck, maya.id, Some(first), 1, 1).await.unwrap());
    let listed = study::quizzes(&pool, board, deck, maya.id).await.unwrap();
    assert_eq!((listed[0].taken, listed[0].last_score), (2, Some((3, 3))));
    let jonah = user(&pool, "jonah").await;
    assert_eq!(study::quizzes(&pool, board, deck, jonah.id).await.unwrap()[0].last_score, None);

    actions::study::update_quiz(&app, board, first, quiz_of("Unit 1, again", 1)).await.unwrap();
    let full = study::quiz(&pool, board, first).await.unwrap().unwrap();
    assert_eq!((full.title.as_str(), full.questions.len()), ("Unit 1, again", 1));

    // Renamed alone, its questions stay.
    actions::study::rename_quiz(&app, board, first, "Unit one").await.unwrap();
    let full = study::quiz(&pool, board, first).await.unwrap().unwrap();
    assert_eq!((full.title.as_str(), full.questions.len()), ("Unit one", 1));

    // In the trash: off the list, can't be changed or scored.
    actions::study::trash_quiz(&app, board, first).await.unwrap();
    assert!(study::quiz(&pool, board, first).await.unwrap().unwrap().trashed_at.is_some());
    assert_eq!(study::quizzes(&pool, board, deck, maya.id).await.unwrap().len(), 1);
    gone(actions::study::rename_quiz(&app, board, first, "Late").await);
    gone(actions::study::update_quiz(&app, board, first, quiz_of("Late", 1)).await);
    assert!(!study::record_quiz(&pool, board, deck, maya.id, Some(first), 1, 1).await.unwrap());
    let trashed = study::trashed_quizzes(&pool, board, maya.id).await.unwrap();
    let shown: Vec<_> = trashed.iter().map(|q| (q.id, q.deck_id, q.deck_title.as_str(), q.questions)).collect();
    assert_eq!(shown, [(first, deck, "Cells", 1)]);

    // Deleted for good, its scores stay in the deck's progress.
    actions::study::delete_quiz(&app, board, first).await.unwrap();
    assert!(study::quiz(&pool, board, first).await.unwrap().is_none());
    let members = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap().members;
    assert_eq!(members.iter().map(|m| (m.user.id, m.last_quiz)).collect::<Vec<_>>(), [(maya.id, Some((3, 3)))]);
}

#[sqlx::test]
async fn quizzes_copy_to_another_deck(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, _) = deck_of_three(&pool, &app).await;
    let other = actions::study::create_deck(&app, board, space, "Genetics", "", &[]).await.unwrap();
    let quiz = actions::study::create_quiz(&app, board, deck, quiz_of("Unit 1", 3)).await.unwrap();
    assert!(study::record_quiz(&pool, board, deck, maya.id, Some(quiz), 2, 3).await.unwrap());

    let (copy, new) = actions::study::copy_quiz(&app, board, quiz, other).await.unwrap();
    assert!(new);
    // Not twice: the deck has it now.
    assert_eq!(actions::study::copy_quiz(&app, board, quiz, other).await.unwrap(), (copy, false));
    let copied = study::quiz(&pool, board, copy).await.unwrap().unwrap();
    assert_eq!(
        (copied.deck_id, copied.title.as_str(), copied.questions),
        (other, "Unit 1", quiz_of("Unit 1", 3).questions)
    );
    // Its scores aren't copied.
    let listed = study::quizzes(&pool, board, other, maya.id).await.unwrap();
    assert_eq!((listed[0].taken, listed[0].last_score), (0, None));

    // The space lists both, deck by deck, but not a trashed deck's.
    let in_space = |pool: PgPool| async move {
        study::space_quizzes(&pool, board, space, maya.id).await.unwrap().into_iter().map(|q| q.id).collect::<Vec<_>>()
    };
    assert_eq!(in_space(pool.clone()).await, [quiz, copy]);

    // Not into a deck in the trash, nor across boards.
    actions::study::trash_deck(&app, board, other).await.unwrap();
    assert_eq!(in_space(pool.clone()).await, [quiz]);
    gone(actions::study::copy_quiz(&app, board, quiz, other).await);
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    gone(actions::study::copy_quiz(&app, zine, quiz, deck).await);
}

#[sqlx::test]
async fn decks_are_renamed_and_their_cards_copied(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;
    let other = actions::study::create_deck(
        &app,
        board,
        space,
        "Everything",
        "All of it",
        &cards(&[("Gene", "unit of heredity")]),
    )
    .await
    .unwrap();
    study::record_answer(&pool, board, deck, &ids[0], maya.id, true).await.unwrap();

    actions::study::rename_deck(&app, board, deck, "Cell biology").await.unwrap();
    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    assert_eq!((full.title.as_str(), full.description.as_str()), ("Cell biology", "Unit 1"));

    // Copied after what's there, in order, without anyone's progress.
    assert_eq!(actions::study::copy_cards(&app, board, deck, other).await.unwrap(), 3);
    let full = study::deck(&pool, board, other, maya.id).await.unwrap().unwrap();
    let fronts: Vec<&str> = full.cards.iter().map(|card| card.front.as_str()).collect();
    assert_eq!(fronts, ["Gene", "ATP", "Mitosis", "Osmosis"]);
    assert!(full.cards.iter().all(|card| card.progress.is_none()));
    assert!(full.cards.iter().all(|card| !ids.contains(&card.id)), "the copies are cards of their own");
    // Copying again adds none: the deck has them all now.
    assert_eq!(actions::study::copy_cards(&app, board, deck, other).await.unwrap(), 0);
    assert_eq!(study::deck(&pool, board, other, maya.id).await.unwrap().unwrap().cards.len(), 4);
    // The originals are untouched; nor into itself.
    assert_eq!(study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap().cards.len(), 3);
    let result = actions::study::copy_cards(&app, board, deck, deck).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // Every deck you can see is a choice, in a private space only yours.
    let private = new_space(&pool, board, SpaceKind::Study, maya.id, true).await;
    let mine = actions::study::create_deck(&app, board, private, "Mine", "", &[]).await.unwrap();
    assert!(boards::request(&pool, board, jonah.id).await.unwrap());
    assert!(boards::accept(&pool, board, maya.id, jonah.id).await.unwrap());
    let ids_of = |choices: Vec<models::study::DeckChoice>| choices.into_iter().map(|c| c.id).collect::<Vec<_>>();
    let maya_sees = ids_of(study::deck_choices(&pool, board, maya.id).await.unwrap());
    assert!(maya_sees.contains(&deck) && maya_sees.contains(&other) && maya_sees.contains(&mine));
    let jonah_sees = ids_of(study::deck_choices(&pool, board, jonah.id).await.unwrap());
    assert!(jonah_sees.contains(&deck) && !jonah_sees.contains(&mine));

    // Not into a deck in the trash, nor from another board's.
    actions::study::trash_deck(&app, board, other).await.unwrap();
    gone(actions::study::copy_cards(&app, board, deck, other).await);
    assert!(!ids_of(study::deck_choices(&pool, board, maya.id).await.unwrap()).contains(&other));
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    gone(actions::study::copy_cards(&app, zine, deck, mine).await);
    gone(actions::study::rename_deck(&app, zine, deck, "Sneaky").await);
}

/// Saved quizzes in the trash, as every kind with a trash is tested.
mod quizzes {
    use sqlx::{PgPool, types::Uuid};

    use backend::{actions, actions::Actor, db::study};
    use models::space::SpaceKind;

    use super::{app_user, found, new_deck, owner_does};
    use crate::trash::{Kind, new_space, trash_contract};

    struct Quizzes;

    impl Kind for Quizzes {
        type Key = Uuid;

        async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
            let space = new_space(pool, board, SpaceKind::Study, by, private).await;
            let deck = new_deck(pool, board, space, by, "Cells", &[]).await;
            let (state, by) = app_user(pool, by).await;
            let quiz = super::quiz_of("Unit 1", 1);
            (actions::study::create_quiz(&Actor::app(&state, &by), board, deck, quiz).await.unwrap(), space)
        }
        async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
            let (state, by) = app_user(pool, by).await;
            found(actions::study::trash_quiz(&Actor::app(&state, &by), board, id).await)
        }
        async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
            owner_does(pool, board, async |actor| actions::study::restore_quiz(actor, board, id).await).await
        }
        async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
            owner_does(pool, board, async |actor| actions::study::delete_quiz(actor, board, id).await).await
        }
        async fn trashed(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
            let trashed = study::trashed_quizzes(pool, board, viewer).await.unwrap();
            trashed.into_iter().map(|q| (q.id, q.trashed_by.map(|by| by.id))).collect()
        }
        async fn listed(pool: &PgPool, board: Uuid, space: Uuid, viewer: Uuid) -> Vec<Uuid> {
            let mut listed = Vec::new();
            for deck in study::decks(pool, board, space, viewer).await.unwrap() {
                listed.extend(study::quizzes(pool, board, deck.id, viewer).await.unwrap().into_iter().map(|q| q.id));
            }
            listed
        }
        async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
            study::quiz(pool, board, id).await.unwrap().map(|q| q.trashed_at.is_some())
        }
    }

    trash_contract!(Quizzes in a space);
}

#[sqlx::test]
async fn quizzes_go_with_their_deck(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, _, deck, _) = deck_of_three(&pool, &app).await;
    let quiz = actions::study::create_quiz(&app, board, deck, quiz_of("Unit 1", 2)).await.unwrap();

    // In the trash: still there to open, but not to change or add to.
    actions::study::trash_deck(&app, board, deck).await.unwrap();
    assert!(study::quiz(&pool, board, quiz).await.unwrap().is_some());
    gone(actions::study::create_quiz(&app, board, deck, quiz_of("Late", 1)).await);
    gone(actions::study::update_quiz(&app, board, quiz, quiz_of("Late", 1)).await);
    gone(actions::study::delete_quiz(&app, board, quiz).await);
    assert!(!study::record_quiz(&pool, board, deck, maya.id, Some(quiz), 1, 2).await.unwrap());
    assert!(study::trashed_quizzes(&pool, board, maya.id).await.unwrap().is_empty(), "in there with its deck");

    actions::study::restore_deck(&app, board, deck).await.unwrap();
    actions::study::update_quiz(&app, board, quiz, quiz_of("Back", 1)).await.unwrap();

    // Deleted with the deck.
    actions::study::trash_deck(&app, board, deck).await.unwrap();
    actions::study::delete_deck(&app, board, deck).await.unwrap();
    assert!(study::quiz(&pool, board, quiz).await.unwrap().is_none());
}

#[sqlx::test]
async fn one_boards_quizzes_cant_be_reached_through_another(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, _, deck, _) = deck_of_three(&pool, &app).await;
    let quiz = actions::study::create_quiz(&app, board, deck, quiz_of("Unit 1", 2)).await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    gone(actions::study::create_quiz(&app, zine, deck, quiz_of("Sneaky", 1)).await);
    assert!(study::quizzes(&pool, zine, deck, maya.id).await.unwrap().is_empty());
    assert!(study::quiz(&pool, zine, quiz).await.unwrap().is_none());
    gone(actions::study::update_quiz(&app, zine, quiz, quiz_of("Sneaky", 1)).await);
    gone(actions::study::delete_quiz(&app, zine, quiz).await);
    assert!(study::quiz(&pool, board, quiz).await.unwrap().is_some());

    // In a private space, a quiz is its owner's, as its deck is.
    let private = new_space(&pool, board, SpaceKind::Study, maya.id, true).await;
    let hidden_deck = actions::study::create_deck(&app, board, private, "Mine", "", &[]).await.unwrap();
    let hidden = actions::study::create_quiz(&app, board, hidden_deck, quiz_of("Mine", 1)).await.unwrap();
    assert_eq!(spaces::sight(&pool, board, Holder::Quiz(quiz), jonah.id).await.unwrap(), Sight::Shared);
    assert_eq!(spaces::sight(&pool, board, Holder::Quiz(hidden), maya.id).await.unwrap(), Sight::Own);
    assert_eq!(spaces::sight(&pool, board, Holder::Quiz(hidden), jonah.id).await.unwrap(), Sight::Hidden);
}
