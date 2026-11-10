//! The ⋯ on a deck's card (the space's page) and on a quiz's row (a deck's
//! Quizzes page), also opened by right-clicking them: open in a new tab,
//! rename, copy to another deck, move to the trash. Copying picks the deck in
//! `CopyDialog`, one per page, opened as a popover.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{folders::MoveTo, use_board},
    capitalized, plural,
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownNewTab, DropdownSeparator, ErrorLine, Mutation,
        icon::{self, Icon},
        open_menu,
        popover::{self, PopoverDialog},
        use_mutation,
    },
    device_docs::use_device_docs,
};
use models::{
    board::Permission,
    space_doc::Kind,
    study::{DECK, DeckFile},
};

/// A deck to copy into: what it's called and which study space it's in.
#[derive(Clone, PartialEq)]
struct DeckChoice {
    id: Uuid,
    title: String,
    space_title: String,
}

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

    /// Where its card or row goes.
    fn route(self, board: Uuid) -> Route {
        match self {
            Thing::Deck(deck) => Route::DeckPage { id: board, deck },
            Thing::Quiz { id, deck } => Route::QuizPage { id: board, deck, quiz: id },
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
/// follows trashing or moving it (`on_trashed`). Calls run on `menu`, and
/// fail into its error.
#[component]
pub(super) fn StudyMenu(
    thing: Thing,
    space: Uuid,
    /// A deck's folder, for moving it.
    #[props(default)]
    parent: Option<Uuid>,
    title: String,
    menu: Mutation,
    on_rename: EventHandler<()>,
    on_copy: EventHandler<()>,
    on_trashed: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let can_edit = ctx.can_in(space, Permission::Edit);
    let can_delete = ctx.can_in(space, Permission::Delete);
    if !can_edit && !can_delete {
        return rsx! {};
    }
    let trashed = move |()| on_trashed.call(());
    let on_trash = move |_| {
        let id = match thing {
            Thing::Deck(id) => id,
            Thing::Quiz { id, .. } => id,
        };
        docs.trash(board, id, true);
        trashed(());
    };
    rsx! {
        Dropdown {
            id: thing.menu_id(),
            class: "page-action",
            label: format!("Rename, copy and more: {title}"),
            align_end: true,
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            DropdownNewTab { to: thing.route(board) }
            DropdownSeparator {}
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
            if let (Thing::Deck(deck), true) = (thing, can_edit) {
                MoveTo { space, doc: deck, parent, on_moved: trashed }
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
/// add to, by space, found by typing part of a title. A deck's cards the
/// one picked doesn't have are added to its end; a quiz is copied onto it.
/// Says what it did through `on_copied`.
#[component]
pub(super) fn CopyDialog(copying: Signal<Option<Copying>>, on_copied: EventHandler<String>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let mut filter = use_signal(String::new);
    let copy = use_mutation();
    let Some(Copying { thing, title }) = copying() else {
        return rsx! { PopoverDialog { id: COPY_DIALOG, class: "space-dialog st-copy-dialog", title: "Copy to another deck" } };
    };
    let query = filter.read().trim().to_lowercase();
    let heading = match thing {
        Thing::Deck(_) => format!("Copy the cards of “{title}” to…"),
        Thing::Quiz { .. } => format!("Copy “{title}” to…"),
    };

    // The board's other decks you can add to, by space.
    let mut found: Vec<(usize, i32, DeckChoice)> = docs
        .metas(board)
        .into_iter()
        .filter(|meta| meta.kind == DECK.name() && meta.trashed_at.is_none() && meta.id != thing.deck())
        .filter(|meta| ctx.can_in(meta.space, Permission::Edit))
        .filter_map(|meta| {
            let (at, space) = ctx
                .nav
                .read()
                .spaces
                .iter()
                .enumerate()
                .find(|(_, space)| space.id == meta.space)
                .map(|(at, space)| (at, space.title.clone()))?;
            Some((at, meta.position, DeckChoice { id: meta.id, title: meta.title, space_title: space }))
        })
        .filter(|(_, _, deck)| {
            query.is_empty()
                || deck.title.to_lowercase().contains(&query)
                || deck.space_title.to_lowercase().contains(&query)
        })
        .collect();
    found.sort_by_key(|(at, position, _)| (*at, *position));
    let found: Vec<DeckChoice> = found.into_iter().map(|(_, _, deck)| deck).collect();

    let pick = move |to: DeckChoice| {
        let target = to.title.clone();
        match thing {
            // On this device, like any change to the deck.
            Thing::Deck(from) => {
                let source =
                    docs.peek_value(board, from).and_then(|value| serde_json::from_value::<DeckFile>(value).ok());
                let copied = source
                    .ok_or_else(|| "that deck isn't on this device yet".to_owned())
                    .and_then(|source| docs.change::<DeckFile, _>(board, to.id, |deck| deck.copy_cards(&source)));
                match copied {
                    Ok(copied) => {
                        popover::hide(COPY_DIALOG);
                        on_copied.call(if copied == 0 {
                            format!("“{target}” has all these cards already.")
                        } else {
                            format!("Copied {} to “{target}”.", plural(copied as i64, "card"))
                        });
                    }
                    Err(err) => copy.fail(format!("Couldn't copy them: {err}")),
                }
            }
            Thing::Quiz { id, .. } => copy.run_as("copy it", docs.duplicate(board, id, Some(to.id)), move |_| {
                popover::hide(COPY_DIALOG);
                on_copied.call(format!("Copied the quiz to “{target}”."));
            }),
        }
    };

    rsx! {
        PopoverDialog { id: COPY_DIALOG, class: "space-dialog st-copy-dialog", title: heading,
            if matches!(thing, Thing::Deck(_)) {
                p { class: "st-hint", "Cards the deck you pick doesn't have already are added to its end, as copies: changing one won't change the other." }
            }
            input {
                class: "input st-copy-filter",
                r#type: "search",
                value: "{filter}",
                placeholder: "Find a deck",
                "aria-label": "Find a deck",
                oninput: move |event| filter.set(event.value()),
            }
            ul { class: "st-copy-list",
                if found.is_empty() {
                    li { class: "st-copy-quiet", "No other decks you can add to." }
                }
                for deck in found {
                    li { key: "{deck.id}",
                        button {
                            class: "st-copy-choice",
                            r#type: "button",
                            disabled: copy.busy(),
                            onclick: {
                                let deck = deck.clone();
                                move |_| pick(deck.clone())
                            },
                            Icon { paths: icon::DECK, size: 14 }
                            span { class: "st-copy-title", "{deck.title}" }
                            span { class: "st-copy-space", "{deck.space_title}" }
                        }
                    }
                }
            }
            ErrorLine { error: copy.error().map(|err| capitalized(&err)) }
        }
    }
}
