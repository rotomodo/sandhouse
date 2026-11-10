//! Study spaces' decks and saved quizzes (`api::study`): what the app
//! does on the server beside writing their documents on the device
//! (`api::sync`): copying cards and quizzes between decks, and the trash.
//! MCP changes them as files (`actions::space_docs`).

use std::borrow::Cow;

use serde_json::Value;
use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{self, space_docs::Changed, spaces::Holder};
use models::{
    board::Permission,
    space_doc::{Kind, new_id},
    study::{CardFile, CardInput, DECK, QUIZ, QuizInput},
};

const DECK_GONE: (&str, &str) =
    ("this deck has been moved to the trash or deleted", "no such deck, or it's in the trash");

fn deck_gone(actor: &Actor<'_>) -> Cow<'static, str> {
    actor.say(DECK_GONE.0, DECK_GONE.1)
}

/// A change's answer, or why it didn't happen.
fn done<T>(changed: Changed<T>, gone: Cow<'static, str>) -> ActionResult<T> {
    match changed {
        Changed::Done(answer) => Ok(answer),
        Changed::Gone => Err(ActionError::NotFound(gone)),
        Changed::Refused(why) => Err(invalid(why)),
    }
}

fn to_value<T: serde::Serialize>(file: &T) -> ActionResult<Value> {
    serde_json::to_value(file).map_err(|err| ActionError::Internal(sqlx::Error::Decode(err.into())))
}

/// Copies the cards of `from` (which the actor may read; text and
/// drawings, not anyone's progress) that `to` doesn't have already (the
/// same front, back and drawings) to the end of `to` (which they may add
/// cards to), in order, and returns how many.
pub async fn copy_cards(actor: &Actor<'_>, board: Uuid, from: Uuid, to: Uuid) -> ActionResult<i64> {
    if from == to {
        return Err(ActionError::BadRequest("pick another deck to copy the cards to".into()));
    }
    actor.within(board, Holder::Deck(from), Need::Read).await?;
    actor.within(board, Holder::Deck(to), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let source = db::study::deck(db, board, from).await?.found(deck_gone(actor))?;
    let changed = db::study::change_deck(db, board, to, actor.user, |file| {
        let mut copied = 0;
        for card in source.cards {
            let input = card.input();
            if !file.cards.iter().any(|there| there.input() == input) {
                file.cards.push(new_card(input));
                copied += 1;
            }
        }
        Ok(copied)
    })
    .await?;
    done(changed, deck_gone(actor))
}

/// A card for a deck's document, with an id of its own.
fn new_card(card: CardInput) -> CardFile {
    CardFile {
        id: new_id(),
        front: card.front,
        back: card.back,
        front_diagram: card.front_diagram,
        back_diagram: card.back_diagram,
    }
}

/// Moves a deck, with its quizzes, to the trash.
pub async fn trash_deck(actor: &Actor<'_>, board: Uuid, deck: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Delete)).await?;
    db::space_docs::trash(&actor.state.db, board, deck, &DECK, actor.user)
        .await?
        .found("no such deck, or it's in the trash already".into())
}

/// Takes a deck, with its quizzes, out of the trash.
pub async fn restore_deck(actor: &Actor<'_>, board: Uuid, deck: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Delete)).await?;
    db::space_docs::restore(&actor.state.db, board, deck, &DECK).await?.found("no such deck in the trash".into())
}

/// Deletes a deck in the trash for good, with its quizzes and everyone's
/// progress.
pub async fn delete_deck(actor: &Actor<'_>, board: Uuid, deck: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Delete)).await?;
    db::space_docs::delete(&actor.state.db, board, deck, &DECK).await?.found("no such deck in the trash".into())
}

/// Saves `quiz` (already checked) on the deck, after its others, and
/// returns its id.
async fn create_quiz(actor: &Actor<'_>, board: Uuid, deck: Uuid, quiz: QuizInput) -> ActionResult<Uuid> {
    let found = db::space_docs::read(&actor.state.db, board, deck).await?;
    let found = found.filter(|read| read.live && read.kind.name() == DECK.name()).found(deck_gone(actor))?;
    super::space_docs::create(actor, board, found.space, Some(deck), &QUIZ, to_value(&quiz)?).await
}

/// Copies a quiz (which the actor may read) to the end of `to`'s quizzes
/// (which they may add to), unless `to` has the same quiz already: the
/// copy's id and true, or that one's and false.
pub async fn copy_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid, to: Uuid) -> ActionResult<(Uuid, bool)> {
    actor.within(board, Holder::Quiz(quiz), Need::Read).await?;
    actor.within(board, Holder::Deck(to), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let gone = actor.say(DECK_GONE.0, "no such quiz or deck, or the deck is in the trash");
    let (_, input) = db::study::quiz(db, board, quiz).await?.found(gone)?;
    // `same_quiz` doesn't look at the deck: one in the trash takes none.
    let target = db::space_docs::read(db, board, to).await?;
    target.filter(|read| read.live && read.kind.name() == DECK.name()).found(deck_gone(actor))?;
    if let Some(there) = db::study::same_quiz(db, board, to, &input).await? {
        return Ok((there, false));
    }
    Ok((create_quiz(actor, board, to, input).await?, true))
}

/// Moves a quiz to the trash.
pub async fn trash_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Delete)).await?;
    db::space_docs::trash(&actor.state.db, board, quiz, &QUIZ, actor.user)
        .await?
        .found("no such quiz, or it's in the trash already".into())
}

/// Takes a quiz out of the trash.
pub async fn restore_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Delete)).await?;
    db::space_docs::restore(&actor.state.db, board, quiz, &QUIZ).await?.found("no such quiz in the trash".into())
}

/// Deletes a quiz in the trash for good. Scores on it stay in its deck's
/// members' progress.
pub async fn delete_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Delete)).await?;
    db::space_docs::delete(&actor.state.db, board, quiz, &QUIZ).await?.found("no such quiz in the trash".into())
}
