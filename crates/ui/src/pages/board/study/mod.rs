//! Study spaces: flash card decks and notes, for studying together.
//!
//! - `/boards/<id>/s/<space>` (`StudySpace`, here): the space's decks, each
//!   with how you're getting on, its notes (ordinary pages, opened in
//!   `page.rs`), and every deck's quizzes and your progress on each
//!   (`tabs.rs`).
//! - `/boards/<id>/decks/<deck>` (`deck.rs`): a deck's cards, to search,
//!   add to and edit.
//! - `/boards/<id>/decks/<deck>/study` (`session.rs`): flipping through
//!   the cards due (or, with `?mode=all`, all of them), saying whether you
//!   knew each.
//! - `/boards/<id>/decks/<deck>/progress` (`progress.rs`): how you and
//!   everyone else are getting on with it.
//! - `/boards/<id>/decks/<deck>/quizzes` (`quizzes.rs`): its saved
//!   quizzes, and writing, importing or making one from the cards.
//! - `/boards/<id>/decks/<deck>/quizzes/<quiz>` (`quiz.rs`): taking one,
//!   multiple choice or typing the answer; `/quiz` takes a quick one made
//!   from the cards as you go. `…/<quiz>/edit` (`quiz_edit.rs`) changes it.
//!
//! Each member's progress is their own (see `models::study`); viewers can
//! study and take quizzes too, they just can't change the cards or
//! quizzes.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    BoardCtx, PaneHeader,
    folders::{self, FolderBar},
    new_page,
    page::SpaceCrumb,
    pages_space::{tree_rows, when_edited},
    space::SpaceIcon,
    space_dialog::SpaceActions,
    use_board,
};
use crate::{
    Route,
    components::{
        EmptyState, ErrorLine, LoadError, Loading, Mutation, NotHere, PageIcon, TitleField, ago,
        icon::{self, Icon},
        use_mutation,
    },
    device_docs::{DeviceDocs, use_device_doc, use_device_docs, use_doc},
};
use menu::{CopyDialog, Copying, StudyMenu, Thing, open_study_menu, start_copy};
use models::{
    board::Permission,
    page::PageSummary,
    space::Space,
    space_doc::Kind,
    study::{
        Card, DECK, Deck, DeckFile, DeckRecords, DeckStanding, MAX_DECK_DESCRIPTION, MAX_DECK_TITLE, QuizScore,
        QuizSummary, validate_deck,
    },
    sync::DocMeta,
};
use tabs::{SpaceProgress, SpaceQuizzes};

mod card;
mod deck;
mod menu;
mod progress;
mod quiz;
mod quiz_edit;
mod quizzes;
mod session;
mod tabs;

pub use deck::DeckPage;
pub use progress::DeckProgress;
pub use quiz::{DeckQuiz, QuizPage};
pub use quiz_edit::{EditQuiz, NewQuiz};
pub use quizzes::DeckQuizzes;
pub use session::DeckStudy;

/// How far each level of the notes tree is indented, in pixels.
const INDENT_PX: usize = 24;

/// Which tab of a study space is showing.
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Decks,
    Notes,
    Quizzes,
    Progress,
}

