//! `db::study` and `actions::study`: what's kept beside decks and quizzes
//! (each member's progress, quiz scores), copying between decks, the trash
//! (with the shared `trash` tests), and keeping each board's decks to
//! itself. The documents themselves are written as the app writes them,
//! whole, through `actions::space_docs` (`app`).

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
    study::{CardInput, DeckRecords, QuizInput, QuizQuestion, TOP_BOX, interval},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    ANYONE,
    actions::{signed_in, state},
    space_of,
    trash::{Kind, new_space, trash_contract},
    user,
};

/// Decks and quizzes made and changed as the app does, writing each
/// document whole (on the device, then sent; here, straight to the
/// server, through `actions::space_docs`, as MCP's file tools do).
pub(crate) mod app {
    use backend::actions::{self, ActionError, ActionResult, Actor};
    use models::{
        space_doc::new_id,
        study::{CardFile, CardInput, DECK, DeckFile, QUIZ, QuizInput},
    };
    use serde_json::Value;
    use sqlx::types::Uuid;

    /// A kind's file, to and from its JSON.
    trait File: Sized {
        fn from_value(value: Value) -> Self;
        fn to_value(&self) -> Value;
    }

    impl File for DeckFile {
        fn from_value(value: Value) -> Self {
            serde_json::from_value(value).unwrap()
        }
        fn to_value(&self) -> Value {
            serde_json::to_value(self).unwrap()
        }
    }

    impl File for QuizInput {
        fn from_value(value: Value) -> Self {
            serde_json::from_value(value).unwrap()
        }
        fn to_value(&self) -> Value {
            serde_json::to_value(self).unwrap()
        }
    }

    fn card(card: CardInput) -> CardFile {
        let card = card.trimmed();
        CardFile {
            id: new_id(),
            front: card.front,
            back: card.back,
            front_diagram: card.front_diagram,
            back_diagram: card.back_diagram,
        }
    }

    /// Makes a deck with `cards`: its id.
    pub async fn create_deck(
        actor: &Actor<'_>,
        board: Uuid,
        space: Uuid,
        title: &str,
        description: &str,
        cards: &[CardInput],
    ) -> ActionResult<Uuid> {
        let file = DeckFile {
            title: title.into(),
            description: description.into(),
            cards: cards.iter().cloned().map(card).collect(),
        };
        actions::space_docs::create(actor, board, space, None, &DECK, serde_json::to_value(file).unwrap()).await
    }

    /// Document `id` read as `T`, changed by `edit`, and written back.
    async fn change<T: File, R>(
        actor: &Actor<'_>,
        board: Uuid,
        id: Uuid,
        edit: impl FnOnce(&mut T) -> ActionResult<R>,
    ) -> ActionResult<R> {
        let read = actions::space_docs::read(actor, board, id).await?;
        let mut file = T::from_value(read.value);
        let done = edit(&mut file)?;
        let value = file.to_value();
        actions::space_docs::write(actor, board, id, Some(&read.version), value).await?;
        Ok(done)
    }

    /// Adds `cards` at the end of the deck: them, with their ids.
    pub async fn add_cards(
        actor: &Actor<'_>,
        board: Uuid,
        deck: Uuid,
        cards: &[CardInput],
    ) -> ActionResult<Vec<CardFile>> {
        let added: Vec<CardFile> = cards.iter().cloned().map(card).collect();
        change(actor, board, deck, |file: &mut DeckFile| {
            file.cards.extend(added.clone());
            Ok(added)
        })
        .await
    }

    fn no_card() -> ActionError {
        ActionError::NotFound("no such card".into())
    }

    pub async fn update_card(
        actor: &Actor<'_>,
        board: Uuid,
        deck: Uuid,
        id: &str,
        input: CardInput,
    ) -> ActionResult<()> {
        change(actor, board, deck, |file: &mut DeckFile| {
            let there = file.cards.iter_mut().find(|there| there.id == id).ok_or_else(no_card)?;
            *there = CardFile { id: id.to_owned(), ..card(input) };
            Ok(())
        })
        .await
    }

    pub async fn delete_card(actor: &Actor<'_>, board: Uuid, deck: Uuid, id: &str) -> ActionResult<()> {
        change(actor, board, deck, |file: &mut DeckFile| {
            let before = file.cards.len();
            file.cards.retain(|there| there.id != id);
            if file.cards.len() == before { Err(no_card()) } else { Ok(()) }
        })
        .await
    }

