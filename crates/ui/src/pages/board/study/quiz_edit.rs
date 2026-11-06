//! Writing a quiz (`QuizEditor`, on the deck's Quizzes page) and changing
//! one (`/boards/<id>/decks/<deck>/quizzes/<quiz>/edit`, `EditQuiz`): a
//! title, then each question's prompt (Markdown), its choices with the
//! right one picked (one choice alone is an answer to type), and an
//! explanation if wanted. Checked as the server checks it
//! (`QuizInput::validate`) before saving.
//!
//! Changing one also shows the quizzes it includes (`QuizIncludes`), whose
//! questions it asks after its own, to include another or take one out. A
//! quiz that includes others needs no questions of its own.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, use_board},
    DeckCrumbs, DeckMissing, capitalized,
    menu::QuizList,
    plural,
    quiz::load_quiz,
};
use crate::{
    Route,
    components::{
        EmptyState, ErrorLine,
        icon::{self, Icon},
        popover::{self, PopoverDialog},
        use_mutation,
    },
    error_text, keyed,
};
use models::{
    board::Permission,
    study::{
        IncludedQuiz, MAX_CHOICE, MAX_CHOICES, MAX_EXPLANATION, MAX_FRONT, MAX_QUIZ_QUESTIONS, MAX_QUIZ_TITLE, Quiz,
        QuizChoice, QuizInput, QuizQuestion,
    },
};

#[component]
pub fn EditQuiz(id: Uuid, deck: Uuid, quiz: Uuid) -> Element {
    let ctx = use_board();
    let mut loaded = use_server_future(use_reactive!(|(id, deck, quiz)| load_quiz(id, deck, quiz)))?;
    let quizzes = Route::DeckQuizzes { id, deck };
    match &*loaded.read() {
        Some(Ok((found, saved))) if saved.id == quiz => {
            let can_edit = ctx.can_in(found.space_id, Permission::Edit) && found.trashed_at.is_none();
            let board_name = ctx.board.read().name.clone();
            let via = Some(("Quizzes".to_owned(), quizzes.clone()));
            keyed(rsx! {
                document::Title { "Edit {saved.title} · {board_name} · SandHouse" }
                PaneHeader { DeckCrumbs { deck: found.clone(), here: Some(format!("Edit {}", saved.title)), via } }
                div { class: "bw-scroll",
                    div { key: "{saved.id}", class: "st-page",
                        if can_edit {
                            QuizIncludes {
                                quiz: saved.id,
                                includes: saved.includes.clone(),
                                on_change: move |_| loaded.restart(),
                            }
                            QuizEditor {
                                board: id,
                                deck,
                                quiz: saved.clone(),
                                on_saved: {
                                    let quizzes = quizzes.clone();
                                    move |_| drop(navigator().push(quizzes.clone()))
                                },
                                on_cancel: {
                                    let quizzes = quizzes.clone();
                                    move |_| drop(navigator().push(quizzes.clone()))
                                },
                            }
                        } else {
                            EmptyState { icon: icon::LOCK, title: "You can't change this quiz",
                                action: rsx! { Link { class: "button button-ghost button-small", to: quizzes.clone(), "Back to the quizzes" } },
                                "Changing a deck's quizzes takes a role that can edit the space, and a deck that isn't in the trash."
                            }
                        }
                    }
                }
            })
        }
        None | Some(Ok(_)) => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err.clone()) } },
    }
}

/// The included quizzes' picker's popover id.
const INCLUDE_DIALOG: &str = "st-include-quiz-dialog";

