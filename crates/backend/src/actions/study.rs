//! Study spaces' decks, cards and saved quizzes (`api::study`, and MCP's
//! deck and quiz tools: `create_deck`, `add_cards`, `delete_card`,
//! `create_quiz`, …, and the ones in `mcp::tools::docs`).

use uuid::Uuid;

use super::{ActionError, Actor, ActionResult, Found, Need, invalid};
use models::{
    board::Permission,
    study::{
        self, Card, CardInput, MAX_BULK, MAX_INCLUDES, MAX_QUIZ_QUESTIONS, MAX_QUIZ_TITLE, QuizInput, validate_deck, validate_quiz_title,
    },
};
use crate::db::{self, spaces::Holder, study::Included};

/// Adds a deck to a study space, after the others, with `cards` (none, from
/// the app; they're checked with `checked_cards`), and returns its id.
pub async fn create_deck(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    title: &str,
    description: &str,
    cards: &[CardInput],
) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let (title, description) = (title.trim(), description.trim());
    validate_deck(title, description).map_err(invalid)?;
    let cards = checked_cards(cards)?;
    // One transaction: never a deck without the cards it was made with
    // (an assistant would retry, and make a second).
    let mut tx = db.begin().await?;
    let deck = db::study::create_deck(&mut *tx, board, space, actor.user, title, description)
        .await?
        .found(actor.say("no such study space, or it's in the trash", "that study space is gone or in the trash"))?;
    if !cards.is_empty() {
        db::study::add_cards(&mut *tx, board, deck, actor.user, &cards).await?;
    }
    tx.commit().await?;
    Ok(deck)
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
    db::study::update_deck(&actor.state.db, board, deck, title, description)
        .await?
        .found(actor.say("this deck has been moved to the trash or deleted", "no such deck, or it's in the trash"))
}

/// A deck's new title, its description left as it is.
pub async fn rename_deck(actor: &Actor<'_>, board: Uuid, deck: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_deck(title, "").map_err(invalid)?;
    db::study::rename_deck(&actor.state.db, board, deck, title)
        .await?
        .found(actor.say("this deck has been moved to the trash or deleted", "no such deck, or it's in the trash"))
}

/// Copies every card of `from` (which the actor may read) to the end of
/// `to` (which they may add cards to), and returns how many.
pub async fn copy_cards(actor: &Actor<'_>, board: Uuid, from: Uuid, to: Uuid) -> ActionResult<i64> {
    if from == to {
        return Err(ActionError::BadRequest("pick another deck to copy the cards to".into()));
    }
    actor.within(board, Holder::Deck(from), Need::Read).await?;
    actor.within(board, Holder::Deck(to), Need::Write(Permission::Edit)).await?;
    db::study::copy_cards(&actor.state.db, board, from, to, actor.user)
        .await?
        .found(actor.say("that deck has been moved to the trash or deleted", "no such deck, or it's in the trash"))
}

/// Includes `included` (which the actor may see) in `deck` (which they may
/// change): `deck` has its cards, as they are and as they change, besides
/// its own. Including one already there does nothing.
pub async fn include_deck(actor: &Actor<'_>, board: Uuid, deck: Uuid, included: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    actor.within(board, Holder::Deck(included), Need::Read).await?;
    match db::study::include_deck(&actor.state.db, board, deck, included, actor.user).await? {
        Included::Yes => Ok(()),
        Included::Missing => Err(ActionError::NotFound(
            actor.say("one of the decks has been moved to the trash or deleted", "no such deck, or it's in the trash"),
        )),
        Included::Loop if deck == included => Err(ActionError::BadRequest("a deck can't include itself".into())),
        Included::Loop => Err(ActionError::BadRequest(
            "that deck includes this one already, so including it here would go round in a loop".into(),
        )),
        Included::Full => Err(ActionError::BadRequest(format!("a deck can include at most {MAX_INCLUDES} decks"))),
    }
}

/// Stops `deck` including `included`. The cards stay in their own deck.
pub async fn remove_include(actor: &Actor<'_>, board: Uuid, deck: Uuid, included: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    db::study::remove_include(&actor.state.db, board, deck, included)
        .await?
        .found("that deck isn't included here, or this deck is in the trash".into())
}