    pub async fn update_deck(
        actor: &Actor<'_>,
        board: Uuid,
        deck: Uuid,
        title: &str,
        description: &str,
    ) -> ActionResult<()> {
        change(actor, board, deck, |file: &mut DeckFile| {
            (file.title, file.description) = (title.into(), description.into());
            Ok(())
        })
        .await
    }

    /// Saves a quiz on `deck` (in its space): its id.
    pub async fn create_quiz(actor: &Actor<'_>, board: Uuid, deck: Uuid, quiz: QuizInput) -> ActionResult<Uuid> {
        let space = actions::space_docs::read(actor, board, deck).await?.space;
        actions::space_docs::create(actor, board, space, Some(deck), &QUIZ, serde_json::to_value(quiz).unwrap()).await
    }

    pub async fn update_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid, input: QuizInput) -> ActionResult<()> {
        change(actor, board, quiz, |file: &mut QuizInput| {
            *file = input;
            Ok(())
        })
        .await
    }
}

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
    app::create_deck(&Actor::app(&state, &by), board, space, title, "", cards).await.unwrap()
}

/// Deck `deck`'s document.
pub(crate) async fn deck_file(pool: &PgPool, board: Uuid, deck: Uuid) -> models::study::DeckFile {
    study::deck(pool, board, deck).await.unwrap().expect("deck exists")
}

/// The decks in `space` out of the trash, and `viewer`'s standing on each
/// as (id, waiting, learned).
async fn standings(pool: &PgPool, board: Uuid, space: Uuid, viewer: Uuid) -> Vec<(Uuid, i64, i64)> {
    let records = study::space_records(pool, board, space, viewer).await.unwrap();
    records.decks.into_iter().map(|deck| (deck.deck, deck.waiting, deck.learned)).collect()
}

async fn records(pool: &PgPool, board: Uuid, deck: Uuid, viewer: Uuid) -> DeckRecords {
    study::deck_records(pool, board, deck, viewer).await.unwrap()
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

/// Whether document `id` opens, and whether it's in the trash.
async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
    db::space_docs::read(pool, board, id).await.unwrap().map(|read| read.trashed_at.is_some())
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
        standings(pool, board, space, viewer).await.into_iter().map(|(id, _, _)| id).collect()
    }
    async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
        opened(pool, board, id).await
    }
}

trash_contract!(Decks in a space);

/// Cards from pairs.
fn cards(pairs: &[(&str, &str)]) -> Vec<CardInput> {
    pairs.iter().map(|(front, back)| CardInput::text(*front, *back)).collect()
}

/// A board of `actor`'s with a study space and a deck of three cards in
/// it, and the cards' ids.
async fn deck_of_three(pool: &PgPool, actor: &Actor<'_>) -> (Uuid, Uuid, Uuid, Vec<String>) {
    let board = boards::create(pool, actor.user, "Biology study group").await.unwrap();
    let space = space_of(pool, board, SpaceKind::Study).await;
    let three = cards(&[("ATP", "energy"), ("Mitosis", "division"), ("Osmosis", "water")]);
    let deck = app::create_deck(actor, board, space, "Cells", "Unit 1", &three).await.unwrap();
    let ids = deck_file(pool, board, deck).await.cards;
    (board, space, deck, ids.into_iter().map(|card| card.id).collect())
}

