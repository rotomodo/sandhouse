//! Study spaces: decks, cards, studying and quizzes. Any member can study,
//! take quizzes and start their own progress over, viewers too;
//! collaborators and up add and edit decks and cards; editors and up
//! delete cards, and trash, put back and delete decks. Each member's
//! progress is their own (`db::study`).

use dioxus::{fullstack::FileStream, prelude::*};
use uuid::Uuid;

use models::study::{
    Card, CardInput, CardProgress, Deck, DeckChoice, Quiz, QuizChoice, QuizInput, QuizSummary, StudySpace, TrashedDeck,
    TrashedQuiz,
};

#[cfg(feature = "server")]
use crate::boards::{ensure_in, ensure_member};
#[cfg(feature = "server")]
use models::{
    board::Permission,
    space::SpaceKind,
    study::{IMPORTED_QUIZ_TITLE, MAX_QUIZ_RUN, QUIZ_LENGTH, parse_bulk, parse_quiz},
};
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor, Need},
    auth::session::BoardUser,
    db::{self, spaces::Holder},
    error::{Found, OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// A study space's decks, with your progress, and its notes.
#[get("/api/boards/{board}/spaces/{space}/study", user: BoardUser, state: Extension<AppState>)]
pub async fn study_space(board: Uuid, space: Uuid) -> Result<StudySpace, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    let found = db::spaces::find(&state.db, board, space).await.or_internal()?;
    let live = found.is_some_and(|(found, trashed_at)| found.kind == SpaceKind::Study && trashed_at.is_none());
    live.or_not_found("no such study space, or it's in the trash")?;
    let decks = db::study::decks(&state.db, board, space, user.0.id).await.or_internal()?;
    let notes = db::pages::in_space(&state.db, space, Some(user.0.id)).await.or_internal()?;
    Ok(StudySpace { decks, notes })
}

/// Adds a deck to a study space, after the others, and returns its id.
#[post("/api/boards/{board}/spaces/{space}/decks", user: BoardUser, state: Extension<AppState>)]
pub async fn create_deck(board: Uuid, space: Uuid, title: String, description: String) -> Result<Uuid, HttpError> {
    Ok(actions::study::create_deck(&Actor::app(&state, &user), board, space, &title, &description, &[]).await?)
}

/// A deck, in the trash or not (`trashed_at` says), with its cards and
/// your progress on each, and how the members are getting on.
#[get("/api/boards/{board}/decks/{deck}", user: BoardUser, state: Extension<AppState>)]
pub async fn get_deck(board: Uuid, deck: Uuid) -> Result<Deck, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    db::study::deck(&state.db, board, deck, user.0.id).await.found_or("no such deck")
}

/// A deck's new title and description.
#[post("/api/boards/{board}/decks/{deck}", user: BoardUser, state: Extension<AppState>)]
pub async fn update_deck(board: Uuid, deck: Uuid, title: String, description: String) -> Result<(), HttpError> {
    Ok(actions::study::update_deck(&Actor::app(&state, &user), board, deck, &title, &description).await?)
}

/// Moves a deck, with its cards, to the trash.
#[post("/api/boards/{board}/decks/{deck}/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trash_deck(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::trash_deck(&Actor::app(&state, &user), board, deck).await?)
}

/// The decks in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/decks-trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trashed_decks(board: Uuid) -> Result<Vec<TrashedDeck>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::study::trashed_decks(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/decks/{deck}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_deck(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::restore_deck(&Actor::app(&state, &user), board, deck).await?)
}

/// Deletes a deck in the trash for good, with its cards and everyone's
/// progress.
#[post("/api/boards/{board}/decks/{deck}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_deck(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), Some(Permission::Delete)).await?;
    db::study::delete_deck(&state.db, board, deck).await.found_or("no such deck in the trash")
}

