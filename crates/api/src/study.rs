//! Study spaces: what's kept beside decks and quizzes, which apps write
//! on the device (`api::sync`): studying and taking quizzes (each member's
//! progress is their own, `db::study`) and card pictures. Any member can
//! study, take quizzes and start their own progress over, viewers too.

use dioxus::{fullstack::FileStream, prelude::*};
use uuid::Uuid;

use models::study::{CardProgress, DeckRecords, SpaceRecords};

#[cfg(feature = "server")]
use crate::boards::ensure_in;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db::{self, spaces::Holder},
    error::{Found, OrInternal},
    state::AppState,
};
#[cfg(feature = "server")]
use models::study::{MAX_QUIZ_QUESTIONS, QUIZ_LENGTH};

/// Your standing on a study space's decks, and your quiz scores there.
#[get("/api/boards/{board}/spaces/{space}/study-records", user: BoardUser, state: Extension<AppState>)]
pub async fn space_records(board: Uuid, space: Uuid) -> Result<SpaceRecords, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    db::study::space_records(&state.db, board, space, user.0.id).await.or_internal()
}

/// Your progress on a deck's cards, how everyone's getting on with it,
/// and your scores on its quizzes.
#[get("/api/boards/{board}/decks/{deck}/records", user: BoardUser, state: Extension<AppState>)]
pub async fn deck_records(board: Uuid, deck: Uuid) -> Result<DeckRecords, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    db::study::deck_records(&state.db, board, deck, user.0.id).await.or_internal()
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

/// You got a card right or not, studying: it moves up a box or back to
/// the first. Returns where it is now.
#[post("/api/boards/{board}/decks/{deck}/cards/{card}/answer", user: BoardUser, state: Extension<AppState>)]
pub async fn answer_card(board: Uuid, deck: Uuid, card: String, right: bool) -> Result<CardProgress, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    db::study::record_answer(&state.db, board, deck, &card, user.0.id, right)
        .await
        .found_or("no such card, or its deck is in the trash")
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
    let most = if quiz.is_some() { MAX_QUIZ_QUESTIONS } else { QUIZ_LENGTH };
    let fits = total > 0 && total as usize <= most && (0..=total).contains(&correct);
    fits.or_bad_request("that isn't a score this quiz could have")?;
    db::study::record_quiz(&state.db, board, deck, user.0.id, quiz, correct, total)
        .await
        .found_or("this deck or quiz has been moved to the trash or deleted")
}

/// Forgets your progress through a deck, so every card is new again.
#[post("/api/boards/{board}/decks/{deck}/reset", user: BoardUser, state: Extension<AppState>)]
pub async fn reset_progress(board: Uuid, deck: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Deck(deck), None).await?;
    db::study::reset_progress(&state.db, board, deck, user.0.id).await.found_or("no such deck")
}
