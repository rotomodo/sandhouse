//! `/boards/<id>/decks/<deck>/quizzes`: a deck's saved quizzes, to take or
//! change, and, from each one's ⋯ (or right-clicking it), to rename, copy
//! to another deck or move to the trash; and the ways to add one: writing it here
//! (`quiz_edit::QuizEditor`), importing it (pasted text or JSON,
//! `models::study::parse_quiz`), or making it from the deck's cards. A
//! note says an assistant can write them too, over MCP (`create_quiz`).
//! A quick quiz from the cards, made as it's taken, is a link away.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, pages_space::when_edited, use_board},
    DeckCrumbs, DeckMissing, capitalized, load_deck,
    menu::{CopyDialog, Copying, QuizList, StudyMenu, Thing, open_study_menu, start_copy},
    plural,
    quiz_edit::QuizEditor,
};
use crate::{
    Route,
    components::{
        EmptyState, ErrorLine, Mutation, TitleField, ago,
        icon::{self, Icon},
        not_found, use_mutation,
    },
    error_text, keyed,
};
use models::{
    board::Permission,
    study::{
        Deck, GENERATED_QUIZ_LENGTH, IMPORTED_QUIZ_TITLE, MAX_INCLUDES, MAX_QUIZ_TITLE, QuizChoice, QuizSummary,
        parse_quiz, validate_quiz_title,
    },
};

#[component]
pub fn DeckQuizzes(id: Uuid, deck: Uuid) -> Element {
    let mut loaded = use_server_future(use_reactive!(|(id, deck)| load(id, deck)))?;
    match &*loaded.read() {
        Some(Ok((found, quizzes))) if found.id == deck => keyed(rsx! {
            QuizzesView { key: "{found.id}", deck: found.clone(), quizzes: quizzes.clone(), on_change: move |_| loaded.restart() }
        }),
        None | Some(Ok(_)) => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err.clone()) } },
    }
}

async fn load(board: Uuid, deck: Uuid) -> Result<(Deck, Vec<QuizSummary>), (bool, String)> {
    let found = load_deck(board, deck).await?;
    let quizzes = api::study::deck_quizzes(board, deck).await.map_err(not_found)?;
    Ok((found, quizzes))
}

/// Which way of adding a quiz is open.
#[derive(Clone, Copy, PartialEq)]
enum Adding {
    Write,
    Import,
    Combine,
}