/// Adds a card at the end of the deck, and returns it.
#[post("/api/boards/{board}/decks/{deck}/cards", user: BoardUser, state: Extension<AppState>)]
pub async fn add_card(board: Uuid, deck: Uuid, card: CardInput) -> Result<Card, HttpError> {
    // Checked before the card is, as ever; the action's own check is then free.
    let actor = Actor::app(&state, &user);
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let card = card.trimmed();
    card.validate().map_err(bad_request)?;
    let added = actions::study::add_cards(&actor, board, deck, &[card]).await?;
    added.into_iter().next().or_internal_server_error("internal error")
}

/// Adds the cards in pasted text (`models::study::parse_bulk`, one per
/// line) at the end of the deck, in order, and returns them.
#[post("/api/boards/{board}/decks/{deck}/cards/bulk", user: BoardUser, state: Extension<AppState>)]
pub async fn add_cards(board: Uuid, deck: Uuid, text: String) -> Result<Vec<Card>, HttpError> {
    // Checked before the text is, as ever; the action's own check is then free.
    let actor = Actor::app(&state, &user);
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let cards: Vec<CardInput> =
        parse_bulk(&text).map_err(bad_request)?.into_iter().map(|(front, back)| CardInput::text(front, back)).collect();
    Ok(actions::study::add_cards(&actor, board, deck, &cards).await?)
}

/// A card's new front and back, drawings and all, and the card as saved.
#[post("/api/boards/{board}/cards/{card}", user: BoardUser, state: Extension<AppState>)]
pub async fn update_card(board: Uuid, card: Uuid, input: CardInput) -> Result<CardInput, HttpError> {
    Ok(actions::study::update_card(&Actor::app(&state, &user), board, card, input).await?)
}

/// Uploads a picture to put on a card, and returns its address, for the
/// card's Markdown (`![](…)`). The body is the file itself; the server
/// redraws it (see `backend::images`), so what's stored is never what was
/// sent. Only the board's members can see it. For a card in `deck`, so a
/// private deck's owner can add them whatever their role.
#[post("/api/boards/{board}/decks/{deck}/card-images", user: BoardUser, state: Extension<AppState>)]
pub async fn upload_card_image(board: Uuid, deck: Uuid, file: FileStream) -> Result<String, HttpError> {
    let upload = backend::images::read_upload(file, models::post::POST_IMAGE_MAX_BYTES).await?;
    Ok(actions::images::upload(&Actor::app(&state, &user), board, Holder::Deck(deck), upload).await?)
}

/// Deletes a card for good, with everyone's progress on it.
#[post("/api/boards/{board}/cards/{card}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_card(board: Uuid, card: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::delete_card(&Actor::app(&state, &user), board, card).await?)
}

/// You got a card right or not, studying: it moves up a box or back to
/// the first. Returns where it is now.
#[post("/api/boards/{board}/cards/{card}/answer", user: BoardUser, state: Extension<AppState>)]
pub async fn answer_card(board: Uuid, card: Uuid, right: bool) -> Result<CardProgress, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Card(card), None).await?;
    db::study::record_answer(&state.db, board, card, user.0.id, right).await.found_or("no such card, or its deck is in the trash")
}

/// Keeps your score on a finished quiz: one of the deck's saved quizzes
/// (`quiz`), or a quick one made from its cards.
#[post("/api/boards/{board}/decks/{deck}/quiz", user: BoardUser, state: Extension<AppState>)]
pub async fn finish_quiz(
    board: Uuid,
    deck: Uuid,
    quiz: Option<Uuid>,
    correct: i16,
    total: i16,
) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    let most = if quiz.is_some() { MAX_QUIZ_RUN } else { QUIZ_LENGTH };
    let fits = total > 0 && total as usize <= most && (0..=total).contains(&correct);
    fits.or_bad_request("that isn't a score this quiz could have")?;
    db::study::record_quiz(&state.db, board, deck, user.0.id, quiz, correct, total)
        .await
        .found_or("this deck or quiz has been moved to the trash or deleted")
}

/// A deck's saved quizzes, with your latest score on each.
#[get("/api/boards/{board}/decks/{deck}/quizzes", user: BoardUser, state: Extension<AppState>)]
pub async fn deck_quizzes(board: Uuid, deck: Uuid) -> Result<Vec<QuizSummary>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    db::study::quizzes(&state.db, board, deck, user.0.id).await.or_internal()
}

