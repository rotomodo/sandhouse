//! Study spaces: decks, cards, studying and quizzes. Any member can study,
//! take quizzes and start their own progress over, viewers too;
//! collaborators and up add and edit decks and cards; editors and up
//! delete cards, and trash, put back and delete decks. Each member's
//! progress is their own (`db::study`).

use dioxus::{fullstack::FileStream, prelude::*};
use uuid::Uuid;

use crate::models::study::{Card, CardInput, CardProgress, Deck, StudySpace, TrashedDeck};

#[cfg(feature = "server")]
use crate::{
    api::boards::{ensure_in, ensure_member},
    models::{
        board::Permission,
        space::SpaceKind,
        study::{CARD_IMAGE_HOURLY_LIMIT, CARD_IMAGE_SIDE, QUIZ_LENGTH, card_image_url, parse_bulk, validate_deck},
    },
    server::{
        auth::session::CurrentUser,
        db::{self, spaces::Holder},
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// A study space's decks, with your progress, and its notes.
#[get("/api/boards/{board}/spaces/{space}/study", user: CurrentUser, state: Extension<AppState>)]
pub async fn study_space(board: Uuid, space: Uuid) -> Result<StudySpace, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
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
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Edit)).await?;
    let (title, description) = (title.trim(), description.trim());
    validate_deck(title, description).map_err(bad_request)?;
    let id = db::study::create_deck(&state.db, board, space, user.0.id, title, description).await.or_internal()?;
    id.or_not_found("no such study space, or it's in the trash")
}

/// A deck, in the trash or not (`trashed_at` says), with its cards and
/// your progress on each, and how the members are getting on.
#[get("/api/boards/{board}/decks/{deck}", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_deck(board: Uuid, deck: Uuid) -> Result<Deck, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    let found = db::study::deck(&state.db, board, deck, user.0.id).await.or_internal()?;
    found.or_not_found("no such deck")
}

/// A deck's new title and description.
#[post("/api/boards/{board}/decks/{deck}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_deck(board: Uuid, deck: Uuid, title: String, description: String) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), Some(Permission::Edit)).await?;
    let (title, description) = (title.trim(), description.trim());
    validate_deck(title, description).map_err(bad_request)?;
    let updated = db::study::update_deck(&state.db, board, deck, title, description).await.or_internal()?;
    updated.or_not_found("this deck has been moved to the trash or deleted")
}

/// Moves a deck, with its cards, to the trash.
#[post("/api/boards/{board}/decks/{deck}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trash_deck(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), Some(Permission::Delete)).await?;
    let trashed = db::study::trash_deck(&state.db, board, deck, user.0.id).await.or_internal()?;
    trashed.or_not_found("no such deck, or it's in the trash already")
}

/// The decks in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/decks-trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trashed_decks(board: Uuid) -> Result<Vec<TrashedDeck>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::study::trashed_decks(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/decks/{deck}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_deck(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), Some(Permission::Delete)).await?;
    let restored = db::study::restore_deck(&state.db, board, deck).await.or_internal()?;
    restored.or_not_found("no such deck in the trash")
}

/// Deletes a deck in the trash for good, with its cards and everyone's
/// progress.
#[post("/api/boards/{board}/decks/{deck}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_deck(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), Some(Permission::Delete)).await?;
    let deleted = db::study::delete_deck(&state.db, board, deck).await.or_internal()?;
    deleted.or_not_found("no such deck in the trash")
}

/// Adds a card at the end of the deck, and returns it.
#[post("/api/boards/{board}/decks/{deck}/cards", user: CurrentUser, state: Extension<AppState>)]
pub async fn add_card(board: Uuid, deck: Uuid, card: CardInput) -> Result<Card, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), Some(Permission::Edit)).await?;
    let card = card.trimmed();
    card.validate().map_err(bad_request)?;
    let added = db::study::add_cards(&state.db, board, deck, user.0.id, &[card]).await.or_internal()?;
    let added = added.or_not_found("this deck has been moved to the trash or deleted")?;
    added.into_iter().next().or_internal_server_error("internal error")
}

/// Adds the cards in pasted text (`models::study::parse_bulk`, one per
/// line) at the end of the deck, in order, and returns them.
#[post("/api/boards/{board}/decks/{deck}/cards/bulk", user: CurrentUser, state: Extension<AppState>)]
pub async fn add_cards(board: Uuid, deck: Uuid, text: String) -> Result<Vec<Card>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), Some(Permission::Edit)).await?;
    let cards: Vec<CardInput> =
        parse_bulk(&text).map_err(bad_request)?.into_iter().map(|(front, back)| CardInput::text(front, back)).collect();
    let added = db::study::add_cards(&state.db, board, deck, user.0.id, &cards).await.or_internal()?;
    added.or_not_found("this deck has been moved to the trash or deleted")
}

