//! Writing a quiz (`/boards/<id>/decks/<deck>/quizzes/new`, `NewQuiz`) and
//! changing one (`/boards/<id>/decks/<deck>/quizzes/<quiz>/edit`,
//! `EditQuiz`), each a page of its own: a title, then each question's
//! prompt (Markdown), its answer (choices with the right one picked, or
//! one answer to type) and an explanation if wanted. Checked as the server
//! checks it (`QuizInput::validate`) before saving. Save stays in view at
//! the bottom however long the quiz gets.

use std::rc::Rc;

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, use_board},
    DeckCrumbs, DeckMissing, capitalized, load_deck,
    quiz::load_quiz,
};
use crate::{
    Route,
    cache::use_reloaded,
    components::{
        EmptyState, ErrorLine,
        icon::{self, Icon},
        use_mutation,
    },
    error_text, keyed,
};
use models::{
    board::Permission,
    study::{
        Deck, MAX_CHOICE, MAX_CHOICES, MAX_EXPLANATION, MAX_FRONT, MAX_QUIZ_QUESTIONS, MAX_QUIZ_TITLE, Quiz, QuizInput,
        QuizQuestion,
    },
};

#[component]
pub fn NewQuiz(id: Uuid, deck: Uuid) -> Element {
    let Some(loaded) = use_reloaded(use_reactive!(|(id, deck)| load_deck(id, deck)))? else {
        return rsx! { DeckMissing { error: None } };
    };
    match &*loaded.read() {
        Some(Ok(found)) if found.id == deck => keyed(rsx! {
            EditorPage { key: "{found.id}", deck: found.clone(), quiz: None }
        }),
        None | Some(Ok(_)) => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err.clone()) } },
    }
}

#[component]
pub fn EditQuiz(id: Uuid, deck: Uuid, quiz: Uuid) -> Element {
    let Some(loaded) = use_reloaded(use_reactive!(|(id, deck, quiz)| load_quiz(id, deck, quiz)))? else {
        return rsx! { DeckMissing { error: None } };
    };
    match &*loaded.read() {
        Some(Ok((found, saved))) if saved.id == quiz => keyed(rsx! {
            EditorPage { key: "{saved.id}", deck: found.clone(), quiz: Some(saved.clone()) }
        }),
        None | Some(Ok(_)) => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err.clone()) } },
    }
}

/// The page around the editor: `quiz` to change, or `None` for a new one.
/// Saving or cancelling goes back to the deck's quizzes.
#[component]
fn EditorPage(deck: Deck, quiz: Option<Quiz>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let can_edit = ctx.can_in(deck.space_id, Permission::Edit) && deck.trashed_at.is_none();
    let board_name = ctx.board.read().name.clone();
    let quizzes = Route::DeckQuizzes { id: board, deck: deck.id };
    let here = match &quiz {
        Some(quiz) => format!("Edit {}", quiz.title),
        None => "New quiz".to_owned(),
    };
    let via = Some(("Quizzes".to_owned(), quizzes.clone()));
    // Back to the list, in place of the editor: Back from there doesn't
    // reopen it.
    let back = {
        let quizzes = quizzes.clone();
        move || drop(navigator().replace(quizzes.clone()))
    };
    rsx! {
        document::Title { "{here} · {board_name} · SandHouse" }
        PaneHeader { DeckCrumbs { deck: deck.clone(), here: Some(here.clone()), via } }
        div { class: "bw-scroll",
            div { class: "st-page st-quiz-editor-page",
                if can_edit {
                    QuizEditor {
                        board,
                        deck: deck.id,
                        quiz,
                        on_saved: {
                            let back = back.clone();
                            move |_| back()
                        },
                        on_cancel: move |_| back(),
                    }
                } else {
                    EmptyState { icon: icon::LOCK, title: "You can't change this deck's quizzes",
                        action: rsx! { Link { class: "button button-ghost button-small", to: quizzes.clone(), "Back to the quizzes" } },
                        "Writing and changing a deck's quizzes takes a role that can edit the space, and a deck that isn't in the trash."
                    }
                }
            }
        }
    }
}

/// A question with nothing in it yet: two empty choices, the first right.
fn blank_question() -> QuizQuestion {
    QuizQuestion { choices: vec![String::new(), String::new()], ..QuizQuestion::default() }
}

/// A field to focus once it's on the page: a question's prompt, or one of
/// its choices (what was just added).
#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Prompt(usize),
    Choice(usize, usize),
}

