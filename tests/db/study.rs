//! `db::study`: decks and cards, each member's progress through them,
//! quizzes (quick and saved), the trash (with the shared `trash` tests),
//! and keeping each board's decks to itself.

use models::{
    space::SpaceKind,
    study::{CardInput, QuizInput, QuizQuestion, TOP_BOX, interval},
};
use backend::db::{
    boards,
    spaces::{self, Holder, Sight},
    study,
};
use chrono::Utc;
use sqlx::{PgPool, types::Uuid};

use crate::{space_of, trash::{Kind, new_space, trash_contract}, user, ANYONE};

struct Decks;

impl Kind for Decks {
    type Key = Uuid;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
        let space = new_space(pool, board, SpaceKind::Study, by, private).await;
        (study::create_deck(pool, board, space, by, "Cells", "").await.unwrap().unwrap(), space)
    }
    async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
        study::trash_deck(pool, board, id, by).await.unwrap()
    }
    async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        study::restore_deck(pool, board, id).await.unwrap()
    }
    async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        study::delete_deck(pool, board, id).await.unwrap()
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

/// A board with a study space and a deck of three cards in it.
async fn deck_of_three(pool: &PgPool, owner: Uuid) -> (Uuid, Uuid, Uuid, Vec<Uuid>) {
    let board = boards::create(pool, owner, "Biology study group").await.unwrap();
    let space = space_of(pool, board, SpaceKind::Study).await;
    let deck = study::create_deck(pool, board, space, owner, "Cells", "Unit 1").await.unwrap().unwrap();
    let added = study::add_cards(pool, board, deck, owner, &cards(&[("ATP", "energy"), ("Mitosis", "division"), ("Osmosis", "water")]))
        .await
        .unwrap()
        .unwrap();
    (board, space, deck, added.iter().map(|card| card.id).collect())
}

#[sqlx::test]
async fn decks_list_with_your_own_due_and_learned_counts(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (board, space, deck, ids) = deck_of_three(&pool, maya.id).await;
    let later = study::create_deck(&pool, board, space, maya.id, "Genetics", "").await.unwrap().unwrap();

    let listed = study::decks(&pool, board, space, maya.id).await.unwrap();
    assert_eq!(listed.iter().map(|d| (d.id, d.cards, d.due, d.learned)).collect::<Vec<_>>(), [(deck, 3, 3, 0), (later, 0, 0, 0)]);

    // Right once: box 2, not due for a while.
    let progress = study::record_answer(&pool, board, ids[0], maya.id, true).await.unwrap().unwrap();
    assert_eq!((progress.box_, progress.reviews, progress.lapses), (2, 1, 0));
    assert!(progress.due_at > Utc::now() + interval(2) - chrono::Duration::minutes(1));
    // Missed: box 1, due at once.
    let progress = study::record_answer(&pool, board, ids[1], maya.id, false).await.unwrap().unwrap();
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
    let maya = user(&pool, "maya").await;
    let (board, space, deck, ids) = deck_of_three(&pool, maya.id).await;

    let mut last = None;
    for _ in 0..6 {
        last = study::record_answer(&pool, board, ids[0], maya.id, true).await.unwrap();
    }
    let top = last.unwrap();
    assert_eq!((top.box_, top.reviews, top.lapses), (TOP_BOX, 6, 0), "stops at the top");
    assert_eq!(study::decks(&pool, board, space, maya.id).await.unwrap()[0].learned, 1);

    // A miss from the top is a lapse; a miss of a new card isn't.
    let missed = study::record_answer(&pool, board, ids[0], maya.id, false).await.unwrap().unwrap();
    assert_eq!((missed.box_, missed.reviews, missed.lapses), (1, 7, 1));
    let new = study::record_answer(&pool, board, ids[1], maya.id, false).await.unwrap().unwrap();
    assert_eq!(new.lapses, 0);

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
    let maya = user(&pool, "maya").await;
    let (board, _, deck, ids) = deck_of_three(&pool, maya.id).await;
    let more = study::add_cards(&pool, board, deck, maya.id, &cards(&[("DNA", "genes"), ("RNA", "messenger")])).await.unwrap().unwrap();
    assert_eq!(more.iter().map(|card| card.front.as_str()).collect::<Vec<_>>(), ["DNA", "RNA"]);

    assert!(study::update_card(&pool, board, ids[1], &CardInput::text("Mitosis", "cell division")).await.unwrap());
    study::record_answer(&pool, board, ids[2], maya.id, true).await.unwrap().unwrap();
    assert!(study::delete_card(&pool, board, ids[2]).await.unwrap());
    assert!(!study::delete_card(&pool, board, ids[2]).await.unwrap());

    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    let shown: Vec<_> = full.cards.iter().map(|card| (card.front.as_str(), card.back.as_str())).collect();
    assert_eq!(shown, [("ATP", "energy"), ("Mitosis", "cell division"), ("DNA", "genes"), ("RNA", "messenger")]);

    assert!(study::update_deck(&pool, board, deck, "Cells and energy", "Units 1–2").await.unwrap());
    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    assert_eq!((full.title.as_str(), full.description.as_str()), ("Cells and energy", "Units 1–2"));
    assert_eq!(full.created_by.unwrap().id, maya.id);
}