/// `/boards/<id>/s/<space>` for a study space: its decks, notes, quizzes
/// and your progress; decks and notes in `folder`, if one's open.
#[component]
pub fn StudySpace(space: Space, folder: Option<Uuid>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    let mut tab = use_signal(|| Tab::Decks);
    let mut adding = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let board_name = ctx.board.read().name.clone();

    // The decks and quizzes as they are on this device; your standing on
    // each from the server, when it can be reached.
    let docs = use_device_docs();
    let listed = docs.listed(board);
    let entries = space_entries(docs, board, space_id);
    let records = use_resource(use_reactive!(|(board, space_id)| async move {
        api::study::space_records(board, space_id).await.ok()
    }));
    let records = records.read().clone();
    let known = records.as_ref().map(Option::is_some);
    let records = records.flatten();
    // The decks' ⋯: what goes wrong, what's being copied, and what was.
    let menu = use_mutation();
    let copying = use_signal(|| None::<Copying>);
    let mut copied = use_signal(|| None::<String>);
    // Those in the folder open, with the pages under them.
    let notes: Vec<(PageSummary, usize)> = {
        let mine: Vec<PageSummary> =
            ctx.pages.read().iter().filter(|page| page.space_id == space_id).cloned().collect();
        let here: Vec<PageSummary> = mine
            .iter()
            .filter(|page| !page.folder && folders::folder_of(&mine, page.parent_id) == folder)
            .cloned()
            .collect();
        tree_rows(&here).into_iter().map(|(page, depth)| (page.clone(), depth)).collect()
    };
    let bare = folder.is_none() && folders::folders_in(ctx, space_id).is_empty();
    let standing =
        |deck: &DocMeta| records.as_ref().and_then(|records| records.decks.iter().find(|s| s.deck == deck.id).copied());
    let all_decks: Vec<DeckEntry> =
        entries.decks.iter().map(|meta| DeckEntry { meta: meta.clone(), standing: standing(meta) }).collect();
    let quizzes: Vec<QuizSummary> = entries
        .quizzes
        .iter()
        .map(|meta| quiz_summary(meta, records.as_ref().map_or(&[][..], |records| &records.quizzes)))
        .collect();
    let deck_count = all_decks.len();
    let note_count = notes.len();
    let here: Vec<DeckEntry> = all_decks.iter().filter(|deck| deck.meta.parent == folder).cloned().collect();

    let decks = if !listed {
        rsx! { Loading {} }
    } else if all_decks.is_empty() && !adding() && bare {
        rsx! {
            EmptyState { icon: icon::DECK, title: "No decks yet",
                action: rsx! {
                    if can_edit {
                        button { class: "button button-primary button-small", r#type: "button", onclick: move |_| adding.set(true),
                            Icon { paths: icon::PLUS, size: 14 }
                            "New deck"
                        }
                    }
                },
                "A deck is a stack of flash cards: a question or term on the front, the answer on the back. "
                "Everyone on the board studies the same cards, each at their own pace: cards you know come "
                "back less often, ones you miss come back soon. There's a quiz for each deck, too."
            }
        }
    } else {
        rsx! {
            div { class: "st-decks",
                for deck in here {
                    DeckCard { key: "{deck.meta.id}", deck, menu, copying, on_change: move |_| docs.refresh(board) }
                }
            }
        }
    };

    let notes_body = if notes.is_empty() && bare {
        rsx! {
            EmptyState { icon: icon::PAGE, title: "No notes yet",
                action: rsx! {
                    if can_edit {
                        button { class: "button button-primary button-small", r#type: "button",
                            onclick: move |_| add_note(ctx, space_id, folder, error),
                            Icon { paths: icon::PLUS, size: 14 }
                            "New note"
                        }
                    }
                },
                "Notes are pages for what you're studying: summaries, worked examples, past questions, "
                "who's covering which chapter. They're written in Markdown and nest, like any page."
            }
        }
    } else {
        rsx! {
            ul { class: "wk-list", "aria-label": "Notes",
                for (page, depth) in notes {
                    li { key: "{page.id}", class: "wk-row",
                        Link {
                            class: "wk-row-link",
                            to: Route::PageView { id: board, page: page.id },
                            style: "padding-left: {20 + depth * INDENT_PX}px;",
                            PageIcon { emoji: page.emoji.clone() }
                            span { class: if page.title.is_empty() { "wk-row-title wk-untitled" } else { "wk-row-title" },
                                "{page.display_title()}"
                            }
                            span { class: "wk-row-when", "edited {when_edited(&ago(page.updated_at))}" }
                        }
                    }
                }
            }
        }
    };

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| error.set(Some(err)) }
                if can_edit && tab() == Tab::Decks {
                    button { class: "button button-primary button-small", r#type: "button", disabled: adding(),
                        onclick: move |_| adding.set(true),
                        Icon { paths: icon::PLUS, size: 14 }
                        "New deck"
                    }
                }
                if can_edit && tab() == Tab::Notes {
                    button { class: "button button-primary button-small", r#type: "button",
                        onclick: move |_| add_note(ctx, space_id, folder, error),
                        Icon { paths: icon::PLUS, size: 14 }
                        "New note"
                    }
                }
            },
            SpaceIcon { space: space.clone(), size: 16 }
            span { "{space.title}" }
        }
        div { class: "bw-scroll",
            div { class: "dm-tabs st-tabs", role: "tablist",
                for (this, label, count) in [
                    (Tab::Decks, "Decks", deck_count),
                    (Tab::Notes, "Notes", note_count),
                    (Tab::Quizzes, "Quizzes", 0),
                    (Tab::Progress, "Progress", 0),
                ] {
                    button {
                        key: "{label}",
                        class: if tab() == this { "dm-tab dm-tab-active" } else { "dm-tab" },
                        r#type: "button",
                        role: "tab",
                        "aria-selected": tab() == this,
                        onclick: move |_| tab.set(this),
                        "{label}"
                        if count > 0 { span { class: "wk-count", "{count}" } }
                    }
                }
            }
            ErrorLine { error: error(), class: "form-error wk-list-error" }
            ErrorLine { error: menu.error(), class: "form-error wk-list-error" }
            if let Some(done) = copied() {
                p { class: "st-hint st-copied", role: "status", "{done}" }
            }
            match tab() {
                Tab::Decks => rsx! {
                    FolderBar { space: space.clone(), folder, onerror: move |err| error.set(Some(err)) }
                    if adding() {
                        NewDeck { space: space_id, folder, on_cancel: move |_| adding.set(false) }
                    }
                    {decks}
                },
                Tab::Notes => rsx! {
                    FolderBar { space: space.clone(), folder, onerror: move |err| error.set(Some(err)) }
                    {notes_body}
                },
                Tab::Quizzes => rsx! { SpaceQuizzes { space: space_id, decks: all_decks, quizzes, menu, copying } },
                Tab::Progress => rsx! { SpaceProgress { decks: all_decks, known } },
            }
        }
        CopyDialog { copying, on_copied: move |done| copied.set(Some(done)) }
    }
}

