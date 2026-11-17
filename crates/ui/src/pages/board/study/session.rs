//! `/boards/<id>/decks/<deck>/study`: flipping through a deck's cards, one
//! at a time. The front shows; flip it (click it, or Space) to see the
//! back, then say whether you knew it: Again (1) or Got it (2). The left
//! and right arrow keys move between the cards still to go, flipped or
//! not, without answering (`Session::previous`, `next`). Each
//! answer moves the card between your boxes (`api::study::answer_card`);
//! a missed one comes back round a few cards later (`models::study::
//! Session`) until you get it.
//!
//! Plain `/study` goes through what's due for you and what you haven't
//! seen; `?mode=all` through every card.

use chrono::Utc;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, use_board},
    DeckCrumbs, DeckMissing,
    card::CardSide,
    due_in, plural, use_deck,
};
use crate::{
    Route,
    components::{
        EmptyState, ErrorLine,
        icon::{self, Icon},
        item_links::use_deck_links,
    },
    error_text, keyed,
};
use models::study::{Deck, Session};

#[component]
pub fn DeckStudy(id: Uuid, deck: Uuid, mode: String) -> Element {
    let used = use_deck(id, deck);
    let all = mode == "all";
    // Once your progress is in (or can't be had), to know what's due.
    let settled = used.settled();
    match used.deck {
        // Keyed, so switching between due and all starts a new session.
        Some(Ok(found)) if settled => keyed(rsx! {
            Studying { key: "{found.id}-{all}", deck: found, all }
        }),
        None | Some(Ok(_)) => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err) } },
    }
}

