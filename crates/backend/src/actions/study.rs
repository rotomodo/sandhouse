//! Study spaces' decks and cards (`api::study`, and MCP's deck tools:
//! `create_deck`, `add_cards`, `delete_card`, and the ones in
//! `mcp::tools::docs`).

use uuid::Uuid;

use super::{ActionError, Actor, ActionResult, Found, Need, invalid};
use models::{
    board::Permission,
    study::{Card, CardInput, MAX_BULK, validate_deck},
};
use crate::db::{self, spaces::Holder};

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
    let deck = db::study::create_deck(db, board, space, actor.user, title, description)
        .await?
        .found(actor.say("no such study space, or it's in the trash", "that study space is gone or in the trash"))?;
    if !cards.is_empty() {
        db::study::add_cards(db, board, deck, actor.user, &cards).await?;
    }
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

/// Deletes a card for good, with everyone's progress on it.
pub async fn delete_card(actor: &Actor<'_>, board: Uuid, card: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Card(card), Need::Write(Permission::Delete)).await?;
    db::study::delete_card(&actor.state.db, board, card).await?.found("no such card, or its deck is in the trash".into())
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