/// Moves a deck, with its cards, to the trash.
pub async fn trash_deck(actor: &Actor<'_>, board: Uuid, deck: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Delete)).await?;
    db::study::trash_deck(&actor.state.db, board, deck, actor.user)
        .await?
        .found("no such deck, or it's in the trash already".into())
}

/// Takes a deck, with its cards, out of the trash.
pub async fn restore_deck(actor: &Actor<'_>, board: Uuid, deck: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Delete)).await?;
    db::study::restore_deck(&actor.state.db, board, deck).await?.found("no such deck in the trash".into())
}

/// Adds `cards`, already checked (`checked_cards`, or the app's
/// `parse_bulk`), at the end of the deck, in order, and returns them.
pub async fn add_cards(actor: &Actor<'_>, board: Uuid, deck: Uuid, cards: &[CardInput]) -> ActionResult<Vec<Card>> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    db::study::add_cards(&actor.state.db, board, deck, actor.user, cards)
        .await?
        .found(actor.say("this deck has been moved to the trash or deleted", "no such deck, or it's in the trash"))
}

/// A card's new front and back, drawings and all (the app's card editor),
/// and the card as saved.
pub async fn update_card(actor: &Actor<'_>, board: Uuid, card: Uuid, input: CardInput) -> ActionResult<CardInput> {
    actor.within(board, Holder::Card(card), Need::Write(Permission::Edit)).await?;
    let input = input.trimmed();
    input.validate().map_err(invalid)?;
    db::study::update_card(&actor.state.db, board, card, &input).await?.found(CARD_GONE.into())?;
    Ok(input)
}

/// A card's new text, leaving its drawings be (MCP, which only writes
/// text), and the card as saved. Checked as the app checks a card, so a
/// side with a drawing may go without text.
pub async fn update_card_text(actor: &Actor<'_>, board: Uuid, card: Uuid, front: &str, back: &str) -> ActionResult<CardInput> {
    actor.within(board, Holder::Card(card), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let (front_diagram, back_diagram) = db::study::card_drawings(db, board, card).await?.found(CARD_GONE.into())?;
    let input = CardInput { front: front.into(), back: back.into(), front_diagram, back_diagram }.trimmed();
    input.validate().map_err(invalid)?;
    db::study::update_card_text(db, board, card, &input.front, &input.back).await?.found(CARD_GONE.into())?;
    Ok(input)
}

const CARD_GONE: &str = "no such card, or its deck is in the trash";

/// Deletes a card for good, with everyone's progress on it.
pub async fn delete_card(actor: &Actor<'_>, board: Uuid, card: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Card(card), Need::Write(Permission::Delete)).await?;
    db::study::delete_card(&actor.state.db, board, card).await?.found(CARD_GONE.into())
}

const QUIZ_GONE: &str = "no such quiz, or its deck is in the trash";
const DECK_GONE: (&str, &str) =
    ("this deck has been moved to the trash or deleted", "no such deck, or it's in the trash");

/// Saves a new quiz on the deck, after its others, and returns its id.
pub async fn create_quiz(actor: &Actor<'_>, board: Uuid, deck: Uuid, quiz: QuizInput) -> ActionResult<Uuid> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let quiz = quiz.trimmed();
    quiz.validate().map_err(invalid)?;
    db::study::create_quiz(&actor.state.db, board, deck, actor.user, &quiz)
        .await?
        .found(actor.say(DECK_GONE.0, DECK_GONE.1))
}

/// Saves a quiz made from the deck's cards (`models::study::quiz`): up to
/// `length` questions, each a card's front with its back among others'.
/// Made the same for everyone, so no one's progress decides which cards
/// it asks. Returns its id.
pub async fn generate_quiz(actor: &Actor<'_>, board: Uuid, deck: Uuid, length: usize) -> ActionResult<Uuid> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let found = db::study::deck(db, board, deck, actor.user).await?.found(actor.say(DECK_GONE.0, DECK_GONE.1))?;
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
    let db = &actor.state.db;
    let input = input.trimmed();
    // One that includes others needs no questions of its own.
    input.validate_including(db::study::quiz_has_includes(db, quiz).await?).map_err(invalid)?;
    db::study::update_quiz(db, board, quiz, &input).await?.found(QUIZ_GONE.into())?;
    Ok(input)
}

/// Includes `included` (which the actor may see) in `quiz` (which they may
/// change): taking `quiz` asks its questions after its own, as they are
/// and as they change. Including one already there does nothing.
pub async fn include_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid, included: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Edit)).await?;
    actor.within(board, Holder::Quiz(included), Need::Read).await?;
    match db::study::include_quiz(&actor.state.db, board, quiz, included, actor.user).await? {
        Included::Yes => Ok(()),
        Included::Missing => Err(ActionError::NotFound(actor.say(
            "one of the quizzes (or its deck) has been moved to the trash or deleted",
            "no such quiz, or it (or its deck) is in the trash",
        ))),
        Included::Loop if quiz == included => Err(ActionError::BadRequest("a quiz can't include itself".into())),
        Included::Loop => Err(ActionError::BadRequest(
            "that quiz includes this one already, so including it here would go round in a loop".into(),
        )),
        Included::Full => Err(ActionError::BadRequest(format!("a quiz can include at most {MAX_INCLUDES} quizzes"))),
    }
}