#[component]
fn Studying(deck: Deck, all: bool) -> Element {
    // The deck as the session started: changes made meanwhile wait for
    // the next.
    let deck = use_hook(|| deck);
    let ctx = use_board();
    let board = ctx.id();
    let id = deck.id;
    let board_name = ctx.board.read().name.clone();
    let cards = deck.cards.clone();
    use_deck_links(board, id, false, &cards);
    let mut session = use_signal(|| Session::new(&cards, all, Utc::now()));
    let mut flipped = use_signal(|| false);
    let mut shuffled = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    // The cards' ids, in a signal so the handlers below can all hold them.
    let ids = use_signal(|| deck.cards.iter().map(|card| card.id.clone()).collect::<Vec<String>>());

    let current = session.read().current().and_then(|n| cards.get(n).cloned());
    let (total, done) = {
        let session = session.read();
        (session.total(), session.done())
    };
    let percent = if total == 0 { 0 } else { done * 100 / total };
    // More than the one showing still to go, to step between.
    let others = total.saturating_sub(done) > 1;
    let label = if all { "Study all" } else { "Study" };

    let mut answer = move |right: bool| {
        let Some(card) = session.read().current().and_then(|n| ids.read().get(n).cloned()) else {
            return;
        };
        session.write().answer(right);
        flipped.set(false);
        spawn(async move {
            if let Err(err) = api::study::answer_card(board, id, card, right).await {
                error.set(Some(format!("Couldn't save that answer: {}", error_text(&err))));
            }
        });
    };
    // Space and Enter flip the card, when it has the focus; the rest work
    // anywhere in the session, its buttons too.
    let flip_keys = move |event: KeyboardEvent| {
        let key = event.key();
        if key == Key::Character(" ".into()) || key == Key::Named(NamedKey::Enter) {
            event.prevent_default();
            flipped.toggle();
        }
    };
    // To another card still to go, face down.
    let mut step = move |forward: bool| {
        if forward {
            session.write().next();
        } else {
            session.write().previous();
        }
        flipped.set(false);
    };
    let keys = move |event: KeyboardEvent| {
        let key = event.key();
        if key == Key::Named(NamedKey::ArrowRight) || key == Key::Named(NamedKey::ArrowLeft) {
            event.prevent_default();
            step(key == Key::Named(NamedKey::ArrowRight));
        } else if flipped() && key == Key::Character("1".into()) {
            answer(false);
        } else if flipped() && key == Key::Character("2".into()) {
            answer(true);
        }
    };
    let shuffle = move |_| {
        if shuffled() {
            session.write().unshuffle();
        } else {
            session.write().shuffle(Utc::now().timestamp_millis() as u64);
        }
        shuffled.toggle();
        flipped.set(false);
    };

    let body = match current {
        _ if total == 0 => {
            let next = deck.cards.iter().filter_map(|card| card.progress.map(|p| p.due_at)).min();
            rsx! {
                EmptyState { icon: icon::CHECK, title: if deck.cards.is_empty() { "No cards to study" } else { "Nothing due" },
                    action: rsx! {
                        if !deck.cards.is_empty() {
                            Link { class: "button button-primary button-small", to: Route::DeckStudy { id: board, deck: id, mode: "all".into() },
                                "Study them all anyway"
                            }
                        }
                        Link { class: "button button-ghost button-small", to: Route::DeckPage { id: board, deck: id }, "Back to the deck" }
                    },
                    if deck.cards.is_empty() {
                        "This deck has no cards yet."
                    } else if let Some(next) = next {
                        "You're up to date with this deck. The next card comes back {due_in(next)}."
                    } else {
                        "You're up to date with this deck."
                    }
                }
            }
        }
        None => {
            let session = session.read();
            let first_time = session.first_time();
            let misses = session.misses();
            rsx! {
                div { class: "wk-empty st-finished",
                    span { class: "wk-empty-icon", Icon { paths: icon::CHECK, size: 24 } }
                    h2 { "Done!" }
                    p {
                        "You went through {plural(total as i64, \"card\")}, and knew {first_time} the first time. "
                        if misses > 0 {
                            "The ones you missed come back sooner than the rest."
                        } else {
                            "Nicely done."
                        }
                    }
                    div { class: "st-form-actions",
                        Link { class: "button button-primary button-small", to: Route::DeckPage { id: board, deck: id }, "Back to the deck" }
                        if deck.cards.len() >= 2 {
                            Link { class: "button button-ghost button-small", to: Route::DeckQuiz { id: board, deck: id }, "Take the quiz" }
                        }
                    }
                }
            }
        }
        Some(card) => rsx! {
            div { class: "st-session", onkeydown: keys,
                div { class: "st-session-top",
                    span { class: "st-count", "{done} of {total} done" }
                    button {
                        class: if shuffled() { "button button-ghost button-small st-toggle st-toggle-on" } else { "button button-ghost button-small st-toggle" },
                        r#type: "button",
                        "aria-pressed": shuffled(),
                        onclick: shuffle,
                        "Shuffle"
                    }
                }
                div { class: "st-bar", role: "progressbar", "aria-valuemin": 0, "aria-valuemax": total, "aria-valuenow": done,
                    span { class: "st-bar-fill", style: "width: {percent}%;" }
                }
                // A div acting as the button: what's on a card (lists,
                // pictures, links) can't go in a real one.
                div {
                    key: "{card.id}",
                    class: if flipped() { "st-flash st-flash-flipped" } else { "st-flash" },
                    role: "button",
                    tabindex: "0",
                    "aria-label": if flipped() { "Answer shown; click to see the front again" } else { "Click to show the answer" },
                    onclick: move |_| flipped.toggle(),
                    onmounted: move |event| async move {
                        let _ = event.set_focus(true).await;
                    },
                    onkeydown: flip_keys,
                    CardSide { text: card.front.clone(), diagram: card.front_diagram.clone(), class: "st-flash-front", editor: "studied-front" }
                    if flipped() {
                        span { class: "st-flash-rule", "aria-hidden": "true" }
                        CardSide { text: card.back.clone(), diagram: card.back_diagram.clone(), class: "st-flash-back", editor: "studied-back" }
                    } else {
                        span { class: "st-flash-hint", Icon { paths: icon::FLIP, size: 14 } "Click or press Space to flip, ← → for other cards" }
                    }
                }
                div { class: "st-answers",
                    button {
                        class: "button button-ghost st-step",
                        r#type: "button",
                        "aria-label": "Previous card",
                        disabled: !others,
                        onclick: move |_| step(false),
                        Icon { paths: icon::CHEVRON_LEFT, size: 16 }
                    }
                    if flipped() {
                        button { class: "button button-ghost st-again", r#type: "button", onclick: move |_| answer(false),
                            "Again"
                            kbd { "1" }
                        }
                        button { class: "button button-primary st-got", r#type: "button", onclick: move |_| answer(true),
                            "Got it"
                            kbd { "2" }
                        }
                    } else {
                        button { class: "button button-ghost", r#type: "button", onclick: move |_| flipped.set(true), "Show the answer" }
                    }
                    button {
                        class: "button button-ghost st-step",
                        r#type: "button",
                        "aria-label": "Next card",
                        disabled: !others,
                        onclick: move |_| step(true),
                        Icon { paths: icon::CHEVRON_RIGHT, size: 16 }
                    }
                }
            }
        },
    };

    rsx! {
        document::Title { "{label}: {deck.title} · {board_name} · SandHouse" }
        PaneHeader {
            DeckCrumbs { space: deck.space_id, deck: deck.id, title: deck.title.clone(), here: Some(label.to_owned()) }
        }
        div { class: "bw-scroll",
            ErrorLine { error: error(), class: "form-error wk-list-error" }
            {body}
        }
    }
}