#[sqlx::test]
async fn decks_list_with_your_own_waiting_and_learned_counts(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;
    let later = app::create_deck(&app, board, space, "Genetics", "", &[]).await.unwrap();

    let mut listed = standings(&pool, board, space, maya.id).await;
    listed.sort_by_key(|(id, _, _)| *id != deck);
    assert_eq!(listed, [(deck, 0, 0), (later, 0, 0)]);

    // Right once: box 2, not due for a while.
    let progress = study::record_answer(&pool, board, deck, &ids[0], maya.id, true).await.unwrap().unwrap();
    assert_eq!((progress.box_, progress.reviews, progress.lapses), (2, 1, 0));
    assert!(progress.due_at > Utc::now() + interval(2) - chrono::Duration::minutes(1));
    // Missed: box 1, due at once.
    let progress = study::record_answer(&pool, board, deck, &ids[1], maya.id, false).await.unwrap().unwrap();
    assert_eq!(progress.box_, 1);
    assert!(progress.due_at <= Utc::now());

    let listed = standings(&pool, board, space, maya.id).await;
    let mine = listed.iter().find(|(id, _, _)| *id == deck).unwrap();
    assert_eq!((mine.1, mine.2), (1, 0), "only the one got right waits");

    // Someone else's progress is their own.
    let jonah = user(&pool, "jonah").await;
    assert!(standings(&pool, board, space, jonah.id).await.iter().all(|(_, waiting, _)| *waiting == 0));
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
    assert_eq!(standings(&pool, board, space, maya.id).await[0].2, 1);

    // A miss from the top is a lapse; a miss of a new card isn't.
    let missed = study::record_answer(&pool, board, deck, &ids[0], maya.id, false).await.unwrap().unwrap();
    assert_eq!((missed.box_, missed.reviews, missed.lapses), (1, 7, 1));
    let new = study::record_answer(&pool, board, deck, &ids[1], maya.id, false).await.unwrap().unwrap();
    assert_eq!(new.lapses, 0);
    // Not a card of the deck's.
    assert!(study::record_answer(&pool, board, deck, "nope", maya.id, true).await.unwrap().is_none());

    // The records have it, card by card.
    let kept = records(&pool, board, deck, maya.id).await;
    let progress = |card: &str| kept.cards.iter().find(|(id, _)| id == card).map(|(_, progress)| *progress);
    assert_eq!(progress(&ids[0]).unwrap().box_, 1);
    assert!(progress(&ids[2]).is_none());

    // Starting over forgets it all.
    assert!(study::reset_progress(&pool, board, deck, maya.id).await.unwrap());
    let kept = records(&pool, board, deck, maya.id).await;
    assert!(kept.cards.is_empty());
    assert!(kept.members.is_empty());
}

#[sqlx::test]
async fn a_deleted_cards_progress_no_longer_counts(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;

    study::record_answer(&pool, board, deck, &ids[2], maya.id, true).await.unwrap().unwrap();
    app::delete_card(&app, board, deck, &ids[2]).await.unwrap();

    assert!(records(&pool, board, deck, maya.id).await.members.is_empty());
    assert_eq!(standings(&pool, board, space, maya.id).await, [(deck, 0, 0)]);
    assert!(study::record_answer(&pool, board, deck, &ids[2], maya.id, true).await.unwrap().is_none());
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

    let members = records(&pool, board, deck, maya.id).await.members;
    let shown: Vec<_> = members.iter().map(|m| (m.user.id, m.seen, m.learned, m.last_quiz)).collect();
    assert_eq!(shown, [(jonah.id, 2, 1, None), (maya.id, 0, 0, Some((3, 3)))]);
    assert!(members.iter().all(|m| m.last_studied.is_some()));

    // Someone who's left the board isn't listed.
    assert!(boards::remove(&pool, board, jonah.id).await.unwrap());
    let members = records(&pool, board, deck, maya.id).await.members;
    assert_eq!(members.iter().map(|m| m.user.id).collect::<Vec<_>>(), [maya.id]);
}

#[sqlx::test]
async fn decks_in_the_trash_cant_be_changed_or_studied(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;

    actions::study::trash_deck(&app, board, deck).await.unwrap();

    // Still opens, cards and all, says so, and can't be changed or studied.
    assert_eq!(opened(&pool, board, deck).await, Some(true));
    assert_eq!(deck_file(&pool, board, deck).await.cards.len(), 3);
    gone(app::update_deck(&app, board, deck, "Late", "").await);
    assert!(study::record_answer(&pool, board, deck, &ids[0], maya.id, true).await.unwrap().is_none());
    assert!(!study::record_quiz(&pool, board, deck, maya.id, None, 1, 1).await.unwrap());

    // The trash counts its cards.
    let trashed = study::trashed_decks(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trashed.iter().map(|d| (d.id, d.cards)).collect::<Vec<_>>(), [(deck, 3)]);
    actions::study::restore_deck(&app, board, deck).await.unwrap();
    assert_eq!(standings(&pool, board, space, maya.id).await.len(), 1);
}

#[sqlx::test]
async fn a_trashed_space_takes_its_decks_out_of_sight(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;

    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    gone(app::create_deck(&app, board, space, "New", "", &[]).await);
    assert!(study::record_answer(&pool, board, deck, &ids[0], maya.id, true).await.unwrap().is_none());
    gone(app::update_deck(&app, board, deck, "Late", "").await);

    assert!(spaces::restore(&pool, board, space).await.unwrap());
    assert_eq!(standings(&pool, board, space, maya.id).await, [(deck, 0, 0)]);
}

