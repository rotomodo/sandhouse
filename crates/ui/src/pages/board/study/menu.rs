//! The ⋯ on a deck's card (the space's page) and on a quiz's row (a deck's
//! Quizzes page), also opened by right-clicking them: rename, copy to
//! another deck, move to the trash. Copying picks the deck in
//! `CopyDialog`, one per page, opened as a popover; its list of decks
//! (`DeckList`) is also what picks a deck to include in another, as
//! `QuizList` picks quizzes to include or combine.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{super::use_board, capitalized, plural};
use crate::{
    components::{
        Dropdown, DropdownAction, DropdownSeparator, ErrorLine, Mutation,
        icon::{self, Icon},
        open_menu,
        popover::{self, PopoverDialog},
        use_mutation,
    },
    error_text,
};
use models::{
    board::Permission,
    study::{DeckChoice, QuizChoice},
};

/// The copy dialog's popover id: one per page.
const COPY_DIALOG: &str = "st-copy-dialog";

/// A deck or a saved quiz (and its deck), as its ⋯ acts on it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Thing {
    Deck(Uuid),
    Quiz { id: Uuid, deck: Uuid },
}

impl Thing {
    fn menu_id(self) -> String {
        match self {
            Thing::Deck(id) => format!("st-deck-menu-{id}"),
            Thing::Quiz { id, .. } => format!("st-quiz-menu-{id}"),
        }
    }

    /// The deck it is or is on: not one to copy it to.
    fn deck(self) -> Uuid {
        match self {
            Thing::Deck(id) | Thing::Quiz { deck: id, .. } => id,
        }
    }
}

/// Opens `thing`'s ⋯, for a right-click anywhere on its card or row.
pub(super) fn open_study_menu(thing: Thing) {
    open_menu(&thing.menu_id());
}

/// What's being copied, and what it's called, for the copy dialog.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Copying {
    pub thing: Thing,
    pub title: String,
}

/// Opens the copy dialog for `thing`.
pub(super) fn start_copy(mut copying: Signal<Option<Copying>>, thing: Thing, title: String) {
    copying.set(Some(Copying { thing, title }));
    popover::show(COPY_DIALOG);
}

/// A deck's or quiz's ⋯. Renaming is up to where it is (`on_rename`, then
/// `TitleField`), as is copying (`on_copy`, then `start_copy`) and what
/// follows trashing it (`on_trashed`). Calls run on `menu`, and fail into
/// its error.
#[component]
pub(super) fn StudyMenu(
    thing: Thing,
    space: Uuid,
    title: String,
    menu: Mutation,
    on_rename: EventHandler<()>,
    on_copy: EventHandler<()>,
    on_trashed: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let can_edit = ctx.can_in(space, Permission::Edit);
    let can_delete = ctx.can_in(space, Permission::Delete);
    if !can_edit && !can_delete {
        return rsx! {};
    }
    let on_trash = move |_| match thing {
        Thing::Deck(deck) => menu.run_as("move it to the trash", api::study::trash_deck(board, deck), move |()| {
            // The side panel counts a space's decks.
            ctx.refresh_nav();
            on_trashed.call(());
        }),
        Thing::Quiz { id, .. } => {
            menu.run_as("move it to the trash", api::study::trash_quiz(board, id), move |()| on_trashed.call(()))
        }
    };
    rsx! {
        Dropdown {
            id: thing.menu_id(),
            class: "page-action",
            label: format!("Rename, copy and more: {title}"),
            align_end: true,
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            if can_edit {
                DropdownAction { onclick: move |_| on_rename.call(()),
                    Icon { paths: icon::PENCIL, size: 16 }
                    span { class: "dropdown-item-text", "Rename" }
                }
            }
            // Anyone who can see it can copy it, to a deck they can change.
            DropdownAction { onclick: move |_| on_copy.call(()),
                Icon { paths: icon::COPY, size: 16 }
                span { class: "dropdown-item-text", "Copy to another deck" }
            }
            if can_delete {
                DropdownSeparator {}
                DropdownAction { danger: true, onclick: on_trash,
                    Icon { paths: icon::TRASH, size: 16 }
                    span { class: "dropdown-item-text", "Move to trash" }
                }
            }
        }
    }
}

/// Picking the deck to copy `copying` to: the board's other decks you can
/// add to, by space, found by typing part of a title. A deck's cards are
/// added to the end of the one picked; a quiz is copied onto it. Says what
/// it did through `on_copied`.
#[component]
pub(super) fn CopyDialog(copying: Signal<Option<Copying>>, on_copied: EventHandler<String>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let copy = use_mutation();
    let Some(Copying { thing, title }) = copying() else {
        return rsx! { PopoverDialog { id: COPY_DIALOG, class: "space-dialog st-copy-dialog", title: "Copy to another deck" } };
    };
    let heading = match thing {
        Thing::Deck(_) => format!("Copy the cards of “{title}” to…"),
        Thing::Quiz { .. } => format!("Copy “{title}” to…"),
    };

    let pick = move |to: DeckChoice| {
        let target = to.title.clone();
        match thing {
            Thing::Deck(from) => copy.run_as("copy them", api::study::copy_cards(board, from, to.id), move |copied| {
                popover::hide(COPY_DIALOG);
                on_copied.call(format!("Copied {} to “{target}”.", plural(copied, "card")));
            }),
            Thing::Quiz { id, .. } => copy.run_as("copy it", api::study::copy_quiz(board, id, to.id), move |_| {
                popover::hide(COPY_DIALOG);
                on_copied.call(format!("Copied the quiz to “{target}”."));
            }),
        }
    };

    rsx! {
        PopoverDialog { id: COPY_DIALOG, class: "space-dialog st-copy-dialog", title: heading,
            if matches!(thing, Thing::Deck(_)) {
                p { class: "st-hint", "Its cards are added to the end of the deck you pick, as copies: changing one won't change the other." }
            }
            DeckList { leave_out: vec![thing.deck()], editable: true, busy: copy.busy(), on_pick: pick }
            ErrorLine { error: copy.error().map(|err| capitalized(&err)) }
        }
    }
}