/// The quizzes `quiz` includes, in order, whose questions it asks after
/// its own: each with its deck and how many questions it brings (or that
/// it's in the trash), to take out; and including another, picked from
/// the board's quizzes. `on_change` loads the quiz again.
#[component]
fn QuizIncludes(quiz: Uuid, includes: Vec<IncludedQuiz>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let change = use_mutation();
    let leave_out: Vec<Uuid> = includes.iter().map(|included| included.id).chain([quiz]).collect();
    let include = move |picked: QuizChoice| {
        change.run_as("include it", api::study::include_quiz(board, quiz, picked.id), move |()| {
            popover::hide(INCLUDE_DIALOG);
            on_change.call(());
        });
    };
    rsx! {
        section { class: "st-includes st-quiz-includes",
            div { class: "st-cards-head",
                h2 { "Included quizzes" }
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    onclick: move |_| {
                        change.clear();
                        popover::show(INCLUDE_DIALOG);
                    },
                    Icon { paths: icon::PLUS, size: 14 }
                    "Include a quiz"
                }
            }
            if includes.is_empty() {
                p { class: "st-hint", "Include other quizzes, from any deck, and this one asks their questions after its own." }
            } else {
                ul { class: "st-include-list",
                    for included in includes {
                        li { key: "{included.id}", class: if included.trashed { "st-include st-include-trashed" } else { "st-include" },
                            Link { class: "st-include-link", to: Route::QuizPage { id: board, deck: included.deck_id, quiz: included.id },
                                Icon { paths: icon::LIST, size: 14 }
                                span { class: "st-include-title", "{included.title}" }
                                span { class: "st-include-count",
                                    if included.trashed {
                                        "in the trash"
                                    } else {
                                        "{included.deck_title} · {plural(included.questions.len() as i64, \"question\")}"
                                    }
                                }
                            }
                            button {
                                class: "wk-icon-button",
                                r#type: "button",
                                title: "Take it out",
                                "aria-label": "Stop including {included.title}",
                                disabled: change.busy(),
                                onclick: move |_| {
                                    change.run_as("take it out", api::study::remove_quiz_include(board, quiz, included.id), move |()| on_change.call(()));
                                },
                                Icon { paths: icon::CLOSE, size: 14 }
                            }
                        }
                    }
                }
            }
            ErrorLine { error: change.error().map(|err| capitalized(&err)), class: "form-error st-card-error" }
            PopoverDialog { id: INCLUDE_DIALOG, class: "space-dialog st-copy-dialog", title: "Include a quiz",
                p { class: "st-hint", "Its questions are asked after this quiz's own, and keep up as it changes." }
                QuizList { leave_out, busy: change.busy(), on_pick: include }
                ErrorLine { error: change.error().map(|err| capitalized(&err)) }
            }
        }
    }
}

/// A question with nothing in it yet: two empty choices, the first right.
fn blank_question() -> QuizQuestion {
    QuizQuestion { choices: vec![String::new(), String::new()], ..QuizQuestion::default() }
}