#[sqlx::test]
async fn decks_go_only_in_study_spaces(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let board = boards::create(&pool, maya.id, "Biology study group").await.unwrap();
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    let result = app::create_deck(&app, board, pages, "Cells", "", &[]).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");
    assert!(standings(&pool, board, pages, maya.id).await.is_empty());
}

#[sqlx::test]
async fn one_boards_decks_cant_be_reached_through_another(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    gone(app::create_deck(&app, zine, space, "Sneaky", "", &[]).await);
    assert!(standings(&pool, zine, space, maya.id).await.is_empty());
    assert!(study::deck(&pool, zine, deck).await.unwrap().is_none());
    gone(app::update_deck(&app, zine, deck, "Sneaky", "").await);
    assert!(study::record_answer(&pool, zine, deck, &ids[0], maya.id, true).await.unwrap().is_none());
    assert!(!study::record_quiz(&pool, zine, deck, maya.id, None, 1, 1).await.unwrap());
    assert!(!study::reset_progress(&pool, zine, deck, maya.id).await.unwrap());
    assert!(records(&pool, zine, deck, maya.id).await.cards.is_empty());
    let found = deck_file(&pool, board, deck).await;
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
    let added = app::add_cards(&app, board, deck, &[card, CardInput::text("plain", "card")]).await.unwrap();
    let found = deck_file(&pool, board, deck).await;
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
    let found = deck_file(&pool, board, deck).await;
    let stored = found.cards.iter().find(|c| c.id == added[0].id).unwrap();
    assert_eq!((stored.front.as_str(), stored.back_diagram.is_some()), ("Renamed", true));

    // A whole card can put one on or take it off; a side with neither is
    // refused.
    let input = CardInput { front_diagram: Some(drawing), ..CardInput::text("", "back") };
    app::update_card(&app, board, deck, &ids[0], input).await.unwrap();
    let result = app::update_card(&app, board, deck, &ids[0], CardInput::text("", "back")).await;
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
pub(crate) fn quiz_of(title: &str, n: usize) -> QuizInput {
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

/// `viewer`'s scores on `deck`'s quizzes out of the trash, as (quiz,
/// taken, last score), in the order they were made.
async fn scores(pool: &PgPool, board: Uuid, deck: Uuid, viewer: Uuid) -> Vec<(Uuid, i64, Option<(i16, i16)>)> {
    let mut scores = records(pool, board, deck, viewer).await.quizzes;
    let mut made = Vec::new();
    for score in &scores {
        made.push((db::space_docs::read(pool, board, score.quiz).await.unwrap().unwrap().created_at, score.quiz));
    }
    scores.sort_by_key(|score| made.iter().find(|(_, id)| *id == score.quiz).map(|(at, _)| *at));
    scores.into_iter().map(|score| (score.quiz, score.taken, score.last_score)).collect()
}

#[sqlx::test]
async fn quizzes_are_scored_and_trashed(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, _) = deck_of_three(&pool, &app).await;
    let other_deck = app::create_deck(&app, board, space, "Genetics", "", &[]).await.unwrap();

    let first = app::create_quiz(&app, board, deck, quiz_of("Unit 1", 3)).await.unwrap();
    let second = app::create_quiz(&app, board, deck, quiz_of("Unit 2", 2)).await.unwrap();
    assert_eq!(scores(&pool, board, deck, maya.id).await, [(first, 0, None), (second, 0, None)]);
    assert!(scores(&pool, board, other_deck, maya.id).await.is_empty());
    let (of, file) = study::quiz(&pool, board, first).await.unwrap().unwrap();
    assert_eq!((of, file.questions), (deck, quiz_of("Unit 1", 3).questions));

    // Scores: the latest one is yours; a score bigger than the quiz, or
    // for another deck's quiz, isn't kept.
    assert!(study::record_quiz(&pool, board, deck, maya.id, Some(first), 1, 3).await.unwrap());
    assert!(study::record_quiz(&pool, board, deck, maya.id, Some(first), 3, 3).await.unwrap());
    assert!(!study::record_quiz(&pool, board, deck, maya.id, Some(second), 3, 3).await.unwrap());
    assert!(!study::record_quiz(&pool, board, other_deck, maya.id, Some(first), 1, 1).await.unwrap());
    assert_eq!(scores(&pool, board, deck, maya.id).await[0], (first, 2, Some((3, 3))));
    let jonah = user(&pool, "jonah").await;
    assert_eq!(scores(&pool, board, deck, jonah.id).await[0], (first, 2, None));
    let in_space = study::space_records(&pool, board, space, maya.id).await.unwrap().quizzes;
    assert_eq!(in_space.len(), 2);

    // In the trash: off the list, can't be changed or scored.
    actions::study::trash_quiz(&app, board, first).await.unwrap();
    assert_eq!(opened(&pool, board, first).await, Some(true));
    assert_eq!(scores(&pool, board, deck, maya.id).await.len(), 1);
    gone(app::update_quiz(&app, board, first, quiz_of("Late", 1)).await);
    assert!(!study::record_quiz(&pool, board, deck, maya.id, Some(first), 1, 1).await.unwrap());
    let trashed = study::trashed_quizzes(&pool, board, maya.id).await.unwrap();
    let shown: Vec<_> = trashed.iter().map(|q| (q.id, q.deck_id, q.deck_title.as_str(), q.questions)).collect();
    assert_eq!(shown, [(first, deck, "Cells", 3)]);

    // Deleted for good, its scores stay in the deck's progress.
    actions::study::delete_quiz(&app, board, first).await.unwrap();
    assert!(study::quiz(&pool, board, first).await.unwrap().is_none());
    let members = records(&pool, board, deck, maya.id).await.members;
    assert_eq!(members.iter().map(|m| (m.user.id, m.last_quiz)).collect::<Vec<_>>(), [(maya.id, Some((3, 3)))]);
}

#[sqlx::test]
async fn quizzes_copy_to_another_deck(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, _) = deck_of_three(&pool, &app).await;
    let other = app::create_deck(&app, board, space, "Genetics", "", &[]).await.unwrap();
    let quiz = app::create_quiz(&app, board, deck, quiz_of("Unit 1", 3)).await.unwrap();
    assert!(study::record_quiz(&pool, board, deck, maya.id, Some(quiz), 2, 3).await.unwrap());

    let (copy, new) = actions::study::copy_quiz(&app, board, quiz, other).await.unwrap();
    assert!(new);
    // Not twice: the deck has it now.
    assert_eq!(actions::study::copy_quiz(&app, board, quiz, other).await.unwrap(), (copy, false));
    let (of, copied) = study::quiz(&pool, board, copy).await.unwrap().unwrap();
    assert_eq!((of, copied), (other, quiz_of("Unit 1", 3)));
    // Its scores aren't copied.
    assert_eq!(scores(&pool, board, other, maya.id).await, [(copy, 0, None)]);

    // Not into a deck in the trash, whose quizzes leave the space's
    // records, nor across boards.
    actions::study::trash_deck(&app, board, other).await.unwrap();
    let in_space = study::space_records(&pool, board, space, maya.id).await.unwrap().quizzes;
    assert_eq!(in_space.iter().map(|score| score.quiz).collect::<Vec<_>>(), [quiz]);
    gone(actions::study::copy_quiz(&app, board, quiz, other).await);
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    gone(actions::study::copy_quiz(&app, zine, quiz, deck).await);
}

