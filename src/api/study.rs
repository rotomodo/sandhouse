//! Study spaces: decks, cards, studying and quizzes. Any member can study,
//! take quizzes and start their own progress over, viewers too;
//! collaborators and up add and edit decks and cards; editors and up
//! delete cards, and trash, put back and delete decks. Each member's
//! progress is their own (`db::study`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::study::{Card, CardProgress, Deck, StudySpace, TrashedDeck};

#[cfg(feature = "server")]
use crate::{
    api::boards::{ensure_can, ensure_member},
    models::{
        board::Permission,
        space::SpaceKind,
        study::{QUIZ_LENGTH, parse_bulk, validate_card, validate_deck},
    },
    server::{
        auth::session::CurrentUser,
        db,
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// A study space's decks, with your progress, and its notes.
#[get("/api/boards/{board}/spaces/{space}/study", user: CurrentUser, state: Extension<AppState>)]
pub async fn study_space(board: Uuid, space: Uuid) -> Result<StudySpace, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let found = db::spaces::find(&state.db, board, space).await.or_internal()?;
    let live = found.is_some_and(|(found, trashed_at)| found.kind == SpaceKind::Study && trashed_at.is_none());
    live.or_not_found("no such study space, or it's in the trash")?;
    let decks = db::study::decks(&state.db, board, space, user.0.id).await.or_internal()?;
    let notes = db::pages::in_space(&state.db, space).await.or_internal()?;
    Ok(StudySpace { decks, notes })
}

/// Adds a deck to a study space, after the others, and returns its id.
#[post("/api/boards/{board}/spaces/{space}/decks", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_deck(board: Uuid, space: Uuid, title: String, description: String) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    ensure_can(&state, board, user.0.id, Permission::Edit).await?;
    let (title, description) = (title.trim(), description.trim());
    validate_deck(title, description).map_err(bad_request)?;
    let id = db::study::create_deck(&state.db, board, space, user.0.id, title, description).await.or_internal()?;
    id.or_not_found("no such study space, or it's in the trash")
}

/// A deck, in the trash or not (`trashed_at` says), with its cards and
/// your progress on each, and how the members are getting on.
#[get("/api/boards/{board}/decks/{deck}", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_deck(board: Uuid, deck: Uuid) -> Result<Deck, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let found = db::study::deck(&state.db, board, deck, user.0.id).await.or_internal()?;
    found.or_not_found("no such deck")
}

/// A deck's new title and description.
#[post("/api/boards/{board}/decks/{deck}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_deck(board: Uuid, deck: Uuid, title: String, description: String) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Edit).await?;
    let (title, description) = (title.trim(), description.trim());
    validate_deck(title, description).map_err(bad_request)?;
    let updated = db::study::update_deck(&state.db, board, deck, title, description).await.or_internal()?;
    updated.or_not_found("this deck has been moved to the trash or deleted")
}

/// Moves a deck, with its cards, to the trash.
#[post("/api/boards/{board}/decks/{deck}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trash_deck(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Delete).await?;
    let trashed = db::study::trash_deck(&state.db, board, deck, user.0.id).await.or_internal()?;
    trashed.or_not_found("no such deck, or it's in the trash already")
}

/// The decks in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/decks-trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trashed_decks(board: Uuid) -> Result<Vec<TrashedDeck>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::study::trashed_decks(&state.db, board).await.or_internal()
}

#[post("/api/boards/{board}/decks/{deck}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_deck(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Delete).await?;
    let restored = db::study::restore_deck(&state.db, board, deck).await.or_internal()?;
    restored.or_not_found("no such deck in the trash")
}

/// Deletes a deck in the trash for good, with its cards and everyone's
/// progress.
#[post("/api/boards/{board}/decks/{deck}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_deck(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Delete).await?;
    let deleted = db::study::delete_deck(&state.db, board, deck).await.or_internal()?;
    deleted.or_not_found("no such deck in the trash")
}

/// Adds a card at the end of the deck, and returns it.
#[post("/api/boards/{board}/decks/{deck}/cards", user: CurrentUser, state: Extension<AppState>)]
pub async fn add_card(board: Uuid, deck: Uuid, front: String, back: String) -> Result<Card, HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Edit).await?;
    let card = (front.trim().to_owned(), back.trim().to_owned());
    validate_card(&card.0, &card.1).map_err(bad_request)?;
    let added = db::study::add_cards(&state.db, board, deck, user.0.id, &[card]).await.or_internal()?;
    let added = added.or_not_found("this deck has been moved to the trash or deleted")?;
    added.into_iter().next().or_internal_server_error("internal error")
}

/// Adds the cards in pasted text (`models::study::parse_bulk`, one per
/// line) at the end of the deck, in order, and returns them.
#[post("/api/boards/{board}/decks/{deck}/cards/bulk", user: CurrentUser, state: Extension<AppState>)]
pub async fn add_cards(board: Uuid, deck: Uuid, text: String) -> Result<Vec<Card>, HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Edit).await?;
    let cards = parse_bulk(&text).map_err(bad_request)?;
    let added = db::study::add_cards(&state.db, board, deck, user.0.id, &cards).await.or_internal()?;
    added.or_not_found("this deck has been moved to the trash or deleted")
}

/// A card's new front and back.
#[post("/api/boards/{board}/cards/{card}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_card(board: Uuid, card: Uuid, front: String, back: String) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Edit).await?;
    let (front, back) = (front.trim(), back.trim());
    validate_card(front, back).map_err(bad_request)?;
    let updated = db::study::update_card(&state.db, board, card, front, back).await.or_internal()?;
    updated.or_not_found("no such card, or its deck is in the trash")
}

/// Deletes a card for good, with everyone's progress on it.
#[post("/api/boards/{board}/cards/{card}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_card(board: Uuid, card: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Delete).await?;
    let deleted = db::study::delete_card(&state.db, board, card).await.or_internal()?;
    deleted.or_not_found("no such card, or its deck is in the trash")
}

/// You got a card right or not, studying: it moves up a box or back to
/// the first. Returns where it is now.
#[post("/api/boards/{board}/cards/{card}/answer", user: CurrentUser, state: Extension<AppState>)]
pub async fn answer_card(board: Uuid, card: Uuid, right: bool) -> Result<CardProgress, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let progress = db::study::record_answer(&state.db, board, card, user.0.id, right).await.or_internal()?;
    progress.or_not_found("no such card, or its deck is in the trash")
}

/// Keeps your score on a finished quiz.
#[post("/api/boards/{board}/decks/{deck}/quiz", user: CurrentUser, state: Extension<AppState>)]
pub async fn finish_quiz(board: Uuid, deck: Uuid, correct: i16, total: i16) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let fits = total > 0 && total as usize <= QUIZ_LENGTH && (0..=total).contains(&correct);
    fits.or_bad_request("that isn't a score this quiz could have")?;
    let kept = db::study::record_quiz(&state.db, board, deck, user.0.id, correct, total).await.or_internal()?;
    kept.or_not_found("this deck has been moved to the trash or deleted")
}

/// Forgets your progress through a deck, so every card is new again.
#[post("/api/boards/{board}/decks/{deck}/reset", user: CurrentUser, state: Extension<AppState>)]
pub async fn reset_progress(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let reset = db::study::reset_progress(&state.db, board, deck, user.0.id).await.or_internal()?;
    reset.or_not_found("no such deck")
}