/// One deck on its space's page: what it is, how you're getting on, and
/// ways in. Its title, description and counts are one link to the deck;
/// its ⋯ (`StudyMenu`, also on right-clicking it) renames it in place,
/// copies its cards to another deck, or moves it to the trash
/// (`on_change` then lists them again).
#[component]
fn DeckCard(deck: DeckEntry, menu: Mutation, copying: Signal<Option<Copying>>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let id = deck.meta.id;
    let thing = Thing::Deck(id);
    let mut renaming = use_signal(|| false);
    // Its description is in its document.
    let description = use_device_doc(board, id)
        .and_then(|value| value["description"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let title = deck.meta.title.clone();
    let (cards, learned, due) = (deck.cards(), deck.learned(), deck.due());
    let percent = learned_percent(learned, cards);
    let count = plural(cards, "card");
    let rename = move |next: Option<String>| {
        renaming.set(false);
        let Some(next) = next else { return };
        if let Err(err) = docs.change::<DeckFile, _>(board, id, |file| file.title = next) {
            menu.fail(format!("Couldn't rename it: {err}"));
        }
    };
    let about = rsx! {
        span { class: "st-deck-title",
            Icon { paths: icon::DECK, size: 18 }
            if renaming() {
                TitleField { title: title.clone(), label: "Deck title", max: MAX_DECK_TITLE, class: "dg-title-input st-rename", on_done: rename }
            } else {
                span { "{title}" }
            }
        }
        if !description.is_empty() {
            p { class: "st-deck-desc", "{description}" }
        }
        p { class: "st-deck-meta",
            "{count}"
            if cards > 0 && deck.standing.is_some() {
                " · "
                if due > 0 {
                    span { class: "st-due", "{due} to study" }
                } else {
                    "nothing due"
                }
            }
        }
    };
    rsx! {
        article {
            class: "card st-deck item-card",
            oncontextmenu: move |event| {
                event.prevent_default();
                open_study_menu(thing);
            },
            // Not a link while renaming, so clicking in the box stays there.
            if renaming() {
                div { class: "st-deck-main", {about} }
            } else {
                Link { class: "st-deck-main", to: Route::DeckPage { id: board, deck: id }, {about} }
            }
            span { class: "page-actions item-card-actions",
                StudyMenu {
                    thing,
                    space: deck.meta.space,
                    parent: deck.meta.parent,
                    title: title.clone(),
                    menu,
                    on_rename: move |_| renaming.set(true),
                    on_copy: {
                        let title = title.clone();
                        move |_| start_copy(copying, thing, title.clone())
                    },
                    on_trashed: move |_| on_change.call(()),
                }
            }
            div {
                class: "st-bar",
                role: "progressbar",
                "aria-label": "Learned",
                "aria-valuemin": 0,
                "aria-valuemax": cards,
                "aria-valuenow": learned,
                title: "{learned} of {cards} learned",
                span { class: "st-bar-fill", style: "width: {percent}%;" }
            }
            div { class: "st-deck-actions",
                if cards == 0 {
                    Link { class: "button button-ghost button-small", to: Route::DeckPage { id: board, deck: id }, "Add cards" }
                } else if due > 0 {
                    Link { class: "button button-primary button-small", to: Route::DeckStudy { id: board, deck: id, mode: String::new() },
                        Icon { paths: icon::FLIP, size: 14 }
                        "Study"
                    }
                } else {
                    Link { class: "button button-ghost button-small", to: Route::DeckStudy { id: board, deck: id, mode: "all".into() },
                        Icon { paths: icon::FLIP, size: 14 }
                        "Study all"
                    }
                }
                Link { class: "button button-ghost button-small", to: Route::DeckQuizzes { id: board, deck: id }, "Quizzes" }
            }
        }
    }
}

/// The form for a new deck, above the others; opens the deck once it's
/// made (here, in `folder`), to add cards to.
#[component]
fn NewDeck(space: Uuid, folder: Option<Uuid>, on_cancel: EventHandler<()>) -> Element {
    let ctx = use_board();
    let docs = use_device_docs();
    let mut title = use_signal(String::new);
    let mut description = use_signal(String::new);
    let creating = use_mutation();

    let create = move |event: FormEvent| {
        event.prevent_default();
        let (title, description) = (title().trim().to_owned(), description().trim().to_owned());
        if let Err(err) = validate_deck(&title, &description) {
            creating.fail(capitalized(&err));
            return;
        }
        let board = ctx.id();
        let file = DeckFile { title, description, cards: Vec::new() };
        let made = serde_json::to_value(file)
            .map_err(|err| err.to_string())
            .and_then(|value| docs.create(board, space, folder, &DECK, &value));
        match made {
            Ok(deck) => {
                navigator().push(Route::DeckPage { id: board, deck });
            }
            Err(err) => creating.fail(capitalized(&err)),
        }
    };

    rsx! {
        form { class: "card form st-new-deck", onsubmit: create,
            h2 { "New deck" }
            label { r#for: "st-new-title", "Title" }
            input {
                id: "st-new-title",
                r#type: "text",
                value: "{title}",
                placeholder: "Cell biology, Spanish verbs, Chapter 3…",
                maxlength: MAX_DECK_TITLE as i64,
                autofocus: true,
                oninput: move |event| title.set(event.value()),
            }
            label { r#for: "st-new-desc", "What it covers (optional)" }
            textarea {
                id: "st-new-desc",
                rows: 2,
                value: "{description}",
                maxlength: MAX_DECK_DESCRIPTION as i64,
                oninput: move |event| description.set(event.value()),
            }
            ErrorLine { error: creating.error() }
            div { class: "st-form-actions",
                button { class: "button button-primary button-small", r#type: "submit", "Create deck" }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
            }
        }
    }
}

/// `new_page` for the Notes tab.
fn add_note(ctx: BoardCtx, space: Uuid, folder: Option<Uuid>, mut error: Signal<Option<String>>) {
    error.set(None);
    if let Err(err) = new_page(ctx, space, folder) {
        error.set(Some(format!("Couldn't add a note: {err}")));
    }
}

/// A deck's crumbs: its space, then it (a link, unless `here`), then
/// `via` (a page under it, linked), then `here`.
#[component]
fn DeckCrumbs(
    deck: Deck,
    #[props(default)] here: Option<String>,
    #[props(default)] via: Option<(String, Route)>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    rsx! {
        SpaceCrumb { space: deck.space_id }
        span { class: "wk-sep", "aria-hidden": "true", "›" }
        match here {
            None => rsx! {
                span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                    Icon { paths: icon::DECK, size: 16 }
                    span { class: "wk-crumb-label", "{deck.title}" }
                }
            },
            Some(here) => rsx! {
                Link { class: "wk-crumb", to: Route::DeckPage { id: board, deck: deck.id },
                    Icon { paths: icon::DECK, size: 16 }
                    span { class: "wk-crumb-label", "{deck.title}" }
                }
                if let Some((label, to)) = via {
                    span { class: "wk-sep", "aria-hidden": "true", "›" }
                    Link { class: "wk-crumb", to, span { class: "wk-crumb-label", "{label}" } }
                }
                span { class: "wk-sep", "aria-hidden": "true", "›" }
                span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                    span { class: "wk-crumb-label", "{here}" }
                }
            },
        }
    }
}

/// What a deck's pages show while it loads, or when it can't be opened.
#[component]
fn DeckMissing(error: Option<(bool, String)>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    rsx! {
        PaneHeader { span { class: "wk-crumb", Icon { paths: icon::DECK, size: 16 } "Deck" } }
        div { class: "bw-scroll",
            match error {
                None => rsx! { Loading {} },
                Some((true, _)) => rsx! {
                    NotHere { icon: icon::DECK, noun: "deck", back: Route::BoardPage { id: board },
                        hint: "It may have been deleted for good, along with the space it was in."
                    }
                },
                Some((false, err)) => rsx! { LoadError { what: "open this deck", err } },
            }
        }
    }
}

/// A deck in its space's lists: where it is and what it's called, and
/// your standing on it, once that's come from the server.
#[derive(Clone, PartialEq)]
struct DeckEntry {
    meta: DocMeta,
    standing: Option<DeckStanding>,
}

impl DeckEntry {
    fn cards(&self) -> i64 {
        i64::from(self.meta.size)
    }

    fn learned(&self) -> i64 {
        self.standing.map_or(0, |standing| standing.learned)
    }

    /// Cards to study: those not waiting for their time (none until your
    /// standing has come).
    fn due(&self) -> i64 {
        self.standing.map_or(0, |standing| (self.cards() - standing.waiting).max(0))
    }
}

/// A study space's decks and their quizzes on this device, but those in the
/// trash, in their order.
struct SpaceEntries {
    decks: Vec<DocMeta>,
    quizzes: Vec<DocMeta>,
}

fn space_entries(docs: DeviceDocs, board: Uuid, space: Uuid) -> SpaceEntries {
    let mut metas: Vec<DocMeta> =
        docs.metas(board).into_iter().filter(|meta| meta.space == space && meta.trashed_at.is_none()).collect();
    metas.sort_by_key(|meta| meta.position);
    let (decks, rest): (Vec<DocMeta>, Vec<DocMeta>) = metas.into_iter().partition(|meta| meta.kind == DECK.name());
    let quizzes = rest
        .into_iter()
        .filter(|meta| meta.kind == models::study::QUIZ.name())
        .filter(|meta| decks.iter().any(|deck| Some(deck.id) == meta.parent))
        .collect();
    SpaceEntries { decks, quizzes }
}

/// A quiz as lists show it, from where it is and your `scores`.
fn quiz_summary(meta: &DocMeta, scores: &[QuizScore]) -> QuizSummary {
    let score = scores.iter().find(|score| score.quiz == meta.id);
    QuizSummary {
        id: meta.id,
        deck_id: meta.parent.unwrap_or_default(),
        title: meta.title.clone(),
        questions: i64::from(meta.size),
        updated_at: meta.updated_at,
        created_by: meta.created_by,
        last_score: score.and_then(|score| score.last_score),
        taken: score.map_or(0, |score| score.taken),
    }
}

/// A deck, for its pages: its document on this device, with your progress
/// on each card and how everyone's getting on (`DeckRecords`), from the
/// server when it can be reached.
struct UsedDeck {
    /// `None` while it comes; `Err((not found?, message))`.
    deck: Option<Result<Deck, (bool, String)>>,
    /// The records: `None` while they come, `Some(None)` if they couldn't
    /// be had.
    records: Resource<Option<DeckRecords>>,
}

impl UsedDeck {
    /// Whether the records are in (or couldn't be had): a session waits
    /// for them, to know what's due.
    fn settled(&self) -> bool {
        self.records.read().is_some()
    }
}

fn use_deck(board: Uuid, deck: Uuid) -> UsedDeck {
    let found = use_doc::<DeckFile>(board, deck, &DECK);
    let records =
        use_resource(use_reactive!(|(board, deck)| async move { api::study::deck_records(board, deck).await.ok() }));
    let deck = {
        let records = records.read();
        let records = records.as_ref().and_then(Option::as_ref);
        found.map(|found| found.map(|(meta, file)| deck_of(meta, file, records)))
    };
    UsedDeck { deck, records }
}

/// A deck as its pages show it.
fn deck_of(meta: DocMeta, file: DeckFile, records: Option<&DeckRecords>) -> Deck {
    let progress = |card: &str| {
        records.and_then(|records| records.cards.iter().find(|(id, _)| id == card).map(|(_, progress)| *progress))
    };
    let cards = file
        .cards
        .into_iter()
        .map(|card| Card {
            progress: progress(&card.id),
            id: card.id,
            front: card.front,
            back: card.back,
            front_diagram: card.front_diagram,
            back_diagram: card.back_diagram,
        })
        .collect();
    Deck {
        id: meta.id,
        space_id: meta.space,
        title: file.title,
        description: file.description,
        cards,
        members: records.map(|records| records.members.clone()).unwrap_or_default(),
        updated_at: meta.updated_at,
        trashed_at: meta.trashed_at,
    }
}

/// How much of a deck is learned, as a whole percentage for a bar.
fn learned_percent(learned: i64, cards: i64) -> i64 {
    if cards <= 0 { 0 } else { (learned * 100 / cards).clamp(0, 100) }
}

/// "1 card", "3 cards".
fn plural(n: impl Into<i64>, one: &str) -> String {
    match n.into() {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

/// "in 3 days", "in 5 hours", "in a few minutes".
fn due_in(at: DateTime<Utc>) -> String {
    let left = at - Utc::now();
    if left.num_days() >= 1 {
        format!("in {}", plural(left.num_days(), "day"))
    } else if left.num_hours() >= 1 {
        format!("in {}", plural(left.num_hours(), "hour"))
    } else {
        "in a few minutes".to_owned()
    }
}

/// What a box means, for its tooltip.
fn box_title(box_: i16) -> String {
    let days = models::study::interval(box_).num_days();
    if box_ >= models::study::TOP_BOX {
        format!("Learned: comes back every {days} days")
    } else {
        format!("Box {box_}: comes back after {}", plural(days, "day"))
    }
}

/// An error message as a sentence: the API's start lower case.
fn capitalized(message: &str) -> String {
    let mut chars = message.chars();
    match chars.next() {
        Some(first) => {
            let mut out: String = first.to_uppercase().collect();
            out.push_str(chars.as_str());
            if !out.ends_with(['.', '!', '?']) {
                out.push('.');
            }
            out
        }
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_read_as_words() {
        assert_eq!(plural(1, "card"), "1 card");
        assert_eq!(plural(0, "card"), "0 cards");
        assert_eq!(learned_percent(1, 3), 33);
        assert_eq!(learned_percent(0, 0), 0);
        assert_eq!(capitalized("give the deck a title"), "Give the deck a title.");
        assert_eq!(capitalized("Done?"), "Done?");
    }

    #[test]
    fn boxes_say_how_long_they_wait() {
        assert_eq!(box_title(1), "Box 1: comes back after 1 day");
        assert_eq!(box_title(3), "Box 3: comes back after 7 days");
        assert_eq!(box_title(models::study::TOP_BOX), "Learned: comes back every 35 days");
        assert_eq!(due_in(Utc::now() + chrono::Duration::hours(50)), "in 2 days");
        assert_eq!(due_in(Utc::now() + chrono::Duration::minutes(90)), "in 1 hour");
    }
}