#[sqlx::test]
async fn cards_are_copied_to_another_deck(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let (board, space, deck, ids) = deck_of_three(&pool, &app).await;
    let other =
        app::create_deck(&app, board, space, "Everything", "All of it", &cards(&[("Gene", "unit of heredity")]))
            .await
            .unwrap();
    study::record_answer(&pool, board, deck, &ids[0], maya.id, true).await.unwrap();

    // Copied after what's there, in order, without anyone's progress.
    assert_eq!(actions::study::copy_cards(&app, board, deck, other).await.unwrap(), 3);
    let full = deck_file(&pool, board, other).await;
    let fronts: Vec<&str> = full.cards.iter().map(|card| card.front.as_str()).collect();
    assert_eq!(fronts, ["Gene", "ATP", "Mitosis", "Osmosis"]);
    assert!(records(&pool, board, other, maya.id).await.cards.is_empty());
    assert!(full.cards.iter().all(|card| !ids.contains(&card.id)), "the copies are cards of their own");
    // Copying again adds none: the deck has them all now.
    assert_eq!(actions::study::copy_cards(&app, board, deck, other).await.unwrap(), 0);
    assert_eq!(deck_file(&pool, board, other).await.cards.len(), 4);
    // The originals are untouched; nor into itself.
    assert_eq!(deck_file(&pool, board, deck).await.cards.len(), 3);
    let result = actions::study::copy_cards(&app, board, deck, deck).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // Not into a deck in the trash, nor from another board's.
    let private = new_space(&pool, board, SpaceKind::Study, maya.id, true).await;
    let mine = app::create_deck(&app, board, private, "Mine", "", &[]).await.unwrap();
    actions::study::trash_deck(&app, board, other).await.unwrap();
    gone(actions::study::copy_cards(&app, board, deck, other).await);
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    gone(actions::study::copy_cards(&app, zine, deck, mine).await);
}

