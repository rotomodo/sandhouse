//! Study spaces' decks, cards and saved quizzes (`api::study`, and MCP's
//! deck and quiz tools). Decks and quizzes are space documents: each
//! change here edits one (`db::study::change_deck`, `change_quiz`), so it
//! merges with what others change at the same time.

use std::borrow::Cow;

use serde_json::Value;
use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{self, space_docs::Changed, spaces::Holder};
use models::{
    board::Permission,
    space_doc::{Kind, new_id},
    study::{
        self, Card, CardFile, CardInput, DECK, DeckFile, MAX_BULK, MAX_QUIZ_QUESTIONS, MAX_QUIZ_TITLE, QUIZ, QuizInput,
        validate_deck, validate_quiz_title,
    },
};

const DECK_GONE: (&str, &str) =
    ("this deck has been moved to the trash or deleted", "no such deck, or it's in the trash");
const QUIZ_GONE: &str = "no such quiz, or its deck is in the trash";
const CARD_GONE: &str = "no such card, or its deck is in the trash";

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

/// `done` for a change to one card: no such card in the deck (the edit's
/// refusal with `CARD_GONE`) is not found, as no such deck is.
fn card_done<T>(changed: Changed<T>) -> ActionResult<T> {
    match changed {
        Changed::Refused(why) if why == CARD_GONE => Err(ActionError::NotFound(CARD_GONE.into())),
        changed => done(changed, CARD_GONE.into()),
    }
}

fn as_card(card: &CardFile) -> Card {
    card.input().into_card(card.id.clone(), None)
}

fn to_value<T: serde::Serialize>(file: &T) -> ActionResult<Value> {
    serde_json::to_value(file).map_err(|err| ActionError::Internal(sqlx::Error::Decode(err.into())))
}

/// Adds a deck to a study space, with `cards` (none, from the app; they're
/// checked with `checked_cards`), and returns its id.
pub async fn create_deck(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    title: &str,
    description: &str,
    cards: &[CardInput],
) -> ActionResult<Uuid> {
    let (title, description) = (title.trim(), description.trim());
    validate_deck(title, description).map_err(invalid)?;
    let cards = checked_cards(cards)?;
    let deck = DeckFile {
        title: title.to_owned(),
        description: description.to_owned(),
        cards: cards.into_iter().map(new_card).collect(),
    };
    super::space_docs::create(actor, board, space, None, &DECK, to_value(&deck)?).await
}

/// A deck's new title and description.
pub async fn update_deck(
    actor: &Actor<'_>,
    board: Uuid,
    deck: Uuid,
    title: &str,
    description: &str,
) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let (title, description) = (title.trim(), description.trim());
    validate_deck(title, description).map_err(invalid)?;
    let changed = db::study::change_deck(&actor.state.db, board, deck, actor.user, |file| {
        file.title = title.to_owned();
        file.description = description.to_owned();
        Ok(())
    })
    .await?;
    done(changed, deck_gone(actor))
}

