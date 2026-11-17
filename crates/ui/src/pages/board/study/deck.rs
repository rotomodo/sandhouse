//! `/boards/<id>/decks/<deck>`: one deck. Its title and what it covers,
//! ways to study it, and its cards, to add to (one at a time in a popup
//! the size of the card when studying, `card::CardDialog`, or several
//! pasted at once) and edit. Viewers just read the cards; deleting one, or
//! the deck, takes an editor.
//!
//! The header has the ways in: studying what's due or everything, the
//! deck's quizzes (`quizzes.rs`), and how you and everyone else are getting
//! on (`progress.rs`); and how many cards there are, who made the deck and
//! when it last changed.
//!
//! The cards are a grid of tiles, as many across as there's room for, with
//! adding one as the first tile, so it's in reach however long the deck
//! gets. A search box above them narrows them to those whose text has
//! what's typed.

use chrono::Utc;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, pages_space::when_edited, use_board},
    DeckCrumbs, DeckMissing, box_title,
    card::{CardDialog, CardSide},
    plural, use_deck,
};
use crate::components::download::sentence;
use crate::{
    Route,
    components::{
        ConfirmAction, Dropdown, DropdownAction, DropdownLink, ErrorLine, TrashedBanner, ago, fit_to_text,
        icon::{self, Icon},
        item_links::use_deck_links,
        use_mutation,
    },
    device_docs::use_device_docs,
    keyed,
};
use models::{
    board::Permission,
    space_doc::new_id,
    study::{Card, CardFile, Deck, DeckFile, MAX_BULK, MAX_DECK_DESCRIPTION, MAX_DECK_TITLE, TOP_BOX, parse_bulk},
};

/// The deck's description box, to fit it to its text.
const DESCRIPTION_ID: &str = "st-deck-description";

#[component]
pub fn DeckPage(id: Uuid, deck: Uuid) -> Element {
    match use_deck(id, deck).deck {
        // Keyed, so moving to another deck starts fresh.
        Some(Ok(found)) => keyed(rsx! { DeckView { key: "{found.id}", deck: found } }),
        None => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err) } },
    }
}