/// Saved quizzes in the trash, as every kind with a trash is tested.
mod quizzes {
    use sqlx::{PgPool, types::Uuid};

    use backend::{actions, actions::Actor, db::study};
    use models::space::SpaceKind;

    use super::{app, app_user, found, new_deck, opened, owner_does};
    use crate::trash::{Kind, new_space, trash_contract};

    struct Quizzes;

    impl Kind for Quizzes {
        type Key = Uuid;

        async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
            let space = new_space(pool, board, SpaceKind::Study, by, private).await;
            let deck = new_deck(pool, board, space, by, "Cells", &[]).await;
            let (state, by) = app_user(pool, by).await;
            let quiz = super::quiz_of("Unit 1", 1);
            (app::create_quiz(&Actor::app(&state, &by), board, deck, quiz).await.unwrap(), space)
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
            let records = study::space_records(pool, board, space, viewer).await.unwrap();
            records.quizzes.into_iter().map(|score| score.quiz).collect()
        }
        async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
            opened(pool, board, id).await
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
    let quiz = app::create_quiz(&app, board, deck, quiz_of("Unit 1", 2)).await.unwrap();

    // In the trash: still there to open, but not to change or add to.
    actions::study::trash_deck(&app, board, deck).await.unwrap();
    assert!(study::quiz(&pool, board, quiz).await.unwrap().is_some());
    gone(app::create_quiz(&app, board, deck, quiz_of("Late", 1)).await);
    gone(app::update_quiz(&app, board, quiz, quiz_of("Late", 1)).await);
    gone(actions::study::delete_quiz(&app, board, quiz).await);
    assert!(!study::record_quiz(&pool, board, deck, maya.id, Some(quiz), 1, 2).await.unwrap());
    assert!(study::trashed_quizzes(&pool, board, maya.id).await.unwrap().is_empty(), "in there with its deck");

    actions::study::restore_deck(&app, board, deck).await.unwrap();
    app::update_quiz(&app, board, quiz, quiz_of("Back", 1)).await.unwrap();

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
    let quiz = app::create_quiz(&app, board, deck, quiz_of("Unit 1", 2)).await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    gone(app::create_quiz(&app, zine, deck, quiz_of("Sneaky", 1)).await);
    assert!(records(&pool, zine, deck, maya.id).await.quizzes.is_empty());
    assert!(study::quiz(&pool, zine, quiz).await.unwrap().is_none());
    gone(app::update_quiz(&app, zine, quiz, quiz_of("Sneaky", 1)).await);
    gone(actions::study::delete_quiz(&app, zine, quiz).await);
    assert!(study::quiz(&pool, board, quiz).await.unwrap().is_some());

    // In a private space, a quiz is its owner's, as its deck is.
    let private = new_space(&pool, board, SpaceKind::Study, maya.id, true).await;
    let hidden_deck = app::create_deck(&app, board, private, "Mine", "", &[]).await.unwrap();
    let hidden = app::create_quiz(&app, board, hidden_deck, quiz_of("Mine", 1)).await.unwrap();
    assert_eq!(spaces::sight(&pool, board, Holder::Quiz(quiz), jonah.id).await.unwrap(), Sight::Shared);
    assert_eq!(spaces::sight(&pool, board, Holder::Quiz(hidden), maya.id).await.unwrap(), Sight::Own);
    assert_eq!(spaces::sight(&pool, board, Holder::Quiz(hidden), jonah.id).await.unwrap(), Sight::Hidden);
}