#[component]
fn QuizzesView(deck: Deck, quizzes: Vec<QuizSummary>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = deck.id;
    let board_name = ctx.board.read().name.clone();
    let trashed = deck.trashed_at.is_some();
    let can_edit = ctx.can_in(deck.space_id, Permission::Edit) && !trashed;
    // The quizzes' ⋯: what goes wrong, what's being copied, and what was.
    let menu = use_mutation();
    let copying = use_signal(|| None::<Copying>);
    let mut copied = use_signal(|| None::<String>);
    let mut adding = use_signal(|| None::<Adding>);
    let generating = use_mutation();
    let mut length = use_signal(|| GENERATED_QUIZ_LENGTH);
    // Cards a question can be made from: those with text on the back,
    // and at least two different backs between them.
    let backs = {
        let mut backs: Vec<&str> =
            deck.cards.iter().map(|card| card.back.as_str()).filter(|back| !back.is_empty()).collect();
        backs.sort_unstable();
        backs.dedup();
        backs.len()
    };
    let can_generate = backs >= 2;
    let usable = deck.cards.iter().filter(|card| !card.back.is_empty()).count();

    let generate = move |_| {
        generating.run_with(
            api::study::generate_quiz(board, id, length() as u16),
            move |quiz| {
                on_change.call(());
                navigator().push(Route::QuizPage { id: board, deck: id, quiz });
            },
            |err| Some(capitalized(&error_text(&err))),
        );
    };

    rsx! {
        document::Title { "Quizzes: {deck.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                if can_generate && !trashed {
                    Link { class: "button button-ghost button-small", to: Route::DeckQuiz { id: board, deck: id },
                        title: "Ten questions from the cards you know least, made as you go",
                        "Quick quiz"
                    }
                }
                if can_edit {
                    button { class: "button button-primary button-small", r#type: "button", disabled: adding() == Some(Adding::Write),
                        onclick: move |_| adding.set(Some(Adding::Write)),
                        Icon { paths: icon::PLUS, size: 14 }
                        "New quiz"
                    }
                }
            },
            DeckCrumbs { deck: deck.clone(), here: Some("Quizzes".to_owned()) }
        }
        div { class: "bw-scroll",
            div { class: "st-page st-quizzes",
                if trashed {
                    p { class: "st-hint", "This deck is in the trash: its quizzes can be taken, but not changed." }
                }
                if can_edit {
                    div { class: "st-quiz-ways",
                        button {
                            class: if adding() == Some(Adding::Write) { "st-way st-way-on" } else { "st-way" },
                            r#type: "button",
                            onclick: move |_| adding.set(Some(Adding::Write)),
                            Icon { paths: icon::PENCIL, size: 18 }
                            strong { "Write a quiz" }
                            span { class: "st-hint", "Your own questions, multiple choice or typed answers, with explanations." }
                        }
                        button {
                            class: if adding() == Some(Adding::Import) { "st-way st-way-on" } else { "st-way" },
                            r#type: "button",
                            onclick: move |_| adding.set(Some(Adding::Import)),
                            Icon { paths: icon::UPLOAD, size: 18 }
                            strong { "Import a quiz" }
                            span { class: "st-hint", "Paste one written elsewhere, as text or JSON." }
                        }
                        button {
                            class: if adding() == Some(Adding::Combine) { "st-way st-way-on" } else { "st-way" },
                            r#type: "button",
                            onclick: move |_| adding.set(Some(Adding::Combine)),
                            Icon { paths: icon::LIST, size: 18 }
                            strong { "Combine quizzes" }
                            span { class: "st-hint", "One quiz asking the questions of others, from any deck, as they change." }
                        }
                        div { class: "st-way st-way-static",
                            Icon { paths: icon::DECK, size: 18 }
                            strong { "Make one from the cards" }
                            if can_generate {
                                span { class: "st-hint", "Each card's front, with its back among others' to choose from." }
                                div { class: "st-way-row",
                                    label { class: "st-hint", r#for: "st-gen-length", "Questions" }
                                    select {
                                        id: "st-gen-length",
                                        class: "st-field st-gen-length",
                                        onchange: move |event| {
                                            if let Ok(n) = event.value().parse() {
                                                length.set(n);
                                            }
                                        },
                                        for n in length_choices(usable) {
                                            option { key: "{n}", value: "{n}", selected: n == length(), "{n}" }
                                        }
                                    }
                                    button { class: "button button-ghost button-small", r#type: "button", disabled: generating.busy(), onclick: generate,
                                        if generating.busy() { "Making…" } else { "Make it" }
                                    }
                                }
                                ErrorLine { error: generating.error() }
                            } else {
                                span { class: "st-hint", "Needs at least two cards with different answers on their backs." }
                            }
                        }
                    }
                    match adding() {
                        Some(Adding::Write) => rsx! {
                            QuizEditor {
                                board,
                                deck: id,
                                quiz: None,
                                on_saved: move |_| {
                                    adding.set(None);
                                    on_change.call(());
                                },
                                on_cancel: move |_| adding.set(None),
                            }
                        },
                        Some(Adding::Combine) => rsx! {
                            CombineQuizzes {
                                deck: id,
                                on_made: move |_| {
                                    adding.set(None);
                                    on_change.call(());
                                },
                                on_cancel: move |_| adding.set(None),
                            }
                        },
                        Some(Adding::Import) => rsx! {
                            ImportQuiz {
                                deck: id,
                                on_imported: move |_| {
                                    adding.set(None);
                                    on_change.call(());
                                },
                                on_cancel: move |_| adding.set(None),
                            }
                        },
                        None => rsx! {},
                    }
                }
                AssistantNote {}
                section { class: "st-section",
                    h2 { "Quizzes" }
                    ErrorLine { error: menu.error(), class: "form-error st-card-error" }
                    if let Some(done) = copied() {
                        p { class: "st-hint st-copied", role: "status", "{done}" }
                    }
                    if quizzes.is_empty() {
                        EmptyState { icon: icon::DECK, title: "No quizzes yet",
                            if can_edit {
                                "Write one, import one or make one from the cards, above, and everyone on the board can take it."
                            } else {
                                "No one has written a quiz for this deck yet."
                            }
                        }
                    } else {
                        ul { class: "st-quiz-list",
                            for quiz in quizzes {
                                QuizRow {
                                    key: "{quiz.id}",
                                    quiz,
                                    space: deck.space_id,
                                    can_edit,
                                    // Not in a deck in the trash, which can't change.
                                    has_menu: !trashed,
                                    menu,
                                    copying,
                                    on_change: move |_| on_change.call(()),
                                }
                            }
                        }
                    }
                }
            }
        }
        CopyDialog { copying, on_copied: move |done| copied.set(Some(done)) }
    }
}