#[component]
fn DeckView(deck: Deck) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let id = deck.id;
    let board_name = ctx.board.read().name.clone();
    let trashed = deck.trashed_at.is_some();
    let can_edit = ctx.can_in(deck.space_id, Permission::Edit) && !trashed;
    let can_delete = ctx.can_in(deck.space_id, Permission::Delete);
    let mut title = use_signal(|| deck.title.clone());
    let mut description = use_signal(|| deck.description.clone());
    let mut saved = use_signal(|| (deck.title.clone(), deck.description.clone()));
    // Cards added here this visit, newest first: shown first, by the tile
    // that made them, so they're in view; the deck has them at its end.
    let mut added = use_signal(Vec::<String>::new);
    // Moving to the trash, restoring, deleting; saving shares its error.
    let action = use_mutation();
    let mut confirming = use_signal(|| false);
    // The card popup: `Some(None)` adding one, `Some(Some(card))` changing
    // it.
    let mut dialog = use_signal(|| None::<Option<Card>>);
    // What the search box narrows the cards to.
    let mut search = use_signal(String::new);
    // Links in its cards, as the board sees them.
    use_deck_links(board, id, false, &deck.cards);

    // Its title and description as others change them, unless they're
    // being edited here.
    use_effect(use_reactive!(|deck| {
        let (untouched, theirs_differ) = {
            let saved = saved.peek();
            let untouched = *title.peek() == saved.0 && *description.peek() == saved.1;
            (untouched, saved.0 != deck.title || saved.1 != deck.description)
        };
        if untouched && theirs_differ {
            title.set(deck.title.clone());
            description.set(deck.description.clone());
            saved.set((deck.title.clone(), deck.description.clone()));
        }
    }));

    let now = Utc::now();
    let total = deck.cards.len();
    let due = deck.cards.iter().filter(|card| card.is_due(now)).count();
    let shown: Vec<Card> = {
        let query = search();
        let added = added.read();
        let fresh = added.iter().filter_map(|new| deck.cards.iter().find(|card| card.id == *new));
        let rest = deck.cards.iter().filter(|card| !added.contains(&card.id));
        fresh.chain(rest).filter(|card| card_matches(card, &query)).cloned().collect()
    };
    let searching = !search().trim().is_empty();

    // The title and description save when you leave them, if changed.
    let save = move || {
        let (new_title, new_description) = (title.read().trim().to_owned(), description.read().trim().to_owned());
        let unchanged = {
            let saved = saved.read();
            saved.0 == new_title && saved.1 == new_description
        };
        if unchanged {
            return;
        }
        if new_title.is_empty() {
            title.set(saved.read().0.clone());
            return;
        }
        let written = docs.change::<DeckFile, _>(board, id, |file| {
            file.title.clone_from(&new_title);
            file.description.clone_from(&new_description);
        });
        match written {
            Ok(()) => {
                saved.set((new_title, new_description));
                action.clear();
            }
            Err(err) => action.fail(format!("Couldn't save: {err}")),
        }
    };
    let mut save_title = save;
    let mut save_description = save;
    // The description is as tall as its text.
    use_effect(move || {
        let _ = description.read();
        fit_to_text(DESCRIPTION_ID);
    });

    let trash = move |_| {
        confirming.set(false);
        docs.trash(board, id, true);
    };
    let restore = move |_| docs.trash(board, id, false);
    let delete = move |_| {
        action.run_as("delete it", docs.delete(board, id), move |()| {
            navigator().replace(Route::Trash { id: board });
        });
    };

    rsx! {
        document::Title { "{saved.read().0} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                span { class: "st-head-meta",
                    "{plural(total as i64, \"card\")}"
                    span { class: "st-head-more",
                        " · changed {when_edited(&ago(deck.updated_at))}"
                    }
                }
                if !trashed && total > 0 {
                    if due > 0 {
                        Link { class: "button button-primary button-small", to: Route::DeckStudy { id: board, deck: id, mode: String::new() },
                            Icon { paths: icon::FLIP, size: 14 }
                            "Study {due}"
                        }
                    }
                    Link { class: "button button-ghost button-small", to: Route::DeckStudy { id: board, deck: id, mode: "all".into() },
                        if due > 0 { "Study all" } else { "Study" }
                    }
                }
                // Quizzes, Progress and trash, folded into "⋯" on phones
                // (`st-wide`, `wk-narrow`).
                if !trashed {
                    Link { class: "button button-ghost button-small st-wide", to: Route::DeckQuizzes { id: board, deck: id }, "Quizzes" }
                    Link { class: "button button-ghost button-small st-wide", to: Route::DeckProgress { id: board, deck: id }, "Progress" }
                    Dropdown {
                        id: "deck-more-{id}",
                        class: "wk-icon-button wk-narrow",
                        label: "More",
                        align_end: true,
                        trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
                        DropdownLink { to: Route::DeckQuizzes { id: board, deck: id },
                            Icon { paths: icon::LIST, size: 16 }
                            "Quizzes"
                        }
                        DropdownLink { to: Route::DeckProgress { id: board, deck: id },
                            Icon { paths: icon::FLAG, size: 16 }
                            "Progress"
                        }
                        if can_delete {
                            DropdownAction { danger: true, onclick: move |_| confirming.set(true),
                                Icon { paths: icon::TRASH, size: 16 }
                                "Move to trash"
                            }
                        }
                    }
                }
                if !trashed && can_delete {
                    button {
                        class: "wk-icon-button st-wide",
                        r#type: "button",
                        title: "Move to trash",
                        "aria-label": "Move {saved.read().0} to the trash",
                        onclick: move |_| confirming.set(true),
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            },
            DeckCrumbs { space: deck.space_id, deck: deck.id, title: saved.read().0.clone() }
        }
        div { class: "bw-scroll",
            if trashed {
                TrashedBanner {
                    noun: "deck",
                    when: when_edited(&ago(deck.trashed_at.unwrap_or(now))),
                    can_delete,
                    delete_prompt: "Delete it and its cards for good?",
                    mutation: action,
                    on_restore: restore,
                    on_delete: delete,
                }
            } else if confirming() {
                div { class: "wk-trashed-banner", role: "alert",
                    ConfirmAction {
                        mutation: action,
                        open: confirming,
                        prompt: "Move this deck and its cards to the trash? Everyone's progress goes with it, and comes back if it's put back.",
                        prompt_class: "wk-trashed-text",
                        label: "Move to trash",
                        busy_label: "Moving…",
                        on_confirm: trash,
                    }
                }
            }
            ErrorLine { error: action.error(), class: "form-error wk-list-error" }
            div { class: "st-page st-deck-page",
                input {
                    class: "wk-title st-title",
                    r#type: "text",
                    value: "{title}",
                    placeholder: "Deck title",
                    "aria-label": "Title",
                    maxlength: MAX_DECK_TITLE as i64,
                    readonly: !can_edit,
                    oninput: move |event| title.set(event.value()),
                    onblur: move |_| save_title(),
                    onkeydown: move |event| {
                        if event.key() == Key::Named(NamedKey::Enter) {
                            event.prevent_default();
                            save_title();
                        }
                    },
                }
                if can_edit || !description().is_empty() {
                    textarea {
                        id: DESCRIPTION_ID,
                        class: "st-description",
                        rows: 1,
                        value: "{description}",
                        placeholder: "What this deck covers",
                        "aria-label": "What it covers",
                        maxlength: MAX_DECK_DESCRIPTION as i64,
                        readonly: !can_edit,
                        oninput: move |event| description.set(event.value()),
                        onblur: move |_| save_description(),
                    }
                }
                section { class: "st-section",
                    div { class: "st-cards-head",
                        h2 { "Cards" }
                        if total > 0 {
                            if searching {
                                span { class: "st-hint", role: "status", "{shown.len()} of {total}" }
                            }
                            input {
                                class: "st-field st-card-search",
                                r#type: "search",
                                value: "{search}",
                                placeholder: "Search cards",
                                "aria-label": "Search the cards",
                                oninput: move |event| search.set(event.value()),
                                onkeydown: move |event| {
                                    if event.key() == Key::Named(NamedKey::Escape) {
                                        search.set(String::new());
                                    }
                                },
                            }
                        }
                    }
                    if total == 0 && !can_edit {
                        p { class: "st-hint", "No cards yet." }
                    }
                    if searching && shown.is_empty() {
                        p { class: "st-hint", "No cards have “{search().trim()}” on them." }
                    }
                    div { class: "st-card-grid",
                        // Not while searching: the grid is the cards found.
                        if can_edit && !searching {
                            // New cards go first here, by the tile that made
                            // them, so they're in view; a reload puts them in
                            // the deck's order, at the end.
                            AddCards {
                                deck: id,
                                on_added: move |ids: Vec<String>| drop(added.write().splice(0..0, ids)),
                                on_open: move |_| dialog.set(Some(None)),
                            }
                        }
                        ol { class: "st-cards",
                            for card in shown {
                                CardRow {
                                    key: "{card.id}",
                                    card,
                                    can_edit,
                                    can_delete: can_delete && !trashed,
                                    on_edit: move |card: Card| dialog.set(Some(Some(card))),
                                    deck: id,
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(editing) = dialog() {
            CardDialog {
                key: "{editing.as_ref().map_or(&String::new(), |card| &card.id)}",
                deck: id,
                card: editing.clone(),
                on_added: move |new: String| added.write().insert(0, new),
                on_close: move |_| dialog.set(None),
            }
        }
    }
}

/// One card's tile: its front over its back, which box it's in for you,
/// and, for those who can, editing it (in the card popup) and deleting it.
#[component]
fn CardRow(card: Card, can_edit: bool, can_delete: bool, deck: Uuid, on_edit: EventHandler<Card>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let id = card.id.clone();
    let delete = use_mutation();
    let progress = card.progress;
    let editable = card.clone();

    rsx! {
        li { class: "st-card-row",
            CardSide { text: card.front.clone(), diagram: card.front_diagram.clone(), class: "st-card-front" }
            CardSide { text: card.back.clone(), diagram: card.back_diagram.clone(), class: "st-card-back" }
            span { class: "st-card-tail",
                span { class: "st-pill st-box-{progress.map_or(0, |p| p.box_)}", title: "{progress.map_or(\"Not studied yet\".to_owned(), |p| box_title(p.box_))}",
                    match progress {
                        None => "new".to_owned(),
                        Some(p) if p.box_ >= TOP_BOX => "learned".to_owned(),
                        Some(p) => format!("box {}", p.box_),
                    }
                }
                if can_edit {
                    button {
                        class: "wk-icon-button",
                        r#type: "button",
                        title: "Edit",
                        "aria-label": "Edit this card",
                        onclick: move |_| on_edit.call(editable.clone()),
                        Icon { paths: icon::PENCIL, size: 14 }
                    }
                }
                if can_delete {
                    ConfirmAction {
                        mutation: delete,
                        label: "Delete",
                        cancel: "Keep",
                        trigger_class: "wk-icon-button wk-delete",
                        title: "Delete",
                        aria_label: "Delete this card",
                        on_confirm: move |_| {
                            let gone = docs.change::<DeckFile, _>(board, deck, |file| file.cards.retain(|card| card.id != id));
                            if let Err(err) = gone {
                                delete.fail(sentence(&err));
                            }
                        },
                        Icon { paths: icon::TRASH, size: 14 }
                    }
                }
            }
            ErrorLine { error: delete.error(), class: "form-error st-card-error" }
        }
    }
}

/// Adding cards, the grid's first tile: one, in the card popup (`on_open`),
/// or a pasted list, one card a line (across the whole row, for the room);
/// `on_added` hears the new cards' ids.
#[component]
fn AddCards(deck: Uuid, on_added: EventHandler<Vec<String>>, on_open: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let mut several = use_signal(|| false);
    let mut pasted = use_signal(String::new);
    let adding = use_mutation();

    let add_many = move |event: FormEvent| {
        event.prevent_default();
        let cards: Vec<CardFile> = match parse_bulk(&pasted()) {
            Ok(cards) => cards
                .into_iter()
                .map(|(front, back)| CardFile { id: new_id(), front, back, front_diagram: None, back_diagram: None })
                .collect(),
            Err(err) => return adding.fail(sentence(&err.0)),
        };
        let ids: Vec<String> = cards.iter().rev().map(|card| card.id.clone()).collect();
        match docs.change::<DeckFile, _>(board, deck, |file| file.cards.extend(cards)) {
            Ok(()) => {
                on_added.call(ids);
                pasted.set(String::new());
                several.set(false);
                adding.clear();
            }
            Err(err) => adding.fail(sentence(&err)),
        }
    };
    // A count of what's ready, as you paste.
    let ready = match parse_bulk(&pasted()) {
        Ok(cards) => format!("{} ready to add", plural(cards.len() as i64, "card")),
        Err(_) if pasted().trim().is_empty() => String::new(),
        Err(err) => sentence(&err.0),
    };

    rsx! {
        div { class: if several() { "st-add st-add-wide" } else { "st-add" },
            div { class: "st-add-head",
                h3 { if several() { "Add several cards" } else { "Add a card" } }
                button { class: "st-link-button", r#type: "button",
                    onclick: move |_| {
                        several.toggle();
                        adding.clear();
                    },
                    if several() { "One at a time" } else { "Paste a list" }
                }
            }
            if several() {
                form { class: "st-add-form", onsubmit: add_many,
                    p { class: "st-hint",
                        "One card a line: the front, then a tab, a dash or a colon, then the back. "
                        "A spreadsheet's two columns, copied, work too. Up to {MAX_BULK} at a time."
                    }
                    textarea {
                        class: "st-field st-paste",
                        rows: 6,
                        value: "{pasted}",
                        placeholder: "mitosis - cell division\nosmosis: water moving across a membrane",
                        "aria-label": "Cards, one a line",
                        oninput: move |event| pasted.set(event.value()),
                    }
                    div { class: "st-form-actions",
                        button { class: "button button-primary button-small", r#type: "submit", disabled: pasted().trim().is_empty(),
                            "Add them"
                        }
                        span { class: "st-hint", "{ready}" }
                    }
                }
            } else {
                button { class: "st-add-big", r#type: "button", onclick: move |_| on_open.call(()),
                    Icon { paths: icon::PLUS, size: 20 }
                    span { "New card" }
                    span { class: "st-hint", "Text, pictures, equations and drawings, front and back" }
                }
            }
            ErrorLine { error: adding.error() }
        }
    }
}

/// Whether a card has `query` in its text, front or back, case aside.
/// Everything does when it's blank.
fn card_matches(card: &Card, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || [&card.front, &card.back].iter().any(|side| side.to_lowercase().contains(&query))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_looks_at_both_sides_case_aside() {
        let card = Card {
            id: "c1".into(),
            front: "Mitosis".into(),
            back: "Cell **division**".into(),
            front_diagram: None,
            back_diagram: None,
            progress: None,
        };
        assert!(card_matches(&card, ""));
        assert!(card_matches(&card, "  mito "));
        assert!(card_matches(&card, "DIVISION"));
        assert!(!card_matches(&card, "meiosis"));
    }
}
