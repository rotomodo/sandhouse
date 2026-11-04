//! `/boards/<id>/decks/<deck>`: one deck. Its title and what it covers,
//! ways to study it, how you and everyone else are getting on, and its
//! cards, to add to (one at a time in a popup the size of the card when
//! studying, `card::CardDialog`, or several pasted at once) and edit.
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
    super::{PaneHeader, pages_space::when_edited, refresh::use_refreshed, use_board},
    DeckCrumbs, DeckMissing, capitalized, due_in, learned_percent, load_deck, plural,
    card::{CardDialog, CardSide},
};
use models::{
    board::Permission,
    study::{Card, Deck, MAX_BULK, MAX_DECK_DESCRIPTION, MAX_DECK_TITLE, MemberProgress, TOP_BOX, parse_bulk},
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cache, use_cached},
    components::{
        Avatar, ConfirmAction, ErrorLine, TrashedBanner, ago,
        icon::{self, Icon},
        item_links::use_deck_links,
        use_mutation,
    },
    error_text, keyed,
};

#[component]
pub fn DeckPage(id: Uuid, deck: Uuid) -> Element {
    // Seen before: shown at once, from the cache, and fetched again in the
    // background (`use_refreshed`), which `DeckView` takes in.
    let loaded = use_cached((id, deck), |(_, deck)| CacheKey::Deck(*deck), |_| true, |(id, deck)| load_deck(id, deck))?;
    let shown = use_refreshed(&loaded, (id, deck), |(gone, _)| *gone, |(id, deck)| load_deck(id, deck));
    let refresh = shown.refresh;
    match &shown.result {
        // Keyed, so moving to another deck starts fresh.
        Some(Ok(found)) if found.id == deck => keyed(rsx! {
            DeckView { key: "{found.id}", deck: found.clone(), on_reload: move |_| refresh.restart() }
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
    let can_edit = ctx.can_in(deck.space_id, Permission::Edit) && !trashed;
    let can_delete = ctx.can_in(deck.space_id, Permission::Delete);
    // The cards as they are here, added to and edited without a reload.
    let mut cards = use_signal(|| deck.cards.clone());
    let mut title = use_signal(|| deck.title.clone());
    let mut description = use_signal(|| deck.description.clone());
    let mut saved = use_signal(|| (deck.title.clone(), deck.description.clone()));
    // Moving to the trash, restoring, deleting; saving shares its error.
    let action = use_mutation();
    let mut confirming = use_signal(|| false);
    // The card popup: `Some(None)` adding one, `Some(Some(card))` changing
    // it.
    let mut dialog = use_signal(|| None::<Option<Card>>);
    // Links in its cards, as the board sees them.
    use_deck_links(board, id, false, &cards.read());

    // A fresher copy (fetched again after showing the cache's): its cards,
    // and its title and description unless they're being edited here.
    use_effect(use_reactive!(|deck| {
        if *cards.peek() != deck.cards {
            cards.set(deck.cards.clone());
        }
        let untouched = (title.peek().clone(), description.peek().clone()) == *saved.peek();
        let theirs = (deck.title.clone(), deck.description.clone());
        if untouched && *saved.peek() != theirs {
            title.set(theirs.0.clone());
            description.set(theirs.1.clone());
            saved.set(theirs);
        }
    }));
    // What's shown is what's kept, so coming back shows the latest.
    let cache = use_cache();
    use_effect(move || {
        let kept_cards = cards();
        let (kept_title, kept_description) = saved();
        cache.update::<Deck>(&CacheKey::Deck(id), |kept| {
            kept.cards = kept_cards;
            kept.title = kept_title;
            kept.description = kept_description;
        });
    });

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
                    action.clear();
                }
                Err(err) => action.fail(format!("Couldn't save: {}", error_text(&err))),
            }
        });
    };
    let mut save_title = save;
    let mut save_description = save;

    // Trashing or restoring changes the side panel either way.
    let reload = move |()| {
        on_reload.call(());
        ctx.refresh_nav();
    };
    let failed = move |what: &'static str| {
        move |err: HttpError| {
            ctx.refresh_nav();
            Some(format!("Couldn't {what}: {}", error_text(&err)))
        }
    };
    let trash = move |_| action.run_with(api::study::trash_deck(board, id), reload, failed("move it to the trash"));
    let restore = move |_| action.run_with(api::study::restore_deck(board, id), reload, failed("put it back"));
    let delete = move |_| {
        action.run_as("delete it", api::study::delete_deck(board, id), move |()| {
            navigator().replace(Route::Trash { id: board });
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
                            AddCards {
                                deck: id,
                                on_added: move |added: Vec<Card>| drop(cards.write().splice(0..0, added)),
                                on_open: move |_| dialog.set(Some(None)),
                            }
                        }
                        ol { class: "st-cards",
                            for card in cards() {
                                CardRow {
                                    key: "{card.id}",
                                    card,
                                    can_edit,
                                    can_delete: can_delete && !trashed,
                                    on_edit: move |card: Card| dialog.set(Some(Some(card))),
                                    on_delete: move |gone: Uuid| cards.write().retain(|card| card.id != gone),
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(editing) = dialog() {
            CardDialog {
                key: "{editing.as_ref().map_or(Uuid::nil(), |card| card.id)}",
                deck: id,
                card: editing.clone(),
                on_saved: move |saved: Card| {
                    let mut list = cards.write();
                    match list.iter_mut().find(|card| card.id == saved.id) {
                        Some(card) => *card = saved,
                        // New cards go first, by the tile that made them.
                        None => list.insert(0, saved),
                    }
                },
                on_close: move |_| dialog.set(None),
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
    let reset = use_mutation();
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
                        ConfirmAction {
                            mutation: reset,
                            prompt: "Forget your progress on every card here?",
                            label: "Start over",
                            on_confirm: move |_| reset.run_as("start over", api::study::reset_progress(board, deck), move |()| on_reset.call(())),
                            Icon { paths: icon::RESTORE, size: 14 }
                            "Start over"
                        }
                    }
                }
            }
            ErrorLine { error: reset.error() }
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
/// and, for those who can, editing it (in the card popup) and deleting it.
#[component]
fn CardRow(card: Card, can_edit: bool, can_delete: bool, on_edit: EventHandler<Card>, on_delete: EventHandler<Uuid>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = card.id;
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
                            delete.run_with(api::study::delete_card(board, id), move |()| on_delete.call(id), |err| {
                                Some(capitalized(&error_text(&err)))
                            });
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
/// or a pasted list, one card a line (across the whole row, for the room).
#[component]
fn AddCards(deck: Uuid, on_added: EventHandler<Vec<Card>>, on_open: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut several = use_signal(|| false);
    let mut pasted = use_signal(String::new);
    let adding = use_mutation();

    let add_many = move |event: FormEvent| {
        event.prevent_default();
        if let Err(err) = parse_bulk(&pasted()) {
            adding.fail(capitalized(&err));
            return;
        }
        adding.run_with(
            api::study::add_cards(board, deck, pasted()),
            move |cards| {
                on_added.call(cards);
                pasted.set(String::new());
                several.set(false);
            },
            |err| Some(capitalized(&error_text(&err))),
        );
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
                        button { class: "button button-primary button-small", r#type: "submit", disabled: adding.busy() || pasted().trim().is_empty(),
                            if adding.busy() { "Adding…" } else { "Add them" }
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

/// What a box means, for its tooltip.
fn box_title(box_: i16) -> String {
    let days = models::study::interval(box_).num_days();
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