/// A card's new front and back, drawings and all, and the card as saved.
#[post("/api/boards/{board}/cards/{card}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_card(board: Uuid, card: Uuid, input: CardInput) -> Result<CardInput, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Card(card), Some(Permission::Edit)).await?;
    let input = input.trimmed();
    input.validate().map_err(bad_request)?;
    let updated = db::study::update_card(&state.db, board, card, &input).await.or_internal()?;
    updated.or_not_found("no such card, or its deck is in the trash")?;
    Ok(input)
}

/// Uploads a picture to put on a card, and returns its address, for the
/// card's Markdown (`![](…)`). The body is the file itself; the server
/// redraws it (see `server::images`), so what's stored is never what was
/// sent. Only the board's members can see it. For a card in `deck`, so a
/// private deck's owner can add them whatever their role.
#[post("/api/boards/{board}/decks/{deck}/card-images", user: CurrentUser, state: Extension<AppState>)]
pub async fn upload_card_image(board: Uuid, deck: Uuid, file: FileStream) -> Result<String, HttpError> {
    use crate::{
        models::post::POST_IMAGE_MAX_BYTES,
        server::images::{self, Fit, ImageError},
    };

    user.require_verified()?;
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), Some(Permission::Edit)).await?;
    let recent = db::study::card_images_last_hour(&state.db, user.0.id).await.or_internal()?;
    if recent >= CARD_IMAGE_HOURLY_LIMIT {
        return Err(HttpError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "that's a lot of pictures for one hour; try again later",
        ));
    }
    let upload = crate::api::posts::read_upload(file, POST_IMAGE_MAX_BYTES).await?;
    if upload.is_empty() {
        return Err(bad_request("pick a picture first".into()));
    }
    let image = images::process(upload, Fit::Within(CARD_IMAGE_SIDE)).await.map_err(|err| match err {
        ImageError::NotAnImage => bad_request("that doesn't look like a picture; try a JPEG, PNG, WebP or GIF".into()),
        ImageError::Internal => HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error"),
    })?;
    let id = db::study::save_card_image(&state.db, board, user.0.id, &image).await.or_internal()?;
    tracing::info!(board = %board, image_id = %id, bytes = image.data.len(), "card picture uploaded");
    Ok(card_image_url(id))
}

/// Deletes a card for good, with everyone's progress on it.
#[post("/api/boards/{board}/cards/{card}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_card(board: Uuid, card: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Card(card), Some(Permission::Delete)).await?;
    let deleted = db::study::delete_card(&state.db, board, card).await.or_internal()?;
    deleted.or_not_found("no such card, or its deck is in the trash")
}

/// You got a card right or not, studying: it moves up a box or back to
/// the first. Returns where it is now.
#[post("/api/boards/{board}/cards/{card}/answer", user: CurrentUser, state: Extension<AppState>)]
pub async fn answer_card(board: Uuid, card: Uuid, right: bool) -> Result<CardProgress, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Card(card), None).await?;
    let progress = db::study::record_answer(&state.db, board, card, user.0.id, right).await.or_internal()?;
    progress.or_not_found("no such card, or its deck is in the trash")
}

/// Keeps your score on a finished quiz.
#[post("/api/boards/{board}/decks/{deck}/quiz", user: CurrentUser, state: Extension<AppState>)]
pub async fn finish_quiz(board: Uuid, deck: Uuid, correct: i16, total: i16) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    let fits = total > 0 && total as usize <= QUIZ_LENGTH && (0..=total).contains(&correct);
    fits.or_bad_request("that isn't a score this quiz could have")?;
    let kept = db::study::record_quiz(&state.db, board, deck, user.0.id, correct, total).await.or_internal()?;
    kept.or_not_found("this deck has been moved to the trash or deleted")
}

/// Forgets your progress through a deck, so every card is new again.
#[post("/api/boards/{board}/decks/{deck}/reset", user: CurrentUser, state: Extension<AppState>)]
pub async fn reset_progress(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    let reset = db::study::reset_progress(&state.db, board, deck, user.0.id).await.or_internal()?;
    reset.or_not_found("no such deck")
}