/// The form for a quiz: `quiz` to change, or `None` for a new one on
/// `deck`. `on_saved` gets its id.
#[component]
fn QuizEditor(
    board: Uuid,
    deck: Uuid,
    quiz: Option<Quiz>,
    on_saved: EventHandler<Uuid>,
    on_cancel: EventHandler<()>,
) -> Element {
    let existing = quiz.as_ref().map(|quiz| quiz.id);
    let mut title = use_signal(|| quiz.as_ref().map(|quiz| quiz.title.clone()).unwrap_or_default());
    let mut questions =
        use_signal(|| quiz.as_ref().map_or_else(|| vec![blank_question()], |quiz| quiz.questions.clone()));
    let mut focus = use_signal(|| None::<Focus>);
    let saving = use_mutation();

    let save = move |event: FormEvent| {
        event.prevent_default();
        let input = QuizInput { title: title(), questions: questions() }.trimmed();
        if let Err(err) = input.validate() {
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
            label { r#for: "st-quiz-title", "Title" }
            input {
                id: "st-quiz-title",
                class: "st-quiz-title-field",
                r#type: "text",
                value: "{title}",
                placeholder: "Chapter 3 review, Week 2 vocabulary…",
                maxlength: MAX_QUIZ_TITLE as i64,
                autofocus: existing.is_none(),
                // Enter goes on to the first question, not Save.
                onkeydown: move |event| {
                    if event.key() == Key::Enter && !event.is_composing() {
                        event.prevent_default();
                        focus.set(Some(Focus::Prompt(0)));
                    }
                },
                oninput: move |event| title.set(event.value()),
            }
            ol { class: "st-questions",
                for n in 0..count {
                    QuestionFields { key: "{n}", questions, n, focus }
                }
            }
            if count < MAX_QUIZ_QUESTIONS {
                button { class: "st-add-question", r#type: "button",
                    onclick: move |_| {
                        questions.write().push(blank_question());
                        focus.set(Some(Focus::Prompt(count)));
                    },
                    Icon { paths: icon::PLUS, size: 16 }
                    "Add a question"
                }
            }
            // Stays at the bottom of the screen while the questions scroll.
            div { class: "st-editor-bar",
                ErrorLine { error: saving.error() }
                div { class: "st-editor-bar-row",
                    span { class: "st-hint st-editor-count",
                        if count == 1 { "1 question" } else { "{count} questions" }
                    }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
                    button { class: "button button-primary button-small", r#type: "submit", disabled: saving.busy(),
                        if saving.busy() { "Saving…" } else if existing.is_some() { "Save changes" } else { "Save quiz" }
                    }
                }
            }
        }
    }
}

/// Focuses and scrolls to a choice just mounted if it's the one `focus`
/// asks for (just added).
async fn take_focus(event: MountedEvent, mut focus: Signal<Option<Focus>>, which: Focus) {
    if *focus.peek() != Some(which) {
        return;
    }
    focus.set(None);
    let _ = event.scroll_to(ScrollBehavior::Smooth).await;
    let _ = event.set_focus(true).await;
}

/// Question `n` of `questions`, being written.
#[component]
fn QuestionFields(questions: Signal<Vec<QuizQuestion>>, n: usize, focus: Signal<Option<Focus>>) -> Element {
    // Opened by "Add an explanation"; one already written shows anyway.
    let mut explaining = use_signal(|| false);
    // The title's Enter, or "Add a question", lands on the prompt: once
    // it's asked for and the prompt is on the page, whichever comes last.
    let mut prompt_box = use_signal(|| None::<Rc<MountedData>>);
    use_effect(move || {
        if focus() != Some(Focus::Prompt(n)) {
            return;
        }
        if let Some(prompt) = prompt_box() {
            focus.set(None);
            spawn(async move {
                let _ = prompt.scroll_to(ScrollBehavior::Smooth).await;
                let _ = prompt.set_focus(true).await;
            });
        }
    });
    let Some(question) = questions.read().get(n).cloned() else {
        return rsx! {};
    };
    let total = questions.read().len();
    let number = n + 1;
    let typed = question.choices.len() == 1;
    let show_explanation = explaining() || !question.explanation.is_empty();

    rsx! {
        li { class: "st-question-edit",
            div { class: "st-question-head",
                h3 { "Question {number}" }
                div { class: "st-question-tools",
                    if total > 1 {
                        button {
                            class: "wk-icon-button st-move-up",
                            r#type: "button",
                            disabled: n == 0,
                            title: "Move up",
                            "aria-label": "Move question {number} up",
                            onclick: move |_| questions.write().swap(n, n - 1),
                            Icon { paths: icon::CHEVRON_DOWN, size: 16 }
                        }
                        button {
                            class: "wk-icon-button",
                            r#type: "button",
                            disabled: n + 1 == total,
                            title: "Move down",
                            "aria-label": "Move question {number} down",
                            onclick: move |_| questions.write().swap(n, n + 1),
                            Icon { paths: icon::CHEVRON_DOWN, size: 16 }
                        }
                        button {
                            class: "wk-icon-button wk-delete",
                            r#type: "button",
                            title: "Remove this question",
                            "aria-label": "Remove question {number}",
                            onclick: move |_| drop(questions.write().remove(n)),
                            Icon { paths: icon::TRASH, size: 16 }
                        }
                    }
                }
            }
            textarea {
                class: "st-field st-grow",
                rows: 2,
                value: "{question.prompt}",
                placeholder: "What to ask (Markdown: **bold**, `code`, $x^2$)",
                "aria-label": "Question {number}",
                maxlength: MAX_FRONT as i64,
                onmounted: move |event| prompt_box.set(Some(event.data())),
                oninput: move |event| questions.write()[n].prompt = event.value(),
            }
            if question.prompt_diagram.is_some() {
                p { class: "st-hint", "It has a drawing, from its card, which is kept." }
            }
            div { class: "st-choice-edit", role: "group", "aria-label": "The answer to question {number}",
                div { class: "st-answer-head",
                    span { class: "st-hint",
                        if typed { "The answer, to be typed" } else { "Choices: tap the circle by the right one" }
                    }
                    div { class: "st-faces", role: "radiogroup", "aria-label": "How question {number} is answered",
                        for (as_typed, label) in [(false, "Choices"), (true, "Typed")] {
                            button {
                                key: "{label}",
                                class: if typed == as_typed { "st-face st-face-on" } else { "st-face" },
                                r#type: "button",
                                role: "radio",
                                "aria-checked": typed == as_typed,
                                onclick: move |_| {
                                    let mut list = questions.write();
                                    let question = &mut list[n];
                                    if as_typed == (question.choices.len() == 1) {
                                        return;
                                    }
                                    if as_typed {
                                        // The right choice becomes the answer to type.
                                        let right = question.choices.get(question.answer).cloned().unwrap_or_default();
                                        question.choices = vec![right];
                                        question.answer = 0;
                                    } else {
                                        // The typed answer stays, as the right choice.
                                        question.choices.push(String::new());
                                        focus.set(Some(Focus::Choice(n, 1)));
                                    }
                                },
                                "{label}"
                            }
                        }
                    }
                }
                for (i, choice) in question.choices.iter().cloned().enumerate() {
                    div {
                        key: "{i}",
                        class: if !typed && question.answer == i { "st-choice-row st-choice-row-right" } else { "st-choice-row" },
                        if !typed {
                            // The whole square takes the tap, not just the circle.
                            label { class: "st-choice-pick", title: "The right answer",
                                input {
                                    r#type: "radio",
                                    name: "st-q{n}-answer",
                                    checked: question.answer == i,
                                    "aria-label": "Choice {i + 1} is right",
                                    onchange: move |_| questions.write()[n].answer = i,
                                }
                            }
                        }
                        input {
                            class: "st-field",
                            r#type: "text",
                            value: "{choice}",
                            placeholder: if typed { "The answer" } else { "Choice {i + 1}" },
                            "aria-label": if typed { "The answer to question {number}" } else { "Choice {i + 1}" },
                            maxlength: MAX_CHOICE as i64,
                            enterkeyhint: if typed || i + 1 < question.choices.len() { "done" } else { "next" },
                            onmounted: move |event| take_focus(event, focus, Focus::Choice(n, i)),
                            // Enter on the last choice adds another; it never saves.
                            onkeydown: move |event| {
                                if event.key() != Key::Enter || event.is_composing() {
                                    return;
                                }
                                event.prevent_default();
                                let len = questions.peek()[n].choices.len();
                                if !typed && i + 1 == len && len < MAX_CHOICES {
                                    questions.write()[n].choices.push(String::new());
                                    focus.set(Some(Focus::Choice(n, len)));
                                }
                            },
                            oninput: move |event| questions.write()[n].choices[i] = event.value(),
                        }
                        if !typed {
                            button {
                                class: "wk-icon-button",
                                r#type: "button",
                                // Two choices at least, or it's a typed answer.
                                disabled: question.choices.len() <= 2,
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
                                Icon { paths: icon::CLOSE, size: 16 }
                            }
                        }
                    }
                }
                if !typed && question.choices.len() < MAX_CHOICES {
                    button { class: "st-link-button st-add-choice", r#type: "button",
                        onclick: move |_| {
                            let len = questions.peek()[n].choices.len();
                            questions.write()[n].choices.push(String::new());
                            focus.set(Some(Focus::Choice(n, len)));
                        },
                        Icon { paths: icon::PLUS, size: 14 }
                        "Add a choice"
                    }
                }
            }
            if show_explanation {
                textarea {
                    class: "st-field st-grow",
                    rows: 2,
                    value: "{question.explanation}",
                    placeholder: "Why it's right, shown once answered",
                    "aria-label": "Explanation for question {number}",
                    maxlength: MAX_EXPLANATION as i64,
                    autofocus: explaining() && question.explanation.is_empty(),
                    oninput: move |event| questions.write()[n].explanation = event.value(),
                }
            } else {
                button { class: "st-link-button st-add-choice", r#type: "button",
                    onclick: move |_| explaining.set(true),
                    Icon { paths: icon::PLUS, size: 14 }
                    "Add an explanation"
                }
            }
        }
    }
}