/// The form for a quiz: `quiz` to change, or `None` for a new one on
/// `deck`. `on_saved` gets its id.
#[component]
pub(super) fn QuizEditor(
    board: Uuid,
    deck: Uuid,
    quiz: Option<Quiz>,
    on_saved: EventHandler<Uuid>,
    on_cancel: EventHandler<()>,
) -> Element {
    let existing = quiz.as_ref().map(|quiz| quiz.id);
    // One that includes others needs no questions of its own.
    let includes = quiz.as_ref().is_some_and(|quiz| !quiz.includes.is_empty());
    let mut title = use_signal(|| quiz.as_ref().map(|quiz| quiz.title.clone()).unwrap_or_default());
    let mut questions =
        use_signal(|| quiz.as_ref().map_or_else(|| vec![blank_question()], |quiz| quiz.questions.clone()));
    let saving = use_mutation();

    let save = move |event: FormEvent| {
        event.prevent_default();
        let input = QuizInput { title: title(), questions: questions() }.trimmed();
        if let Err(err) = input.validate_including(includes) {
            saving.fail(capitalized(&err));
            return;
        }
        match existing {
            Some(quiz) => saving.run_with(
                api::study::update_quiz(board, quiz, input),
                move |_| on_saved.call(quiz),
                |err| Some(capitalized(&error_text(&err))),
            ),
            None => saving.run_with(
                api::study::create_quiz(board, deck, input),
                move |quiz| on_saved.call(quiz),
                |err| Some(capitalized(&error_text(&err))),
            ),
        }
    };
    let count = questions.read().len();

    rsx! {
        form { class: "card form st-quiz-editor", onsubmit: save,
            h2 { if existing.is_some() { "Change the quiz" } else { "New quiz" } }
            label { r#for: "st-quiz-title", "Title" }
            input {
                id: "st-quiz-title",
                r#type: "text",
                value: "{title}",
                placeholder: "Chapter 3 review, Week 2 vocabulary…",
                maxlength: MAX_QUIZ_TITLE as i64,
                autofocus: existing.is_none(),
                oninput: move |event| title.set(event.value()),
            }
            ol { class: "st-questions",
                for n in 0..count {
                    QuestionFields { key: "{n}", questions, n }
                }
            }
            if count < MAX_QUIZ_QUESTIONS {
                button { class: "button button-ghost button-small st-add-question", r#type: "button",
                    onclick: move |_| questions.write().push(blank_question()),
                    Icon { paths: icon::PLUS, size: 14 }
                    "Add a question"
                }
            }
            ErrorLine { error: saving.error() }
            div { class: "st-form-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: saving.busy(),
                    if saving.busy() { "Saving…" } else if existing.is_some() { "Save changes" } else { "Save quiz" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
            }
        }
    }
}

/// Question `n` of `questions`, being written.
#[component]
fn QuestionFields(questions: Signal<Vec<QuizQuestion>>, n: usize) -> Element {
    let Some(question) = questions.read().get(n).cloned() else {
        return rsx! {};
    };
    let total = questions.read().len();
    let number = n + 1;
    let typed = question.choices.len() == 1;
    rsx! {
        li { class: "st-question-edit",
            div { class: "st-question-head",
                h3 { "Question {number}" }
                if total > 1 {
                    button {
                        class: "wk-icon-button wk-delete",
                        r#type: "button",
                        title: "Remove this question",
                        "aria-label": "Remove question {number}",
                        onclick: move |_| drop(questions.write().remove(n)),
                        Icon { paths: icon::TRASH, size: 14 }
                    }
                }
            }
            textarea {
                class: "st-field",
                rows: 2,
                value: "{question.prompt}",
                placeholder: "What to ask (Markdown: **bold**, `code`, $x^2$)",
                "aria-label": "Question {number}",
                maxlength: MAX_FRONT as i64,
                oninput: move |event| questions.write()[n].prompt = event.value(),
            }
            if question.prompt_diagram.is_some() {
                p { class: "st-hint", "It has a drawing, from its card, which is kept." }
            }
            fieldset { class: "st-choice-edit",
                legend { class: "st-hint",
                    if typed { "The answer, to be typed (add a choice for multiple choice)" } else { "Choices: pick the right one" }
                }
                for (i, choice) in question.choices.iter().cloned().enumerate() {
                    div { key: "{i}", class: "st-choice-row",
                        if !typed {
                            input {
                                r#type: "radio",
                                name: "st-q{n}-answer",
                                checked: question.answer == i,
                                "aria-label": "Choice {i + 1} is right",
                                onchange: move |_| questions.write()[n].answer = i,
                            }
                        }
                        input {
                            class: "st-field",
                            r#type: "text",
                            value: "{choice}",
                            placeholder: if typed { "The answer" } else { "A choice" },
                            "aria-label": "Choice {i + 1}",
                            maxlength: MAX_CHOICE as i64,
                            oninput: move |event| questions.write()[n].choices[i] = event.value(),
                        }
                        if question.choices.len() > 1 {
                            button {
                                class: "wk-icon-button",
                                r#type: "button",
                                title: "Remove this choice",
                                "aria-label": "Remove choice {i + 1}",
                                onclick: move |_| {
                                    let mut list = questions.write();
                                    let question = &mut list[n];
                                    question.choices.remove(i);
                                    if question.answer > i || question.answer >= question.choices.len() {
                                        question.answer = question.answer.saturating_sub(1);
                                    }
                                },
                                Icon { paths: icon::CLOSE, size: 14 }
                            }
                        }
                    }
                }
                if question.choices.len() < MAX_CHOICES {
                    button { class: "st-link-button", r#type: "button",
                        onclick: move |_| questions.write()[n].choices.push(String::new()),
                        "Add a choice"
                    }
                }
            }
            textarea {
                class: "st-field",
                rows: 1,
                value: "{question.explanation}",
                placeholder: "Why it's right, shown once answered (optional)",
                "aria-label": "Explanation for question {number}",
                maxlength: MAX_EXPLANATION as i64,
                oninput: move |event| questions.write()[n].explanation = event.value(),
            }
        }
    }
}