/// Stops `quiz` including `included`.
pub async fn remove_quiz_include(actor: &Actor<'_>, board: Uuid, quiz: Uuid, included: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Edit)).await?;
    db::study::remove_quiz_include(&actor.state.db, board, quiz, included)
        .await?
        .found("that quiz isn't included here, or this quiz is in the trash".into())
}

/// A new quiz on `deck` made of others (which the actor may see), asking
/// each one's questions in turn, and its id.
pub async fn combine_quizzes(
    actor: &Actor<'_>,
    board: Uuid,
    deck: Uuid,
    title: &str,
    quizzes: &[Uuid],
) -> ActionResult<Uuid> {
    actor.within(board, Holder::Deck(deck), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_quiz_title(title).map_err(invalid)?;
    let mut picked: Vec<Uuid> = Vec::new();
    for quiz in quizzes {
        if !picked.contains(quiz) {
            picked.push(*quiz);
        }
    }
    if picked.is_empty() {
        return Err(ActionError::BadRequest("pick at least one quiz to combine".into()));
    }
    if picked.len() > MAX_INCLUDES {
        return Err(ActionError::BadRequest(format!("a quiz can include at most {MAX_INCLUDES} quizzes")));
    }
    for quiz in &picked {
        actor.within(board, Holder::Quiz(*quiz), Need::Read).await?;
    }
    db::study::combine_quizzes(&actor.state.db, board, deck, actor.user, title, &picked).await?.found(actor.say(
        "this deck, or one of the quizzes, has been moved to the trash or deleted",
        "no such deck or quiz, or one is in the trash",
    ))
}

/// A quiz's new title.
pub async fn rename_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_quiz_title(title).map_err(invalid)?;
    db::study::rename_quiz(&actor.state.db, board, quiz, title).await?.found(QUIZ_GONE.into())
}

/// Copies a quiz (which the actor may read) to the end of `to`'s quizzes
/// (which they may add to), and returns the copy's id.
pub async fn copy_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid, to: Uuid) -> ActionResult<Uuid> {
    actor.within(board, Holder::Quiz(quiz), Need::Read).await?;
    actor.within(board, Holder::Deck(to), Need::Write(Permission::Edit)).await?;
    db::study::copy_quiz(&actor.state.db, board, quiz, to, actor.user)
        .await?
        .found(actor.say("that deck has been moved to the trash or deleted", "no such quiz or deck, or the deck is in the trash"))
}

/// Moves a quiz to the trash.
pub async fn trash_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Delete)).await?;
    db::study::trash_quiz(&actor.state.db, board, quiz, actor.user)
        .await?
        .found("no such quiz, or it's in the trash already".into())
}

/// Takes a quiz out of the trash.
pub async fn restore_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Delete)).await?;
    db::study::restore_quiz(&actor.state.db, board, quiz).await?.found("no such quiz in the trash".into())
}

/// Deletes a quiz in the trash for good. Scores on it stay in its deck's
/// members' progress.
pub async fn delete_quiz(actor: &Actor<'_>, board: Uuid, quiz: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Quiz(quiz), Need::Write(Permission::Delete)).await?;
    db::study::delete_quiz(&actor.state.db, board, quiz).await?.found("no such quiz in the trash".into())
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
