//! `/boards/<id>/decks/<deck>`: one deck. Its title and what it covers,
//! ways to study it, how you and everyone else are getting on, and its
//! cards, to add to (one at a time, or several pasted at once) and edit.
//! Viewers just read the cards; deleting one, or the deck, takes an
//! editor.
//!
//! The cards are a grid of tiles, two across where there's room, with
//! adding one as the first tile, so it's in reach however long the deck
//! gets. How many there are, who made the deck and when it last changed sit
//! in the header, by the study buttons.

use chrono::Utc;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, pages_space::when_edited, use_board},
    DeckCrumbs, DeckMissing, capitalized, due_in, learned_percent, load_deck, plural,
};
use crate::{
    api,
    models::{
        board::Permission,
        study::{Card, Deck, MAX_BACK, MAX_BULK, MAX_DECK_DESCRIPTION, MAX_DECK_TITLE, MAX_FRONT, MemberProgress, TOP_BOX, parse_bulk, validate_card},
    },
    ui::{
        Route,
        components::{
            Avatar, ago,
            icon::{self, Icon},
        },
        error_text, keyed,
    },
};

#[component]
pub fn DeckPage(id: Uuid, deck: Uuid) -> Element {
    let mut loaded = use_server_future(use_reactive!(|(id, deck)| load_deck(id, deck)))?;
    match &*loaded.read() {
        // Keyed, so moving to another deck starts fresh.
        Some(Ok(found)) if found.id == deck => keyed(rsx! {
            DeckView { key: "{found.id}", deck: found.clone(), on_reload: move |_| loaded.restart() }
        }),
        None | Some(Ok(_)) => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err.clone()) } },
    }
}

