//! `/boards/<id>/decks/<deck>/quizzes`: a deck's saved quizzes, to take,
//! change or delete, and the ways to add one: writing it here
//! (`quiz_edit::QuizEditor`), importing it (pasted text or JSON,
//! `models::study::parse_quiz`), or making it from the deck's cards. A
//! note says an assistant can write them too, over MCP (`create_quiz`).
//! A quick quiz from the cards, made as it's taken, is a link away.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, pages_space::when_edited, use_board},
    DeckCrumbs, DeckMissing, capitalized, load_deck, plural,
    quiz_edit::QuizEditor,
};
use crate::{
    Route,
    components::{
        ConfirmAction, EmptyState, ErrorLine, ago,
        icon::{self, Icon},
        not_found, use_mutation,
    },
    error_text, keyed,
};
use models::{
    board::Permission,
    study::{Deck, GENERATED_QUIZ_LENGTH, IMPORTED_QUIZ_TITLE, QuizSummary, parse_quiz},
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
}

#[component]
fn QuizzesView(deck: Deck, quizzes: Vec<QuizSummary>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = deck.id;
    let board_name = ctx.board.read().name.clone();
    let trashed = deck.trashed_at.is_some();
    let can_edit = ctx.can_in(deck.space_id, Permission::Edit) && !trashed;
    let can_delete = ctx.can_in(deck.space_id, Permission::Delete) && !trashed;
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
                                QuizRow { key: "{quiz.id}", quiz, can_edit, can_delete, on_deleted: move |_| on_change.call(()) }
                            }
                        }
                    }
                }
            }
        }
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
#[component]
fn QuizRow(quiz: QuizSummary, can_edit: bool, can_delete: bool, on_deleted: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let delete = use_mutation();
    let (deck, id) = (quiz.deck_id, quiz.id);
    rsx! {
        li { class: "st-quiz-row",
            div { class: "st-quiz-main",
                Link { class: "st-quiz-title", to: Route::QuizPage { id: board, deck, quiz: id }, "{quiz.title}" }
                p { class: "st-hint",
                    "{plural(quiz.questions, \"question\")}"
                    if let Some(by) = &quiz.created_by { " · by {by.display_name()}" }
                    " · changed {when_edited(&ago(quiz.updated_at))}"
                    if quiz.taken > 0 { " · taken {plural(quiz.taken, \"time\")}" }
                }
            }
            if let Some((right, out_of)) = quiz.last_score {
                span { class: "st-pill", title: "Your latest score", "{right}/{out_of}" }
            }
            div { class: "st-quiz-actions",
                Link { class: "button button-primary button-small", to: Route::QuizPage { id: board, deck, quiz: id }, "Take it" }
                if can_edit {
                    Link { class: "wk-icon-button", to: Route::EditQuiz { id: board, deck, quiz: id }, title: "Edit", "aria-label": "Edit {quiz.title}",
                        Icon { paths: icon::PENCIL, size: 14 }
                    }
                }
                if can_delete {
                    ConfirmAction {
                        mutation: delete,
                        prompt: "Delete this quiz? Scores on it stay.",
                        label: "Delete",
                        cancel: "Keep",
                        trigger_class: "wk-icon-button wk-delete",
                        title: "Delete",
                        aria_label: "Delete {quiz.title}",
                        on_confirm: move |_| delete.run_as("delete it", api::study::delete_quiz(board, id), move |()| on_deleted.call(())),
                        Icon { paths: icon::TRASH, size: 14 }
                    }
                }
            }
            ErrorLine { error: delete.error(), class: "form-error st-card-error" }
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