#[sqlx::test]
async fn members_progress_shows_who_studied_and_their_last_quiz(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let (board, _, deck, ids) = deck_of_three(&pool, maya.id).await;
    assert!(boards::request(&pool, board, jonah.id).await.unwrap());
    assert!(boards::accept(&pool, board, maya.id, jonah.id).await.unwrap());

    for _ in 0..4 {
        study::record_answer(&pool, board, ids[0], jonah.id, true).await.unwrap();
    }
    study::record_answer(&pool, board, ids[1], jonah.id, true).await.unwrap();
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
    let maya = user(&pool, "maya").await;
    let (board, space, deck, ids) = deck_of_three(&pool, maya.id).await;

    assert!(study::trash_deck(&pool, board, deck, maya.id).await.unwrap());

    // Still opens, says so, and can't be changed or studied.
    assert!(study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap().trashed_at.is_some());
    assert!(!study::update_deck(&pool, board, deck, "Late", "").await.unwrap());
    assert!(study::add_cards(&pool, board, deck, maya.id, &cards(&[("a", "b")])).await.unwrap().is_none());
    assert!(!study::update_card(&pool, board, ids[0], &CardInput::text("a", "b")).await.unwrap());
    assert!(!study::delete_card(&pool, board, ids[0]).await.unwrap());
    assert!(study::record_answer(&pool, board, ids[0], maya.id, true).await.unwrap().is_none());
    assert!(!study::record_quiz(&pool, board, deck, maya.id, None, 1, 1).await.unwrap());

    // The trash counts its cards.
    let trashed = study::trashed_decks(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trashed.iter().map(|d| (d.id, d.cards)).collect::<Vec<_>>(), [(deck, 3)]);
    assert!(study::restore_deck(&pool, board, deck).await.unwrap());
    assert_eq!(study::decks(&pool, board, space, maya.id).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn a_trashed_space_takes_its_decks_out_of_sight(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (board, space, deck, ids) = deck_of_three(&pool, maya.id).await;

    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    assert!(study::create_deck(&pool, board, space, maya.id, "New", "").await.unwrap().is_none());
    assert!(study::record_answer(&pool, board, ids[0], maya.id, true).await.unwrap().is_none());
    assert!(!study::update_deck(&pool, board, deck, "Late", "").await.unwrap());

    assert!(spaces::restore(&pool, board, space).await.unwrap());
    assert_eq!(study::decks(&pool, board, space, maya.id).await.unwrap().iter().map(|d| d.id).collect::<Vec<_>>(), [deck]);
}

#[sqlx::test]
async fn decks_go_only_in_study_spaces(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Biology study group").await.unwrap();
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    assert!(study::create_deck(&pool, board, pages, maya.id, "Cells", "").await.unwrap().is_none());
}

#[sqlx::test]
async fn one_boards_decks_cant_be_reached_through_another(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (board, space, deck, ids) = deck_of_three(&pool, maya.id).await;
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    assert!(study::create_deck(&pool, zine, space, maya.id, "Sneaky", "").await.unwrap().is_none());
    assert!(study::decks(&pool, zine, space, maya.id).await.unwrap().is_empty());
    assert!(study::deck(&pool, zine, deck, maya.id).await.unwrap().is_none());
    assert!(!study::update_deck(&pool, zine, deck, "Sneaky", "").await.unwrap());
    assert!(study::add_cards(&pool, zine, deck, maya.id, &cards(&[("a", "b")])).await.unwrap().is_none());
    assert!(!study::update_card(&pool, zine, ids[0], &CardInput::text("a", "b")).await.unwrap());
    assert!(!study::delete_card(&pool, zine, ids[0]).await.unwrap());
    assert!(study::record_answer(&pool, zine, ids[0], maya.id, true).await.unwrap().is_none());
    assert!(!study::record_quiz(&pool, zine, deck, maya.id, None, 1, 1).await.unwrap());
    assert!(!study::reset_progress(&pool, zine, deck, maya.id).await.unwrap());
    assert!(study::deck(&pool, board, deck, maya.id).await.unwrap().is_some());
}

#[sqlx::test]
async fn cards_keep_their_drawings_and_pictures_stay_on_the_board(pool: PgPool) {
    use models::diagram::{DiagramDoc, Shape, ShapeKind};

    let maya = user(&pool, "maya").await;
    let (board, _space, deck, ids) = deck_of_three(&pool, maya.id).await;
    let drawing = DiagramDoc { shapes: vec![Shape::new(ShapeKind::Ellipse, 0.0, 0.0, 80.0, 40.0)], edges: vec![] };

    // A back that's only a drawing.
    let card = CardInput { back_diagram: Some(drawing.clone()), ..CardInput::text("What's this cell part?", "") };
    let added = study::add_cards(&pool, board, deck, maya.id, &[card.clone(), CardInput::text("plain", "card")]).await.unwrap().unwrap();
    assert_eq!(added[0].back_diagram.as_ref(), Some(&drawing));
    assert_eq!(added[1].front, "plain");
    let found = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    let stored = found.cards.iter().find(|c| c.id == added[0].id).unwrap();
    assert_eq!((stored.back.as_str(), stored.back_diagram.as_ref()), ("", Some(&drawing)));

    // Changing the text alone (as MCP does) leaves the drawing be.
    assert!(study::update_card_text(&pool, board, added[0].id, "Renamed", "nucleus").await.unwrap());
    let found = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    let stored = found.cards.iter().find(|c| c.id == added[0].id).unwrap();
    assert_eq!((stored.front.as_str(), stored.back_diagram.is_some()), ("Renamed", true));

    // A full update can take it off; a side with neither is refused.
    assert!(study::update_card(&pool, board, ids[0], &CardInput { front_diagram: Some(drawing), ..CardInput::text("", "back") }).await.unwrap());
    assert!(study::update_card(&pool, board, ids[0], &CardInput::text("", "back")).await.is_err());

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
    let maya = user(&pool, "maya").await;
    let (board, space, deck, _) = deck_of_three(&pool, maya.id).await;
    let other_deck = study::create_deck(&pool, board, space, maya.id, "Genetics", "").await.unwrap().unwrap();

    let first = study::create_quiz(&pool, board, deck, maya.id, &quiz_of("Unit 1", 3)).await.unwrap().unwrap();
    let second = study::create_quiz(&pool, board, deck, maya.id, &quiz_of("Unit 2", 2)).await.unwrap().unwrap();
    let listed = study::quizzes(&pool, board, deck, maya.id).await.unwrap();
    let shown: Vec<_> = listed.iter().map(|q| (q.id, q.title.as_str(), q.questions, q.taken, q.last_score)).collect();
    assert_eq!(shown, [(first, "Unit 1", 3, 0, None), (second, "Unit 2", 2, 0, None)]);
    assert_eq!(listed[0].created_by.as_ref().map(|by| by.id), Some(maya.id));
    assert!(study::quizzes(&pool, board, other_deck, maya.id).await.unwrap().is_empty());

    let full = study::quiz(&pool, board, first, Uuid::nil()).await.unwrap().unwrap();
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

    assert!(study::update_quiz(&pool, board, first, &quiz_of("Unit 1, again", 1)).await.unwrap());
    let full = study::quiz(&pool, board, first, Uuid::nil()).await.unwrap().unwrap();
    assert_eq!((full.title.as_str(), full.questions.len()), ("Unit 1, again", 1));

    // Renamed alone, its questions stay.
    assert!(study::rename_quiz(&pool, board, first, "Unit one").await.unwrap());
    let full = study::quiz(&pool, board, first, Uuid::nil()).await.unwrap().unwrap();
    assert_eq!((full.title.as_str(), full.questions.len()), ("Unit one", 1));

    // In the trash: off the list, can't be changed or scored.
    assert!(study::trash_quiz(&pool, board, first, maya.id).await.unwrap());
    assert!(study::quiz(&pool, board, first, Uuid::nil()).await.unwrap().unwrap().trashed_at.is_some());
    assert_eq!(study::quizzes(&pool, board, deck, maya.id).await.unwrap().len(), 1);
    assert!(!study::rename_quiz(&pool, board, first, "Late").await.unwrap());
    assert!(!study::update_quiz(&pool, board, first, &quiz_of("Late", 1)).await.unwrap());
    assert!(!study::record_quiz(&pool, board, deck, maya.id, Some(first), 1, 1).await.unwrap());
    let trashed = study::trashed_quizzes(&pool, board, maya.id).await.unwrap();
    let shown: Vec<_> = trashed.iter().map(|q| (q.id, q.deck_id, q.deck_title.as_str(), q.questions)).collect();
    assert_eq!(shown, [(first, deck, "Cells", 1)]);

    // Deleted for good, its scores stay in the deck's progress.
    assert!(study::delete_quiz(&pool, board, first).await.unwrap());
    assert!(study::quiz(&pool, board, first, Uuid::nil()).await.unwrap().is_none());
    let members = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap().members;
    assert_eq!(members.iter().map(|m| (m.user.id, m.last_quiz)).collect::<Vec<_>>(), [(maya.id, Some((3, 3)))]);
}

#[sqlx::test]
async fn quizzes_copy_to_another_deck(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (board, space, deck, _) = deck_of_three(&pool, maya.id).await;
    let other = study::create_deck(&pool, board, space, maya.id, "Genetics", "").await.unwrap().unwrap();
    let quiz = study::create_quiz(&pool, board, deck, maya.id, &quiz_of("Unit 1", 3)).await.unwrap().unwrap();
    assert!(study::record_quiz(&pool, board, deck, maya.id, Some(quiz), 2, 3).await.unwrap());

    let copy = study::copy_quiz(&pool, board, quiz, other, maya.id).await.unwrap().unwrap();
    let copied = study::quiz(&pool, board, copy, Uuid::nil()).await.unwrap().unwrap();
    assert_eq!((copied.deck_id, copied.title.as_str(), copied.questions), (other, "Unit 1", quiz_of("Unit 1", 3).questions));
    // Its scores aren't copied.
    let listed = study::quizzes(&pool, board, other, maya.id).await.unwrap();
    assert_eq!((listed[0].taken, listed[0].last_score), (0, None));

    // Not into a deck in the trash, nor across boards.
    assert!(study::trash_deck(&pool, board, other, maya.id).await.unwrap());
    assert!(study::copy_quiz(&pool, board, quiz, other, maya.id).await.unwrap().is_none());
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(study::copy_quiz(&pool, zine, quiz, deck, maya.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn decks_are_renamed_and_their_cards_copied(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let (board, space, deck, ids) = deck_of_three(&pool, maya.id).await;
    let other = study::create_deck(&pool, board, space, maya.id, "Everything", "All of it").await.unwrap().unwrap();
    study::add_cards(&pool, board, other, maya.id, &cards(&[("Gene", "unit of heredity")])).await.unwrap().unwrap();
    study::record_answer(&pool, board, ids[0], maya.id, true).await.unwrap();

    assert!(study::rename_deck(&pool, board, deck, "Cell biology").await.unwrap());
    let full = study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap();
    assert_eq!((full.title.as_str(), full.description.as_str()), ("Cell biology", "Unit 1"));

    // Copied after what's there, in order, without anyone's progress.
    assert_eq!(study::copy_cards(&pool, board, deck, other, maya.id).await.unwrap(), Some(3));
    let full = study::deck(&pool, board, other, maya.id).await.unwrap().unwrap();
    let fronts: Vec<&str> = full.cards.iter().map(|card| card.front.as_str()).collect();
    assert_eq!(fronts, ["Gene", "ATP", "Mitosis", "Osmosis"]);
    assert!(full.cards.iter().all(|card| card.progress.is_none()));
    // The originals are untouched.
    assert_eq!(study::deck(&pool, board, deck, maya.id).await.unwrap().unwrap().cards.len(), 3);

    // Every deck you can see is a choice, in a private space only yours.
    let private = new_space(&pool, board, SpaceKind::Study, maya.id, true).await;
    let mine = study::create_deck(&pool, board, private, maya.id, "Mine", "").await.unwrap().unwrap();
    assert!(boards::request(&pool, board, jonah.id).await.unwrap());
    assert!(boards::accept(&pool, board, maya.id, jonah.id).await.unwrap());
    let ids_of = |choices: Vec<models::study::DeckChoice>| choices.into_iter().map(|c| c.id).collect::<Vec<_>>();
    let maya_sees = ids_of(study::deck_choices(&pool, board, maya.id).await.unwrap());
    assert!(maya_sees.contains(&deck) && maya_sees.contains(&other) && maya_sees.contains(&mine));
    let jonah_sees = ids_of(study::deck_choices(&pool, board, jonah.id).await.unwrap());
    assert!(jonah_sees.contains(&deck) && !jonah_sees.contains(&mine));

    // Not into a deck in the trash, nor from another board's.
    assert!(study::trash_deck(&pool, board, other, maya.id).await.unwrap());
    assert!(study::copy_cards(&pool, board, deck, other, maya.id).await.unwrap().is_none());
    assert!(!ids_of(study::deck_choices(&pool, board, maya.id).await.unwrap()).contains(&other));
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(study::copy_cards(&pool, zine, deck, mine, maya.id).await.unwrap().is_none());
    assert!(!study::rename_deck(&pool, zine, deck, "Sneaky").await.unwrap());
}

/// Saved quizzes in the trash, as every kind with a trash is tested.
mod quizzes {
    use sqlx::{PgPool, types::Uuid};

    use backend::db::study;
    use models::space::SpaceKind;

    use crate::trash::{Kind, new_space, trash_contract};

    struct Quizzes;

    impl Kind for Quizzes {
        type Key = Uuid;

        async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
            let space = new_space(pool, board, SpaceKind::Study, by, private).await;
            let deck = study::create_deck(pool, board, space, by, "Cells", "").await.unwrap().unwrap();
            (study::create_quiz(pool, board, deck, by, &super::quiz_of("Unit 1", 1)).await.unwrap().unwrap(), space)
        }
        async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
            study::trash_quiz(pool, board, id, by).await.unwrap()
        }
        async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
            study::restore_quiz(pool, board, id).await.unwrap()
        }
        async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
            study::delete_quiz(pool, board, id).await.unwrap()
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
            study::quiz(pool, board, id, Uuid::nil()).await.unwrap().map(|q| q.trashed_at.is_some())
        }
    }

    trash_contract!(Quizzes in a space);
}

/// The fronts of a deck's cards as `viewer` has them, and where each is
/// from.
async fn fronts(pool: &PgPool, board: Uuid, deck: Uuid, viewer: Uuid) -> Vec<(String, Option<Uuid>)> {
    let deck = study::deck(pool, board, deck, viewer).await.unwrap().unwrap();
    deck.cards.into_iter().map(|card| (card.front, card.from)).collect()
}

#[sqlx::test]
async fn decks_have_the_cards_of_those_they_include(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (board, space, cells, ids) = deck_of_three(&pool, maya.id).await;
    let biology = study::create_deck(&pool, board, space, maya.id, "Biology", "").await.unwrap().unwrap();
    study::add_cards(&pool, board, biology, maya.id, &cards(&[("Gene", "unit of heredity")])).await.unwrap().unwrap();
    assert_eq!(study::include_deck(&pool, board, biology, cells, maya.id).await.unwrap(), study::Included::Yes);
    // Twice is still once.
    assert_eq!(study::include_deck(&pool, board, biology, cells, maya.id).await.unwrap(), study::Included::Yes);

    // Its own first, then the included deck's, saying where they're from.
    let has = fronts(&pool, board, biology, maya.id).await;
    let expected = [("Gene", None), ("ATP", Some(cells)), ("Mitosis", Some(cells)), ("Osmosis", Some(cells))];
    assert_eq!(has, expected.map(|(front, from)| (front.to_owned(), from)));
    let full = study::deck(&pool, board, biology, maya.id).await.unwrap().unwrap();
    let includes: Vec<_> = full.includes.iter().map(|i| (i.id, i.title.as_str(), i.cards, i.trashed)).collect();
    assert_eq!(includes, [(cells, "Cells", 3, false)]);

    // The same cards: studying one counts in both.
    study::record_answer(&pool, board, ids[0], maya.id, true).await.unwrap().unwrap();
    let full = study::deck(&pool, board, biology, maya.id).await.unwrap().unwrap();
    assert!(full.cards.iter().find(|card| card.id == ids[0]).unwrap().progress.is_some());
    assert_eq!(full.members.iter().map(|m| (m.user.id, m.seen)).collect::<Vec<_>>(), [(maya.id, 1)]);
    let listed = study::decks(&pool, board, space, maya.id).await.unwrap();
    let biology_listed = listed.iter().find(|deck| deck.id == biology).unwrap();
    assert_eq!((biology_listed.cards, biology_listed.due, biology_listed.included), (4, 3, 1));
    let cells_listed = listed.iter().find(|deck| deck.id == cells).unwrap();
    assert_eq!((cells_listed.cards, cells_listed.included), (3, 0));

    // Starting the larger deck over starts its included cards over too.
    assert!(study::reset_progress(&pool, board, biology, maya.id).await.unwrap());
    let full = study::deck(&pool, board, cells, maya.id).await.unwrap().unwrap();
    assert!(full.cards.iter().all(|card| card.progress.is_none()));

    // Copying the larger deck copies everything it has.
    let copy = study::create_deck(&pool, board, space, maya.id, "Copy", "").await.unwrap().unwrap();
    assert_eq!(study::copy_cards(&pool, board, biology, copy, maya.id).await.unwrap(), Some(4));

    // Left out, the cards stay in their own deck.
    assert!(study::remove_include(&pool, board, biology, cells).await.unwrap());
    assert!(!study::remove_include(&pool, board, biology, cells).await.unwrap());
    assert_eq!(fronts(&pool, board, biology, maya.id).await, [("Gene".to_owned(), None)]);
    assert_eq!(study::deck(&pool, board, cells, maya.id).await.unwrap().unwrap().cards.len(), 3);
}

#[sqlx::test]
async fn included_decks_nest_once_each_and_never_loop(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (board, space, cells, _) = deck_of_three(&pool, maya.id).await;
    let mut made = Vec::new();
    for title in ["Biology", "Science", "Other"] {
        made.push(study::create_deck(&pool, board, space, maya.id, title, "").await.unwrap().unwrap());
    }
    let (biology, science, other) = (made[0], made[1], made[2]);
    let include = async |into: Uuid, what: Uuid| study::include_deck(&pool, board, into, what, maya.id).await.unwrap();
    assert_eq!(include(biology, cells).await, study::Included::Yes);
    assert_eq!(include(science, biology).await, study::Included::Yes);
    // Reached twice, there once: by the first way in.
    assert_eq!(include(science, cells).await, study::Included::Yes);
    let has = fronts(&pool, board, science, maya.id).await;
    assert_eq!(has.len(), 3);
    assert!(has.iter().all(|(_, from)| *from == Some(biology)));

    // Never inside itself, however far down.
    assert_eq!(include(cells, cells).await, study::Included::Loop);
    assert_eq!(include(cells, science).await, study::Included::Loop);
    assert_eq!(include(biology, science).await, study::Included::Loop);
    // Even through a deck in the trash, which could come back.
    assert!(study::trash_deck(&pool, board, biology, maya.id).await.unwrap());
    assert_eq!(include(cells, science).await, study::Included::Loop);
    assert!(study::restore_deck(&pool, board, biology).await.unwrap());
    // Nor into or from a deck in the trash, or one on another board.
    assert!(study::trash_deck(&pool, board, other, maya.id).await.unwrap());
    assert_eq!(include(other, cells).await, study::Included::Missing);
    assert_eq!(include(cells, other).await, study::Included::Missing);
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert_eq!(study::include_deck(&pool, zine, biology, cells, maya.id).await.unwrap(), study::Included::Missing);
    assert!(!study::remove_include(&pool, zine, biology, cells).await.unwrap());

    // An included deck in the trash leaves its cards out until it's back.
    assert!(study::trash_deck(&pool, board, cells, maya.id).await.unwrap());
    assert!(fronts(&pool, board, science, maya.id).await.is_empty());
    let full = study::deck(&pool, board, biology, maya.id).await.unwrap().unwrap();
    assert_eq!(full.includes.iter().map(|i| (i.cards, i.trashed)).collect::<Vec<_>>(), [(0, true)]);
    assert!(study::restore_deck(&pool, board, cells).await.unwrap());
    assert_eq!(fronts(&pool, board, science, maya.id).await.len(), 3);

    // Deleted for good, it's no longer included anywhere.
    assert!(study::trash_deck(&pool, board, cells, maya.id).await.unwrap());
    assert!(study::delete_deck(&pool, board, cells).await.unwrap());
    assert!(study::deck(&pool, board, biology, maya.id).await.unwrap().unwrap().includes.is_empty());
}

#[sqlx::test]
async fn an_included_deck_you_cant_see_brings_you_nothing(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let (board, space, biology, _) = deck_of_three(&pool, maya.id).await;
    assert!(boards::request(&pool, board, jonah.id).await.unwrap());
    assert!(boards::accept(&pool, board, maya.id, jonah.id).await.unwrap());
    let private = new_space(&pool, board, SpaceKind::Study, maya.id, true).await;
    let mine = study::create_deck(&pool, board, private, maya.id, "Mine", "").await.unwrap().unwrap();
    study::add_cards(&pool, board, mine, maya.id, &cards(&[("Secret", "shh")])).await.unwrap().unwrap();
    assert_eq!(study::include_deck(&pool, board, biology, mine, maya.id).await.unwrap(), study::Included::Yes);

    assert_eq!(fronts(&pool, board, biology, maya.id).await.len(), 4);
    let theirs = study::deck(&pool, board, biology, jonah.id).await.unwrap().unwrap();
    assert_eq!((theirs.cards.len(), theirs.includes.len()), (3, 0));
    let listed = study::decks(&pool, board, space, jonah.id).await.unwrap();
    assert_eq!((listed[0].cards, listed[0].included), (3, 0));
}

#[sqlx::test]
async fn quizzes_go_with_their_deck(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (board, _, deck, _) = deck_of_three(&pool, maya.id).await;
    let quiz = study::create_quiz(&pool, board, deck, maya.id, &quiz_of("Unit 1", 2)).await.unwrap().unwrap();

    // In the trash: still there to open, but not to change or add to.
    assert!(study::trash_deck(&pool, board, deck, maya.id).await.unwrap());
    assert!(study::quiz(&pool, board, quiz, Uuid::nil()).await.unwrap().is_some());
    assert!(study::create_quiz(&pool, board, deck, maya.id, &quiz_of("Late", 1)).await.unwrap().is_none());
    assert!(!study::update_quiz(&pool, board, quiz, &quiz_of("Late", 1)).await.unwrap());
    assert!(!study::delete_quiz(&pool, board, quiz).await.unwrap());
    assert!(!study::record_quiz(&pool, board, deck, maya.id, Some(quiz), 1, 2).await.unwrap());

    assert!(study::restore_deck(&pool, board, deck).await.unwrap());
    assert!(study::update_quiz(&pool, board, quiz, &quiz_of("Back", 1)).await.unwrap());

    // Deleted with the deck.
    assert!(study::trash_deck(&pool, board, deck, maya.id).await.unwrap());
    assert!(study::delete_deck(&pool, board, deck).await.unwrap());
    assert!(study::quiz(&pool, board, quiz, Uuid::nil()).await.unwrap().is_none());
}

#[sqlx::test]
async fn one_boards_quizzes_cant_be_reached_through_another(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let (board, _, deck, _) = deck_of_three(&pool, maya.id).await;
    let quiz = study::create_quiz(&pool, board, deck, maya.id, &quiz_of("Unit 1", 2)).await.unwrap().unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    assert!(study::create_quiz(&pool, zine, deck, maya.id, &quiz_of("Sneaky", 1)).await.unwrap().is_none());
    assert!(study::quizzes(&pool, zine, deck, maya.id).await.unwrap().is_empty());
    assert!(study::quiz(&pool, zine, quiz, Uuid::nil()).await.unwrap().is_none());
    assert!(!study::update_quiz(&pool, zine, quiz, &quiz_of("Sneaky", 1)).await.unwrap());
    assert!(!study::delete_quiz(&pool, zine, quiz).await.unwrap());
    assert!(study::quiz(&pool, board, quiz, Uuid::nil()).await.unwrap().is_some());

    // In a private space, a quiz is its owner's, as its deck is.
    let private = new_space(&pool, board, SpaceKind::Study, maya.id, true).await;
    let hidden_deck = study::create_deck(&pool, board, private, maya.id, "Mine", "").await.unwrap().unwrap();
    let hidden = study::create_quiz(&pool, board, hidden_deck, maya.id, &quiz_of("Mine", 1)).await.unwrap().unwrap();
    assert_eq!(spaces::sight(&pool, board, Holder::Quiz(quiz), jonah.id).await.unwrap(), Sight::Shared);
    assert_eq!(spaces::sight(&pool, board, Holder::Quiz(hidden), maya.id).await.unwrap(), Sight::Own);
    assert_eq!(spaces::sight(&pool, board, Holder::Quiz(hidden), jonah.id).await.unwrap(), Sight::Hidden);
}

#[sqlx::test]
async fn quizzes_ask_the_questions_of_those_they_include(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (board, space, deck, _) = deck_of_three(&pool, maya.id).await;
    let other = study::create_deck(&pool, board, space, maya.id, "Genetics", "").await.unwrap().unwrap();
    let make = async |on: Uuid, title: &str, n: usize| {
        study::create_quiz(&pool, board, on, maya.id, &quiz_of(title, n)).await.unwrap().unwrap()
    };
    let unit1 = make(deck, "Unit 1", 2).await;
    let unit2 = make(other, "Unit 2", 3).await;

    // Combined: none of its own, then each one's, in order, from any deck.
    let both = study::combine_quizzes(&pool, board, deck, maya.id, "Both", &[unit1, unit2]).await.unwrap().unwrap();
    let full = study::quiz(&pool, board, both, maya.id).await.unwrap().unwrap();
    assert!(full.questions.is_empty());
    let includes: Vec<_> = full.includes.iter().map(|i| (i.id, i.deck_title.as_str(), i.questions.len())).collect();
    assert_eq!(includes, [(unit1, "Cells", 2), (unit2, "Genetics", 3)]);
    assert_eq!(full.all_questions().len(), 5);
    let listed = study::quizzes(&pool, board, deck, maya.id).await.unwrap();
    let both_listed = listed.iter().find(|quiz| quiz.id == both).unwrap();
    assert_eq!((both_listed.questions, both_listed.included), (5, 2));
    assert!(study::quiz_has_includes(&pool, both).await.unwrap());
    assert!(!study::quiz_has_includes(&pool, unit1).await.unwrap());
    // Scored out of everything it asks, no more.
    assert!(study::record_quiz(&pool, board, deck, maya.id, Some(both), 4, 5).await.unwrap());
    assert!(!study::record_quiz(&pool, board, deck, maya.id, Some(both), 6, 6).await.unwrap());
    // Not made with a quiz that's gone.
    assert!(study::trash_quiz(&pool, board, unit2, maya.id).await.unwrap());
    assert!(study::combine_quizzes(&pool, board, deck, maya.id, "Gone", &[unit1, unit2]).await.unwrap().is_none());
    // One in the trash is left out until it's back.
    let full = study::quiz(&pool, board, both, maya.id).await.unwrap().unwrap();
    assert_eq!(full.includes.iter().map(|i| (i.trashed, i.questions.len())).collect::<Vec<_>>(), [(false, 2), (true, 0)]);
    assert!(study::restore_quiz(&pool, board, unit2).await.unwrap());

    // Nested, each once, never in itself.
    let outer = make(deck, "Outer", 1).await;
    let include = async |into: Uuid, what: Uuid| study::include_quiz(&pool, board, into, what, maya.id).await.unwrap();
    assert_eq!(include(outer, both).await, study::Included::Yes);
    assert_eq!(include(outer, unit1).await, study::Included::Yes);
    assert_eq!(study::quiz(&pool, board, outer, maya.id).await.unwrap().unwrap().all_questions().len(), 6);
    assert_eq!(include(outer, outer).await, study::Included::Loop);
    assert_eq!(include(unit1, outer).await, study::Included::Loop);
    assert_eq!(include(unit2, both).await, study::Included::Loop);

    // Copied with what it includes; taken out, the others stay as they are.
    let copy = study::copy_quiz(&pool, board, both, other, maya.id).await.unwrap().unwrap();
    let copied = study::quiz(&pool, board, copy, maya.id).await.unwrap().unwrap();
    assert_eq!(copied.includes.iter().map(|i| i.id).collect::<Vec<_>>(), [unit1, unit2]);
    assert!(study::remove_quiz_include(&pool, board, both, unit2).await.unwrap());
    assert!(!study::remove_quiz_include(&pool, board, both, unit2).await.unwrap());
    assert_eq!(study::quiz(&pool, board, both, maya.id).await.unwrap().unwrap().all_questions().len(), 2);
    assert_eq!(study::quiz(&pool, board, unit2, maya.id).await.unwrap().unwrap().questions.len(), 3);

    // Not across boards.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert_eq!(study::include_quiz(&pool, zine, both, unit2, maya.id).await.unwrap(), study::Included::Missing);
    assert!(study::combine_quizzes(&pool, zine, deck, maya.id, "Sneaky", &[unit1]).await.unwrap().is_none());
    let choices = study::quiz_choices(&pool, board, maya.id).await.unwrap();
    assert_eq!(choices.len(), 5);
    assert!(study::quiz_choices(&pool, zine, maya.id).await.unwrap().is_empty());
}