/// The board's decks you can see, to pick one: but those in `leave_out`,
/// and, if `editable`, those you can't add to. Typing narrows them by
/// their title or their space's.
#[component]
pub(super) fn DeckList(leave_out: Vec<Uuid>, editable: bool, busy: bool, on_pick: EventHandler<DeckChoice>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let choices = use_resource(move || async move { api::study::deck_choices(board).await });
    let mut filter = use_signal(String::new);
    let query = filter.read().trim().to_lowercase();
    rsx! {
        input {
            class: "input st-copy-filter",
            r#type: "search",
            value: "{filter}",
            placeholder: "Find a deck",
            "aria-label": "Find a deck",
            oninput: move |event| filter.set(event.value()),
        }
        ul { class: "st-copy-list",
            match &*choices.read() {
                None => rsx! { li { class: "st-copy-quiet", "Loading…" } },
                Some(Err(err)) => rsx! { li { class: "st-copy-quiet", "Couldn't load the decks: {error_text(err)}" } },
                Some(Ok(all)) => {
                    let found: Vec<DeckChoice> = all
                        .iter()
                        .filter(|deck| !leave_out.contains(&deck.id))
                        .filter(|deck| !editable || ctx.can_in(deck.space_id, Permission::Edit))
                        .filter(|deck| {
                            query.is_empty()
                                || deck.title.to_lowercase().contains(&query)
                                || deck.space_title.to_lowercase().contains(&query)
                        })
                        .cloned()
                        .collect();
                    if found.is_empty() {
                        rsx! { li { class: "st-copy-quiet", if editable { "No other decks you can add to." } else { "No other decks." } } }
                    } else {
                        rsx! {
                            for deck in found {
                                li { key: "{deck.id}",
                                    button {
                                        class: "st-copy-choice",
                                        r#type: "button",
                                        disabled: busy,
                                        onclick: {
                                            let deck = deck.clone();
                                            move |_| on_pick.call(deck.clone())
                                        },
                                        Icon { paths: icon::DECK, size: 14 }
                                        span { class: "st-copy-title", "{deck.title}" }
                                        span { class: "st-copy-space", "{deck.space_title}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The board's saved quizzes you can see, to pick from: but those in
/// `leave_out`. Those `picked` are ticked (picking several, each click
/// turning one on or off, as `on_pick` decides). Typing narrows them by
/// their title or their deck's.
#[component]
pub(super) fn QuizList(
    leave_out: Vec<Uuid>,
    #[props(default)] picked: Vec<Uuid>,
    busy: bool,
    on_pick: EventHandler<QuizChoice>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let choices = use_resource(move || async move { api::study::quiz_choices(board).await });
    let mut filter = use_signal(String::new);
    let query = filter.read().trim().to_lowercase();
    rsx! {
        input {
            class: "input st-copy-filter",
            r#type: "search",
            value: "{filter}",
            placeholder: "Find a quiz",
            "aria-label": "Find a quiz",
            oninput: move |event| filter.set(event.value()),
        }
        ul { class: "st-copy-list",
            match &*choices.read() {
                None => rsx! { li { class: "st-copy-quiet", "Loading…" } },
                Some(Err(err)) => rsx! { li { class: "st-copy-quiet", "Couldn't load the quizzes: {error_text(err)}" } },
                Some(Ok(all)) => {
                    let found: Vec<QuizChoice> = all
                        .iter()
                        .filter(|quiz| !leave_out.contains(&quiz.id))
                        .filter(|quiz| {
                            query.is_empty()
                                || quiz.title.to_lowercase().contains(&query)
                                || quiz.deck_title.to_lowercase().contains(&query)
                        })
                        .cloned()
                        .collect();
                    if found.is_empty() {
                        rsx! { li { class: "st-copy-quiet", "No other quizzes yet." } }
                    } else {
                        rsx! {
                            for quiz in found {
                                li { key: "{quiz.id}",
                                    button {
                                        class: if picked.contains(&quiz.id) { "st-copy-choice st-copy-picked" } else { "st-copy-choice" },
                                        r#type: "button",
                                        disabled: busy,
                                        "aria-pressed": if picked.is_empty() { None } else { Some(picked.contains(&quiz.id).to_string()) },
                                        onclick: {
                                            let quiz = quiz.clone();
                                            move |_| on_pick.call(quiz.clone())
                                        },
                                        Icon { paths: if picked.contains(&quiz.id) { icon::CHECK } else { icon::LIST }, size: 14 }
                                        span { class: "st-copy-title", "{quiz.title}" }
                                        span { class: "st-copy-space", "{quiz.deck_title} · {plural(quiz.questions, \"question\")}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