#[component]
fn DeckView(deck: Deck, on_reload: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = deck.id;
    let board_name = ctx.board.read().name.clone();
    let trashed = deck.trashed_at.is_some();
    let can_edit = ctx.can(Permission::Edit) && !trashed;
    let can_delete = ctx.can(Permission::Delete);
    // The cards as they are here, added to and edited without a reload.
    let mut cards = use_signal(|| deck.cards.clone());
    let mut title = use_signal(|| deck.title.clone());
    let mut description = use_signal(|| deck.description.clone());
    let mut saved = use_signal(|| (deck.title.clone(), deck.description.clone()));
    let mut error = use_signal(|| None::<String>);
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);

    let now = Utc::now();
    let (total, due) = {
        let cards = cards.read();
        (cards.len(), cards.iter().filter(|card| card.is_due(now)).count())
    };

    // The title and description save when you leave them, if changed.
    let save = move || {
        let (new_title, new_description) = (title().trim().to_owned(), description().trim().to_owned());
        if (new_title.clone(), new_description.clone()) == saved() {
            return;
        }
        if new_title.is_empty() {
            title.set(saved().0);
            return;
        }
        spawn(async move {
            match api::study::update_deck(board, id, new_title.clone(), new_description.clone()).await {
                Ok(()) => {
                    saved.set((new_title, new_description));
                    error.set(None);
                }
                Err(err) => error.set(Some(format!("Couldn't save: {}", error_text(&err)))),
            }
        });
    };
    let mut save_title = save;
    let mut save_description = save;

    let trash = move |_| {
        busy.set(true);
        spawn(async move {
            match api::study::trash_deck(board, id).await {
                Ok(()) => on_reload.call(()),
                Err(err) => error.set(Some(format!("Couldn't move it to the trash: {}", error_text(&err)))),
            }
            ctx.refresh_nav();
            busy.set(false);
            confirming.set(false);
        });
    };
    let restore = move |_| {
        busy.set(true);
        spawn(async move {
            match api::study::restore_deck(board, id).await {
                Ok(()) => on_reload.call(()),
                Err(err) => error.set(Some(format!("Couldn't put it back: {}", error_text(&err)))),
            }
            ctx.refresh_nav();
            busy.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn(async move {
            match api::study::delete_deck(board, id).await {
                Ok(()) => {
                    navigator().replace(Route::Trash { id: board });
                }
                Err(err) => error.set(Some(format!("Couldn't delete it: {}", error_text(&err)))),
            }
            busy.set(false);
        });
    };

    rsx! {
        document::Title { "{saved().0} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                span { class: "st-head-meta",
                    "{plural(total as i64, \"card\")}"
                    span { class: "st-head-more",
                        if let Some(by) = &deck.created_by { " · made by {by.display_name()}" }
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
                    if total >= 2 {
                        Link { class: "button button-ghost button-small", to: Route::DeckQuiz { id: board, deck: id }, "Quiz" }
                    }
                }
                if !trashed && can_delete {
                    button {
                        class: "wk-icon-button",
                        r#type: "button",
                        title: "Move to trash",
                        "aria-label": "Move {saved().0} to the trash",
                        onclick: move |_| confirming.set(true),
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            },
            DeckCrumbs { deck: Deck { title: saved().0, ..deck.clone() } }
        }
        div { class: "bw-scroll",
            if trashed {
                div { class: "wk-trashed-banner", role: "status",
                    Icon { paths: icon::TRASH, size: 16 }
                    span { class: "wk-trashed-text",
                        "This deck was moved to the trash {when_edited(&ago(deck.trashed_at.unwrap_or(now)))}."
                    }
                    if can_delete {
                        if confirming() {
                            span { class: "wk-confirm", "Delete it and its cards for good?" }
                            button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: delete,
                                if busy() { "Deleting…" } else { "Delete" }
                            }
                            button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Cancel" }
                        } else {
                            button { class: "button button-primary button-small", r#type: "button", disabled: busy(), onclick: restore,
                                Icon { paths: icon::RESTORE, size: 14 }
                                "Restore"
                            }
                            button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(true),
                                "Delete for good"
                            }
                        }
                    }
                }
            } else if confirming() {
                div { class: "wk-trashed-banner", role: "alert",
                    span { class: "wk-trashed-text", "Move this deck and its cards to the trash? Everyone's progress goes with it, and comes back if it's put back." }
                    button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: trash,
                        if busy() { "Moving…" } else { "Move to trash" }
                    }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Cancel" }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error wk-list-error", role: "alert", "{err}" }
            }
            div { class: "st-page",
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
                        if event.key() == Key::Enter {
                            event.prevent_default();
                            save_title();
                        }
                    },
                }
                if can_edit || !description().is_empty() {
                    textarea {
                        class: "st-description",
                        rows: 2,
                        value: "{description}",
                        placeholder: "What this deck covers",
                        "aria-label": "What it covers",
                        maxlength: MAX_DECK_DESCRIPTION as i64,
                        readonly: !can_edit,
                        oninput: move |event| description.set(event.value()),
                        onblur: move |_| save_description(),
                    }
                }
                if total > 0 {
                    YourProgress { cards: cards(), deck: id, can_reset: !trashed, on_reset: move |_| on_reload.call(()) }
                }
                if !deck.members.is_empty() {
                    section { class: "st-section",
                        h2 { "How everyone's doing" }
                        ul { class: "st-members",
                            for member in deck.members.clone() {
                                MemberRow { key: "{member.user.id}", member, total }
                            }
                        }
                    }
                }

                section { class: "st-section",
                    h2 { "Cards" }
                    if total == 0 && !can_edit {
                        p { class: "st-hint", "No cards yet." }
                    }
                    div { class: "st-card-grid",
                        if can_edit {
                            // New cards go first here, by the tile that made
                            // them, so they're in view; a reload puts them in
                            // the deck's order, at the end.
                            AddCards { deck: id, on_added: move |added: Vec<Card>| drop(cards.write().splice(0..0, added)) }
                        }
                        ol { class: "st-cards",
                            for card in cards() {
                                CardRow {
                                    key: "{card.id}",
                                    card,
                                    can_edit,
                                    can_delete: can_delete && !trashed,
                                    on_change: move |changed: Card| {
                                        if let Some(card) = cards.write().iter_mut().find(|card| card.id == changed.id) {
                                            *card = changed;
                                        }
                                    },
                                    on_delete: move |gone: Uuid| cards.write().retain(|card| card.id != gone),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// How you're getting on: how many cards you've seen and learned, how
/// many sit in each box, and starting over.
#[component]
fn YourProgress(cards: Vec<Card>, deck: Uuid, can_reset: bool, on_reset: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let total = cards.len() as i64;
    let seen = cards.iter().filter(|card| card.progress.is_some()).count() as i64;
    let learned = cards.iter().filter(|card| card.progress.is_some_and(|p| p.box_ >= TOP_BOX)).count() as i64;
    let boxes: Vec<(i16, usize)> = (1..=TOP_BOX)
        .map(|box_| (box_, cards.iter().filter(|card| card.progress.is_some_and(|p| p.box_ == box_)).count()))
        .collect();
    let unseen = (total - seen) as usize;
    let next_due = cards.iter().filter_map(|card| card.progress.map(|p| p.due_at)).filter(|at| *at > Utc::now()).min();
    let due_now = cards.iter().filter(|card| card.is_due(Utc::now())).count();
    let percent = learned_percent(learned, total);

    let reset = move |_| {
        busy.set(true);
        spawn(async move {
            match api::study::reset_progress(board, deck).await {
                Ok(()) => on_reset.call(()),
                Err(err) => error.set(Some(format!("Couldn't start over: {}", error_text(&err)))),
            }
            busy.set(false);
            confirming.set(false);
        });
    };

    rsx! {
        section { class: "st-section st-you",
            h2 { "Your progress" }
            p { class: "st-you-line",
                if seen == 0 {
                    "You haven't studied this deck yet."
                } else {
                    "Seen {seen} of {total} · learned {learned}"
                    if due_now > 0 {
                        " · "
                        span { class: "st-due", "{due_now} to study now" }
                    } else if let Some(at) = next_due {
                        " · next due {due_in(at)}"
                    }
                }
            }
            div { class: "st-bar", title: "{learned} of {total} learned ({percent}%)",
                span { class: "st-bar-fill", style: "width: {percent}%;" }
            }
            if seen > 0 {
                div { class: "st-boxes", "aria-label": "Cards in each box",
                    span { class: "st-box st-box-new", title: "Not studied yet",
                        strong { "{unseen}" }
                        span { "new" }
                    }
                    for (box_, count) in boxes {
                        span { key: "{box_}", class: "st-box st-box-{box_}", title: "{box_title(box_)}",
                            strong { "{count}" }
                            span { if box_ == TOP_BOX { "learned" } else { "box {box_}" } }
                        }
                    }
                }
                if can_reset {
                    div { class: "st-you-actions",
                        if confirming() {
                            span { class: "wk-confirm", "Forget your progress on every card here?" }
                            button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: reset,
                                "Start over"
                            }
                            button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Cancel" }
                        } else {
                            button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(true),
                                Icon { paths: icon::RESTORE, size: 14 }
                                "Start over"
                            }
                        }
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
        }
    }
}

/// One member who's studied the deck: how far they've got.
#[component]
fn MemberRow(member: MemberProgress, total: usize) -> Element {
    let name = member.user.display_name().to_owned();
    let percent = learned_percent(member.learned, total as i64);
    rsx! {
        li { class: "st-member",
            Link { class: "st-member-who", to: Route::Profile { handle: member.user.handle() },
                Avatar { user_id: member.user.id, url: member.user.avatar_url.clone(), size: 28 }
                span { class: "st-member-name", "{name}" }
            }
            span { class: "st-member-stats",
                "learned {member.learned} of {total}"
                if let Some((right, out_of)) = member.last_quiz { " · quiz {right}/{out_of}" }
                if let Some(at) = member.last_studied { " · {when_edited(&ago(at))}" }
            }
            span { class: "st-bar st-bar-small", title: "{percent}% learned",
                span { class: "st-bar-fill", style: "width: {percent}%;" }
            }
        }
    }
}

/// One card's tile: its front over its back, which box it's in for you,
/// and, for those who can, editing it in place and deleting it.
#[component]
fn CardRow(card: Card, can_edit: bool, can_delete: bool, on_change: EventHandler<Card>, on_delete: EventHandler<Uuid>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = card.id;
    let mut editing = use_signal(|| false);
    let mut front = use_signal(|| card.front.clone());
    let mut back = use_signal(|| card.back.clone());
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let progress = card.progress;
    let original = card.clone();

    let save = move |event: FormEvent| {
        event.prevent_default();
        let (new_front, new_back) = (front().trim().to_owned(), back().trim().to_owned());
        if let Err(err) = validate_card(&new_front, &new_back) {
            error.set(Some(capitalized(&err)));
            return;
        }
        let card = Card { front: new_front.clone(), back: new_back.clone(), ..original.clone() };
        busy.set(true);
        spawn(async move {
            match api::study::update_card(board, id, new_front, new_back).await {
                Ok(()) => {
                    on_change.call(card);
                    editing.set(false);
                    error.set(None);
                }
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
            busy.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn(async move {
            match api::study::delete_card(board, id).await {
                Ok(()) => on_delete.call(id),
                Err(err) => {
                    error.set(Some(capitalized(&error_text(&err))));
                    busy.set(false);
                }
            }
        });
    };
    let cancel_card = card.clone();

    rsx! {
        li { class: "st-card-row",
            if editing() {
                form { class: "st-card-edit", onsubmit: save,
                    textarea {
                        class: "st-field",
                        rows: 2,
                        value: "{front}",
                        "aria-label": "Front",
                        maxlength: MAX_FRONT as i64,
                        autofocus: true,
                        oninput: move |event| front.set(event.value()),
                    }
                    textarea {
                        class: "st-field",
                        rows: 2,
                        value: "{back}",
                        "aria-label": "Back",
                        maxlength: MAX_BACK as i64,
                        oninput: move |event| back.set(event.value()),
                    }
                    div { class: "st-form-actions",
                        button { class: "button button-primary button-small", r#type: "submit", disabled: busy(), "Save" }
                        button { class: "button button-ghost button-small", r#type: "button",
                            onclick: move |_| {
                                front.set(cancel_card.front.clone());
                                back.set(cancel_card.back.clone());
                                editing.set(false);
                                error.set(None);
                            },
                            "Cancel"
                        }
                    }
                }
            } else {
                div { class: "st-card-front", "{card.front}" }
                div { class: "st-card-back", "{card.back}" }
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
                            onclick: move |_| editing.set(true),
                            Icon { paths: icon::PENCIL, size: 14 }
                        }
                    }
                    if can_delete {
                        if confirming() {
                            button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: delete, "Delete" }
                            button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Keep" }
                        } else {
                            button {
                                class: "wk-icon-button wk-delete",
                                r#type: "button",
                                title: "Delete",
                                "aria-label": "Delete this card",
                                onclick: move |_| confirming.set(true),
                                Icon { paths: icon::TRASH, size: 14 }
                            }
                        }
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error st-card-error", role: "alert", "{err}" }
            }
        }
    }
}

/// Adding cards, the grid's first tile: one, with a front and back, or a
/// pasted list, one card a line (across the whole row, for the room).
#[component]
fn AddCards(deck: Uuid, on_added: EventHandler<Vec<Card>>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut several = use_signal(|| false);
    let mut front = use_signal(String::new);
    let mut back = use_signal(String::new);
    let mut pasted = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let add_one = move |event: FormEvent| {
        event.prevent_default();
        let (new_front, new_back) = (front().trim().to_owned(), back().trim().to_owned());
        if let Err(err) = validate_card(&new_front, &new_back) {
            error.set(Some(capitalized(&err)));
            return;
        }
        busy.set(true);
        spawn(async move {
            match api::study::add_card(board, deck, new_front, new_back).await {
                Ok(card) => {
                    on_added.call(vec![card]);
                    front.set(String::new());
                    back.set(String::new());
                    error.set(None);
                    // Back to the front, for the next one.
                    let _ = document::eval("document.getElementById('st-add-front')?.focus()").await;
                }
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
            busy.set(false);
        });
    };
    let add_many = move |event: FormEvent| {
        event.prevent_default();
        if let Err(err) = parse_bulk(&pasted()) {
            error.set(Some(capitalized(&err)));
            return;
        }
        busy.set(true);
        spawn(async move {
            match api::study::add_cards(board, deck, pasted()).await {
                Ok(cards) => {
                    on_added.call(cards);
                    pasted.set(String::new());
                    error.set(None);
                    several.set(false);
                }
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
            busy.set(false);
        });
    };
    // A count of what's ready, as you paste.
    let ready = match parse_bulk(&pasted()) {
        Ok(cards) => format!("{} ready to add", plural(cards.len() as i64, "card")),
        Err(_) if pasted().trim().is_empty() => String::new(),
        Err(err) => capitalized(&err),
    };

    rsx! {
        div { class: if several() { "st-add st-add-wide" } else { "st-add" },
            div { class: "st-add-head",
                h3 { if several() { "Add several cards" } else { "Add a card" } }
                button { class: "st-link-button", r#type: "button",
                    onclick: move |_| {
                        several.toggle();
                        error.set(None);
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
                        button { class: "button button-primary button-small", r#type: "submit", disabled: busy() || pasted().trim().is_empty(),
                            if busy() { "Adding…" } else { "Add them" }
                        }
                        span { class: "st-hint", "{ready}" }
                    }
                }
            } else {
                form { class: "st-add-form", onsubmit: add_one,
                    textarea {
                        id: "st-add-front",
                        class: "st-field",
                        rows: 2,
                        value: "{front}",
                        placeholder: "Front: a question or term",
                        "aria-label": "Front",
                        maxlength: MAX_FRONT as i64,
                        oninput: move |event| front.set(event.value()),
                    }
                    textarea {
                        class: "st-field",
                        rows: 2,
                        value: "{back}",
                        placeholder: "Back: the answer",
                        "aria-label": "Back",
                        maxlength: MAX_BACK as i64,
                        oninput: move |event| back.set(event.value()),
                    }
                    div { class: "st-form-actions",
                        button { class: "button button-primary button-small", r#type: "submit", disabled: busy(),
                            Icon { paths: icon::PLUS, size: 14 }
                            "Add card"
                        }
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
        }
    }
}

/// What a box means, for its tooltip.
fn box_title(box_: i16) -> String {
    let days = crate::models::study::interval(box_).num_days();
    if box_ >= TOP_BOX {
        format!("Learned: comes back every {days} days")
    } else {
        format!("Box {box_}: comes back after {}", plural(days, "day"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_say_how_long_they_wait() {
        assert_eq!(box_title(1), "Box 1: comes back after 1 day");
        assert_eq!(box_title(3), "Box 3: comes back after 7 days");
        assert_eq!(box_title(TOP_BOX), "Learned: comes back every 35 days");
        assert_eq!(due_in(Utc::now() + chrono::Duration::hours(50)), "in 2 days");
        assert_eq!(due_in(Utc::now() + chrono::Duration::minutes(90)), "in 1 hour");
    }
}