/// A deck's new title, its description left as it is.
pub async fn rename_deck(actor: &Actor<'_>, board: Uuid, deck: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_deck(title, "").map_err(invalid)?;
    let changed = db::study::change_deck(&actor.state.db, board, deck, actor.user, |file| {
        file.title = title.to_owned();
        Ok(())
    })
    .await?;
    done(changed, deck_gone(actor))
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
    let source = db::study::deck(db, board, from, actor.user).await?.found(deck_gone(actor))?;
    let changed = db::study::change_deck(db, board, to, actor.user, |file| {
        let mut copied = 0;
        for card in source.cards {
            let input = CardInput::from(&card);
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

/// Adds `cards`, already checked (`checked_cards`, or the app's
/// `parse_bulk`), at the end of the deck, in order, and returns them.
pub async fn add_cards(actor: &Actor<'_>, board: Uuid, deck: Uuid, cards: &[CardInput]) -> ActionResult<Vec<Card>> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let cards: Vec<CardFile> = cards.iter().cloned().map(new_card).collect();
    let added = cards.iter().map(as_card).collect();
    let changed = db::study::change_deck(&actor.state.db, board, deck, actor.user, |file| {
        file.cards.extend(cards);
        Ok(added)
    })
    .await?;
    done(changed, deck_gone(actor))
}

/// Card `card` of `deck`, changed by `edit`, if the deck has it.
async fn change_card(
    actor: &Actor<'_>,
    board: Uuid,
    deck: Uuid,
    card: &str,
    edit: impl FnOnce(&mut CardFile) -> Result<CardInput, String>,
) -> ActionResult<CardInput> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let changed = db::study::change_deck(&actor.state.db, board, deck, actor.user, |file| {
        let found = file.cards.iter_mut().find(|there| there.id == card).ok_or(CARD_GONE)?;
        edit(found)
    })
    .await?;
    card_done(changed)
}

/// A card's new front and back, drawings and all (the app's card editor),
/// and the card as saved.
pub async fn update_card(
    actor: &Actor<'_>,
    board: Uuid,
    deck: Uuid,
    card: &str,
    input: CardInput,
) -> ActionResult<CardInput> {
    let input = input.trimmed();
    input.validate().map_err(invalid)?;
    change_card(actor, board, deck, card, |found| {
        *found = CardFile { id: found.id.clone(), ..new_card(input.clone()) };
        Ok(input)
    })
    .await
}

/// Deletes a card. Everyone's progress on it stays, unread, in case it
/// comes back (`db::study`).
pub async fn delete_card(actor: &Actor<'_>, board: Uuid, deck: Uuid, card: &str) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Delete)).await?;
    let changed = db::study::change_deck(&actor.state.db, board, deck, actor.user, |file| {
        let before = file.cards.len();
        file.cards.retain(|there| there.id != card);
        if file.cards.len() == before { Err(CARD_GONE.to_owned()) } else { Ok(()) }
    })
    .await?;
    card_done(changed)
}

/// Saves a new quiz on the deck, after its others, and returns its id.
pub async fn create_quiz(actor: &Actor<'_>, board: Uuid, deck: Uuid, quiz: QuizInput) -> ActionResult<Uuid> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let quiz = quiz.trimmed();
    quiz.validate().map_err(invalid)?;
    let found = db::space_docs::read(&actor.state.db, board, deck).await?;
    let found = found.filter(|read| read.live && read.kind.name() == DECK.name()).found(deck_gone(actor))?;
    super::space_docs::create(actor, board, found.space, Some(deck), &QUIZ, to_value(&quiz)?).await
}

/// Saves a quiz made from the deck's cards (`models::study::quiz`): up to
/// `length` questions, each a card's front with its back among others'.
/// Made the same for everyone, so no one's progress decides which cards
/// it asks. Returns its id.
pub async fn generate_quiz(actor: &Actor<'_>, board: Uuid, deck: Uuid, length: usize) -> ActionResult<Uuid> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let found = db::study::deck(db, board, deck, actor.user).await?.found(deck_gone(actor))?;
    let mut cards = found.cards;
    for card in &mut cards {
        card.progress = None;
    }
    let length = length.clamp(1, MAX_QUIZ_QUESTIONS);
    let questions = study::quiz(&cards, rand::random(), length).ok_or_else(|| {
        ActionError::BadRequest("a quiz needs at least two cards with different answers on their backs".into())
    })?;
    let taken = db::study::quizzes(db, board, deck, actor.user).await?.len();
    let title = match taken {
        0 => format!("{} quiz", found.title),
        n => format!("{} quiz {}", found.title, n + 1),
    };
    let title: String = title.chars().take(MAX_QUIZ_TITLE).collect();
    create_quiz(actor, board, deck, QuizInput { title, questions }).await
}

/// A quiz's new title and questions, and the quiz as saved.
pub async fn update_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid, input: QuizInput) -> ActionResult<QuizInput> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Edit)).await?;
    let input = input.trimmed();
    input.validate().map_err(invalid)?;
    let changed = db::study::change_quiz(&actor.state.db, board, quiz, actor.user, |file| {
        *file = input.clone();
        Ok(input)
    })
    .await?;
    done(changed, QUIZ_GONE.into())
}

/// A quiz's new title.
pub async fn rename_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_quiz_title(title).map_err(invalid)?;
    let changed = db::study::change_quiz(&actor.state.db, board, quiz, actor.user, |file| {
        file.title = title.to_owned();
        Ok(())
    })
    .await?;
    done(changed, QUIZ_GONE.into())
}

/// Copies a quiz (which the actor may read) to the end of `to`'s quizzes
/// (which they may add to), unless `to` has the same quiz already: the
/// copy's id and true, or that one's and false.
pub async fn copy_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid, to: Uuid) -> ActionResult<(Uuid, bool)> {
    actor.within(board, Holder::Quiz(quiz), Need::Read).await?;
    actor.within(board, Holder::Deck(to), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let gone = actor.say(DECK_GONE.0, "no such quiz or deck, or the deck is in the trash");
    let found = db::study::quiz(db, board, quiz).await?.found(gone)?;
    let input = QuizInput { title: found.title, questions: found.questions };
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

/// Cards trimmed and checked, at most `MAX_BULK` at once; a bad one is
/// named by its place in the list.
pub fn checked_cards(cards: &[CardInput]) -> ActionResult<Vec<CardInput>> {
    if cards.len() > MAX_BULK {
        return Err(ActionError::BadRequest(format!("add at most {MAX_BULK} cards at a time")));
    }
    cards
        .iter()
        .enumerate()
        .map(|(i, card)| {
            let card = card.clone().trimmed();
            card.validate().map_err(|err| ActionError::BadRequest(format!("card {}: {err}", i + 1)))?;
            Ok(card)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_are_trimmed_and_bad_ones_named_by_place() {
        let cards = checked_cards(&[CardInput::text(" front ", " back ")]).unwrap();
        assert_eq!((cards[0].front.as_str(), cards[0].back.as_str()), ("front", "back"));

        let bad = checked_cards(&[CardInput::text("a", "b"), CardInput::text("", "b")]);
        assert!(matches!(bad, Err(ActionError::BadRequest(message)) if message.starts_with("card 2:")));

        let many = vec![CardInput::text("a", "b"); MAX_BULK + 1];
        assert!(matches!(checked_cards(&many), Err(ActionError::BadRequest(message)) if message.contains("at most")));
        assert!(checked_cards(&[]).unwrap().is_empty());
    }
}