/// How many questions a quiz from `usable` cards can ask: a few round
/// numbers, and all of them.
fn length_choices(usable: usize) -> Vec<usize> {
    let mut choices: Vec<usize> = [5, 10, 20, 50].into_iter().filter(|n| *n < usable).collect();
    choices.push(usable.clamp(1, models::study::MAX_QUIZ_QUESTIONS));
    choices.dedup();
    choices
}

/// The note that an assistant can write quizzes too.
#[component]
fn AssistantNote() -> Element {
    rsx! {
        aside { class: "st-info",
            Icon { paths: icon::PLUG, size: 18 }
            div {
                strong { "Have your assistant write one" }
                p {
                    "Connect Claude, ChatGPT or another AI assistant to SandHouse over MCP, or install the SandHouse "
                    "plugin for Claude Code, and ask it to write a quiz on this deck. It can read the cards and your "
                    "notes, and saves the quiz here for everyone to take. "
                    Link { to: Route::DocsArticle { slug: "connect-an-assistant".into() }, "How to connect one" }
                }
            }
        }
    }
}

/// One saved quiz in the list: what it is, your last score, and ways in.
/// Its title and what's under it are one link to take it; its ⋯
/// (`StudyMenu`, also on right-clicking it) renames it in place, copies
/// it to another deck or moves it to the trash (`on_change` then loads the
/// list again).
#[component]
fn QuizRow(
    quiz: QuizSummary,
    space: Uuid,
    can_edit: bool,
    has_menu: bool,
    menu: Mutation,
    copying: Signal<Option<Copying>>,
    on_change: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let (deck, id) = (quiz.deck_id, quiz.id);
    let thing = Thing::Quiz { id, deck };
    let mut renaming = use_signal(|| false);
    let mut title_now = use_signal(|| None::<String>);
    let title = title_now().unwrap_or_else(|| quiz.title.clone());
    let rename = move |next: Option<String>| {
        renaming.set(false);
        let Some(next) = next else { return };
        let before = title_now.peek().clone();
        title_now.set(Some(next.clone()));
        menu.run_with(api::study::rename_quiz(board, id, next), move |()| on_change.call(()), move |err| {
            title_now.set(before.clone());
            Some(format!("Couldn't rename it: {}", error_text(&err)))
        });
    };
    let about = rsx! {
        if renaming() {
            TitleField { title: title.clone(), label: "Quiz title", max: MAX_QUIZ_TITLE, class: "dg-title-input st-rename", on_done: rename }
        } else {
            span { class: "st-quiz-title", "{title}" }
        }
        span { class: "st-hint",
            "{plural(quiz.questions, \"question\")}"
            if quiz.included > 0 { " from {plural(quiz.included, \"quiz\")}" }
            if let Some(by) = &quiz.created_by { " · by {by.display_name()}" }
            " · changed {when_edited(&ago(quiz.updated_at))}"
            if quiz.taken > 0 { " · taken {plural(quiz.taken, \"time\")}" }
        }
    };
    rsx! {
        li {
            class: "st-quiz-row",
            oncontextmenu: move |event| {
                if has_menu {
                    event.prevent_default();
                    open_study_menu(thing);
                }
            },
            // Not a link while renaming, so clicking in the box stays there.
            if renaming() {
                div { class: "st-quiz-main", {about} }
            } else {
                Link { class: "st-quiz-main", to: Route::QuizPage { id: board, deck, quiz: id }, {about} }
            }
            if let Some((right, out_of)) = quiz.last_score {
                span { class: "st-pill", title: "Your latest score", "{right}/{out_of}" }
            }
            div { class: "st-quiz-actions",
                Link { class: "button button-primary button-small", to: Route::QuizPage { id: board, deck, quiz: id }, "Take it" }
                if can_edit {
                    Link { class: "wk-icon-button", to: Route::EditQuiz { id: board, deck, quiz: id }, title: "Edit the questions", "aria-label": "Edit {title}",
                        Icon { paths: icon::PENCIL, size: 14 }
                    }
                }
                if has_menu {
                    span { class: "page-actions",
                        StudyMenu {
                            thing,
                            space,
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
                }
            }
        }
    }
}

/// Combining quizzes: a title, and the quizzes it asks, in the order
/// they're ticked.
#[component]
fn CombineQuizzes(deck: Uuid, on_made: EventHandler<()>, on_cancel: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut title = use_signal(String::new);
    let mut picked = use_signal(Vec::<Uuid>::new);
    let making = use_mutation();
    let toggle = move |quiz: QuizChoice| {
        let mut list = picked.write();
        match list.iter().position(|id| *id == quiz.id) {
            Some(at) => drop(list.remove(at)),
            None if list.len() < MAX_INCLUDES => list.push(quiz.id),
            None => {}
        }
    };
    let make = move |event: FormEvent| {
        event.prevent_default();
        let name = title().trim().to_owned();
        if let Err(err) = validate_quiz_title(&name) {
            making.fail(capitalized(&err));
            return;
        }
        if picked().is_empty() {
            making.fail("Tick at least one quiz to combine.");
            return;
        }
        making.run_with(
            api::study::combine_quizzes(board, deck, name, picked()),
            move |_| on_made.call(()),
            |err| Some(capitalized(&error_text(&err))),
        );
    };
    let count = picked.read().len();
    rsx! {
        form { class: "card form st-quiz-editor", onsubmit: make,
            h2 { "Combine quizzes" }
            label { r#for: "st-combine-title", "Title" }
            input {
                id: "st-combine-title",
                r#type: "text",
                value: "{title}",
                placeholder: "Final review, Everything so far…",
                maxlength: MAX_QUIZ_TITLE as i64,
                autofocus: true,
                oninput: move |event| title.set(event.value()),
            }
            p { class: "st-hint",
                "Tick the quizzes it asks, in order. It keeps up with them: change one, and this quiz changes too. "
                "You can add questions of its own afterwards, from its pencil."
            }
            QuizList { leave_out: Vec::new(), picked: picked(), busy: making.busy(), on_pick: toggle }
            ErrorLine { error: making.error() }
            div { class: "st-form-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: making.busy() || count == 0,
                    if making.busy() { "Making…" } else if count == 0 { "Combine" } else { "Combine {plural(count as i64, \"quiz\")}" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
            }
        }
    }
}

/// Importing a quiz: pasted text or JSON, checked as it's typed.
#[component]
fn ImportQuiz(deck: Uuid, on_imported: EventHandler<()>, on_cancel: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut pasted = use_signal(String::new);
    let importing = use_mutation();
    let parsed = parse_quiz(&pasted(), IMPORTED_QUIZ_TITLE);
    let ready = match &parsed {
        Ok(quiz) => format!("“{}”: {} ready to import", quiz.title, plural(quiz.questions.len() as i64, "question")),
        Err(_) if pasted().trim().is_empty() => String::new(),
        Err(err) => capitalized(err),
    };
    let submit = move |event: FormEvent| {
        event.prevent_default();
        if let Err(err) = parse_quiz(&pasted(), IMPORTED_QUIZ_TITLE) {
            importing.fail(capitalized(&err));
            return;
        }
        importing.run_with(
            api::study::import_quiz(board, deck, pasted()),
            move |_| on_imported.call(()),
            |err| Some(capitalized(&error_text(&err))),
        );
    };

    rsx! {
        form { class: "card form st-import", onsubmit: submit,
            h2 { "Import a quiz" }
            p { class: "st-hint",
                "One question a paragraph, with blank lines between. Mark the right choice with a *, or add an "
                "“Answer:” line; a question with only an answer has it typed. A first line starting with # is the title. "
                "JSON works too: a \"questions\" list of prompts, choices and answers."
            }
            textarea {
                class: "st-field st-paste",
                rows: 10,
                value: "{pasted}",
                placeholder: "# Cell biology\n\n1. What makes most of a cell's ATP?\na) The nucleus\nb) The mitochondria *\nc) The ribosome\nExplanation: respiration happens there.\n\nQ: Where are proteins made?\nA: The ribosome",
                "aria-label": "The quiz, as text or JSON",
                oninput: move |event| pasted.set(event.value()),
            }
            ErrorLine { error: importing.error() }
            div { class: "st-form-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: importing.busy() || parsed.is_err(),
                    if importing.busy() { "Importing…" } else { "Import it" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
                span { class: "st-hint", role: "status", "{ready}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_quizzes_offer_round_lengths_and_all() {
        assert_eq!(length_choices(3), [3]);
        assert_eq!(length_choices(12), [5, 10, 12]);
        assert_eq!(length_choices(10), [5, 10]);
        assert_eq!(length_choices(500), [5, 10, 20, 50, models::study::MAX_QUIZ_QUESTIONS]);
    }
}