/// A saved quiz, to take or change.
#[get("/api/boards/{board}/quizzes/{quiz}", user: BoardUser, state: Extension<AppState>)]
pub async fn get_quiz(board: Uuid, quiz: Uuid) -> Result<Quiz, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Quiz(quiz), None).await?;
    db::study::quiz(&state.db, board, quiz, user.0.id).await.found_or("no such quiz")
}

/// Saves a quiz written in the app on the deck, and returns its id.
#[post("/api/boards/{board}/decks/{deck}/quizzes", user: BoardUser, state: Extension<AppState>)]
pub async fn create_quiz(board: Uuid, deck: Uuid, quiz: QuizInput) -> Result<Uuid, HttpError> {
    Ok(actions::study::create_quiz(&Actor::app(&state, &user), board, deck, quiz).await?)
}

/// Saves a quiz from pasted text or JSON (`models::study::parse_quiz`) on
/// the deck, and returns its id.
#[post("/api/boards/{board}/decks/{deck}/quizzes/import", user: BoardUser, state: Extension<AppState>)]
pub async fn import_quiz(board: Uuid, deck: Uuid, text: String) -> Result<Uuid, HttpError> {
    // Checked before the text is, as ever; the action's own check is then free.
    let actor = Actor::app(&state, &user);
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let quiz = parse_quiz(&text, IMPORTED_QUIZ_TITLE).map_err(bad_request)?;
    Ok(actions::study::create_quiz(&actor, board, deck, quiz).await?)
}

/// Saves a quiz made from the deck's cards, up to `length` questions, and
/// returns its id.
#[post("/api/boards/{board}/decks/{deck}/quizzes/generate", user: BoardUser, state: Extension<AppState>)]
pub async fn generate_quiz(board: Uuid, deck: Uuid, length: u16) -> Result<Uuid, HttpError> {
    Ok(actions::study::generate_quiz(&Actor::app(&state, &user), board, deck, length.into()).await?)
}

/// A quiz's new title and questions.
#[post("/api/boards/{board}/quizzes/{quiz}", user: BoardUser, state: Extension<AppState>)]
pub async fn update_quiz(board: Uuid, quiz: Uuid, input: QuizInput) -> Result<QuizInput, HttpError> {
    Ok(actions::study::update_quiz(&Actor::app(&state, &user), board, quiz, input).await?)
}

/// Includes another quiz in this one: taking it asks that one's questions
/// too.
#[post("/api/boards/{board}/quizzes/{quiz}/includes", user: BoardUser, state: Extension<AppState>)]
pub async fn include_quiz(board: Uuid, quiz: Uuid, included: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::include_quiz(&Actor::app(&state, &user), board, quiz, included).await?)
}

/// Stops this quiz including another.
#[post("/api/boards/{board}/quizzes/{quiz}/includes/remove", user: BoardUser, state: Extension<AppState>)]
pub async fn remove_quiz_include(board: Uuid, quiz: Uuid, included: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::remove_quiz_include(&Actor::app(&state, &user), board, quiz, included).await?)
}

/// A new quiz on the deck made of others, and its id.
#[post("/api/boards/{board}/decks/{deck}/quizzes/combine", user: BoardUser, state: Extension<AppState>)]
pub async fn combine_quizzes(board: Uuid, deck: Uuid, title: String, quizzes: Vec<Uuid>) -> Result<Uuid, HttpError> {
    Ok(actions::study::combine_quizzes(&Actor::app(&state, &user), board, deck, &title, &quizzes).await?)
}

/// The board's saved quizzes you can see, but those in the trash: what a
/// quiz can include.
#[get("/api/boards/{board}/quiz-choices", user: BoardUser, state: Extension<AppState>)]
pub async fn quiz_choices(board: Uuid) -> Result<Vec<QuizChoice>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::study::quiz_choices(&state.db, board, user.0.id).await.or_internal()
}

/// A quiz's new title.
#[post("/api/boards/{board}/quizzes/{quiz}/rename", user: BoardUser, state: Extension<AppState>)]
pub async fn rename_quiz(board: Uuid, quiz: Uuid, title: String) -> Result<(), HttpError> {
    Ok(actions::study::rename_quiz(&Actor::app(&state, &user), board, quiz, &title).await?)
}

/// Copies a quiz to the end of another deck's quizzes, and returns the
/// copy's id.
#[post("/api/boards/{board}/quizzes/{quiz}/copy", user: BoardUser, state: Extension<AppState>)]
pub async fn copy_quiz(board: Uuid, quiz: Uuid, to: Uuid) -> Result<Uuid, HttpError> {
    Ok(actions::study::copy_quiz(&Actor::app(&state, &user), board, quiz, to).await?)
}

/// Moves a quiz to the trash.
#[post("/api/boards/{board}/quizzes/{quiz}/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trash_quiz(board: Uuid, quiz: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::trash_quiz(&Actor::app(&state, &user), board, quiz).await?)
}

#[post("/api/boards/{board}/quizzes/{quiz}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_quiz(board: Uuid, quiz: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::restore_quiz(&Actor::app(&state, &user), board, quiz).await?)
}

/// Deletes a quiz in the trash for good; scores on it stay.
#[post("/api/boards/{board}/quizzes/{quiz}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_quiz(board: Uuid, quiz: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::delete_quiz(&Actor::app(&state, &user), board, quiz).await?)
}

/// The quizzes in the board's trash (not those in it with their deck),
/// most recently trashed first.
#[get("/api/boards/{board}/quizzes-trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trashed_quizzes(board: Uuid) -> Result<Vec<TrashedQuiz>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::study::trashed_quizzes(&state.db, board, user.0.id).await.or_internal()
}

/// A deck's new title, its description left as it is.
#[post("/api/boards/{board}/decks/{deck}/rename", user: BoardUser, state: Extension<AppState>)]
pub async fn rename_deck(board: Uuid, deck: Uuid, title: String) -> Result<(), HttpError> {
    Ok(actions::study::rename_deck(&Actor::app(&state, &user), board, deck, &title).await?)
}

/// Includes another deck in this one: its cards are this deck's too.
#[post("/api/boards/{board}/decks/{deck}/includes", user: BoardUser, state: Extension<AppState>)]
pub async fn include_deck(board: Uuid, deck: Uuid, included: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::include_deck(&Actor::app(&state, &user), board, deck, included).await?)
}

/// Stops this deck including another.
#[post("/api/boards/{board}/decks/{deck}/includes/remove", user: BoardUser, state: Extension<AppState>)]
pub async fn remove_include(board: Uuid, deck: Uuid, included: Uuid) -> Result<(), HttpError> {
    Ok(actions::study::remove_include(&Actor::app(&state, &user), board, deck, included).await?)
}

/// Copies every card a deck has (its own and its included decks') to the
/// end of another, and returns how many.
#[post("/api/boards/{board}/decks/{deck}/copy-cards", user: BoardUser, state: Extension<AppState>)]
pub async fn copy_cards(board: Uuid, deck: Uuid, to: Uuid) -> Result<i64, HttpError> {
    Ok(actions::study::copy_cards(&Actor::app(&state, &user), board, deck, to).await?)
}

/// The board's decks you can see, but those in the trash, by space: what
/// something can be copied into. Which you may change is up to your role
/// in each space.
#[get("/api/boards/{board}/deck-choices", user: BoardUser, state: Extension<AppState>)]
pub async fn deck_choices(board: Uuid) -> Result<Vec<DeckChoice>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::study::deck_choices(&state.db, board, user.0.id).await.or_internal()
}

/// Forgets your progress through a deck, so every card is new again.
#[post("/api/boards/{board}/decks/{deck}/reset", user: BoardUser, state: Extension<AppState>)]
pub async fn reset_progress(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    db::study::reset_progress(&state.db, board, deck, user.0.id).await.found_or("no such deck")
}
