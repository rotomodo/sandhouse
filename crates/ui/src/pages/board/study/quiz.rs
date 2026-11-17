//! Taking a quiz on a deck:
//!
//! - `/boards/<id>/decks/<deck>/quizzes/<quiz>` (`QuizPage`): one of the
//!   deck's saved quizzes, its questions in the order written.
//! - `/boards/<id>/decks/<deck>/quiz` (`DeckQuiz`): a quick one, made from
//!   the cards as it's taken: up to ten of those you know least
//!   (`models::study::quiz`), each a front with four backs to pick from.
//!
//! Each question can be answered by picking a choice or, if you'd rather,
//! typing it (`answer_matches`: case and punctuation don't count); one with
//! a single choice is typed. The number keys pick a choice, and Enter goes
//! on once answered. Each answer says at once whether it was right, with
//! the question's explanation if it has one; the score at the end is kept
//! (`api::study::finish_quiz`) for you and the deck's progress page.
//! Quizzes don't move cards between boxes; studying does.

use chrono::Utc;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, use_board},
    DeckCrumbs, DeckMissing,
    card::CardSide,
    use_deck,
};
use crate::{
    Route,
    components::{
        EmptyState, Markdown,
        icon::{self, Icon},
        item_links::use_deck_links,
    },
    device_docs::use_doc,
    error_text, keyed,
};
use models::study::{Deck, QUIZ, QUIZ_LENGTH, Quiz, QuizInput, answer_matches, quiz};

/// A quick quiz from the deck's cards.
#[component]
pub fn DeckQuiz(id: Uuid, deck: Uuid) -> Element {
    let used = use_deck(id, deck);
    // Once your progress is in (or can't be had): it picks the cards.
    let settled = used.settled();
    match used.deck {
        Some(Ok(found)) if settled => keyed(rsx! { QuizRun { key: "{found.id}", deck: found } }),
        None | Some(Ok(_)) => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err) } },
    }
}

/// One of the deck's saved quizzes, to take.
#[component]
pub fn QuizPage(id: Uuid, deck: Uuid, quiz: Uuid) -> Element {
    let found = use_deck(id, deck).deck;
    match (found, use_quiz(id, deck, quiz)) {
        (Some(Ok(found)), Some(Ok(saved))) => keyed(rsx! {
            QuizRun { key: "{saved.id}", deck: found, quiz: saved }
        }),
        (Some(Err(err)), _) | (_, Some(Err(err))) => rsx! { DeckMissing { error: Some(err) } },
        _ => rsx! { DeckMissing { error: None } },
    }
}

/// One of the deck's quizzes, on this device: `None` while it comes,
/// `(not found?, message)` when it can't be had or isn't the deck's.
pub(super) fn use_quiz(board: Uuid, deck: Uuid, quiz: Uuid) -> Option<Result<Quiz, (bool, String)>> {
    let found = use_doc::<QuizInput>(board, quiz, &QUIZ)?;
    Some(found.and_then(|(meta, file)| {
        if meta.parent != Some(deck) {
            return Err((true, "no such quiz on this deck".into()));
        }
        Ok(Quiz {
            id: meta.id,
            deck_id: deck,
            title: file.title,
            questions: file.questions,
            updated_at: meta.updated_at,
            trashed_at: meta.trashed_at,
        })
    }))
}

/// How a question was answered.
#[derive(Clone, PartialEq)]
enum Answered {
    /// Picked choice `n`.
    Picked(usize),
    /// Typed this.
    Typed(String),
}

/// Taking a quiz: `quiz`'s questions, or, without one, a quick quiz from
/// the deck's cards.
#[component]
fn QuizRun(deck: Deck, #[props(default)] quiz: Option<Quiz>) -> Element {
    // As it was when started: changes made meanwhile wait for the next go.
    let (deck, quiz) = use_hook(|| (deck, quiz));
    let ctx = use_board();
    let board = ctx.id();
    let id = deck.id;
    let board_name = ctx.board.read().name.clone();
    let mut seed = use_signal(|| Utc::now().timestamp_millis() as u64);
    let cards = deck.cards.clone();
    use_deck_links(board, id, false, &cards);
    let saved_quiz = quiz.clone();
    let questions = use_memo(move || match &saved_quiz {
        Some(saved) => Some(saved.questions.clone()).filter(|questions| !questions.is_empty()),
        None => self::quiz(&cards, seed(), QUIZ_LENGTH),
    });
    let mut at = use_signal(|| 0usize);
    let mut answered = use_signal(|| None::<Answered>);
    let mut right = use_signal(|| 0usize);
    let mut typing = use_signal(|| false);
    let mut typed = use_signal(String::new);
    let mut saved = use_signal(|| None::<Result<(), String>>);
    let quiz_id = quiz.as_ref().map(|quiz| quiz.id);
    let name = quiz.as_ref().map_or_else(|| "Quick quiz".to_owned(), |quiz| quiz.title.clone());
    let via = quiz.is_some().then(|| ("Quizzes".to_owned(), Route::DeckQuizzes { id: board, deck: id }));
    let quizzes = Route::DeckQuizzes { id: board, deck: id };

    let Some(questions) = questions() else {
        return rsx! {
            PaneHeader { DeckCrumbs { space: deck.space_id, deck: deck.id, title: deck.title.clone(), here: Some(name.clone()), via: via.clone() } }
            div { class: "bw-scroll",
                EmptyState { icon: icon::DECK, title: "Not enough cards for a quick quiz",
                    action: rsx! { Link { class: "button button-ghost button-small", to: quizzes, "See the deck's quizzes" } },
                    "A quick quiz needs at least two cards with different answers, to have something to choose between. "
                    "You can write a quiz of your own on the deck's Quizzes page."
                }
            }
        };
    };
    let total = questions.len();
    let finished = at() >= total;

    // Marks the question answered, and whether it was right.
    let mut answer = move |how: Answered, correct: bool| {
        if answered().is_some() {
            return;
        }
        answered.set(Some(how));
        if correct {
            right += 1;
        }
    };
    let next = move |_| {
        answered.set(None);
        typed.set(String::new());
        at += 1;
        if at() >= total {
            let (correct, total) = (right() as i16, total as i16);
            spawn(async move {
                let result =
                    api::study::finish_quiz(board, id, quiz_id, correct, total).await.map_err(|err| error_text(&err));
                saved.set(Some(result));
            });
        }
    };
    let again = move |_| {
        seed.set(Utc::now().timestamp_millis() as u64);
        at.set(0);
        right.set(0);
        answered.set(None);
        typed.set(String::new());
        saved.set(None);
    };

    let body = if finished {
        let score = right();
        let verdict = match score * 100 / total.max(1) {
            100 => "Perfect.",
            80.. => "Very good.",
            50.. => "Getting there.",
            _ => "Worth another go once you've studied a bit.",
        };
        rsx! {
            div { class: "wk-empty st-finished",
                span { class: "st-score", "{score}/{total}" }
                h2 { "{verdict}" }
                match saved() {
                    None => rsx! { p { "Saving your score…" } },
                    Some(Ok(())) => rsx! { p { "Your score's saved, for you and the deck's members to see." } },
                    Some(Err(err)) => rsx! { p { class: "form-error", role: "alert", "Couldn't save your score: {err}" } },
                }
                div { class: "st-form-actions",
                    button { class: "button button-primary button-small", r#type: "button", onclick: again, "Try again" }
                    Link { class: "button button-ghost button-small", to: Route::DeckStudy { id: board, deck: id, mode: String::new() }, "Study the cards" }
                    Link { class: "button button-ghost button-small", to: quizzes, "Back to the quizzes" }
                }
            }
        }
    } else {
        let question = questions[at()].clone();
        let correct_text = question.right_answer().to_owned();
        let typed_only = question.is_typed();
        let typing_now = typing() || typed_only;
        let shown = answered();
        let number = at() + 1;
        let check_typed = {
            let correct_text = correct_text.clone();
            move |event: FormEvent| {
                event.prevent_default();
                let attempt = typed();
                if attempt.trim().is_empty() {
                    return;
                }
                let correct = answer_matches(&attempt, &correct_text);
                answer(Answered::Typed(attempt), correct);
            }
        };
        // 1 to 4 pick a choice, unless you're typing or have answered.
        let keys = {
            let count = question.choices.len();
            let right_one = question.answer;
            let open = shown.is_none() && !typing_now;
            move |event: KeyboardEvent| {
                if !open {
                    return;
                }
                let mods = event.modifiers();
                if mods.contains(Modifiers::CONTROL) || mods.contains(Modifiers::META) || mods.contains(Modifiers::ALT)
                {
                    return;
                }
                if let Some(n) = choice_for_key(&event.key(), count) {
                    event.prevent_default();
                    answer(Answered::Picked(n), n == right_one);
                }
            }
        };
        let was_right = match &shown {
            Some(Answered::Picked(n)) => Some(*n == question.answer),
            Some(Answered::Typed(attempt)) => Some(answer_matches(attempt, &correct_text)),
            None => None,
        };
        rsx! {
            // Keyed by question, so each one takes the focus as it comes up
            // and the number keys work without clicking first.
            div {
                key: "{at}",
                class: "st-session st-quiz",
                tabindex: "-1",
                onmounted: move |event| async move {
                    let _ = event.set_focus(true).await;
                },
                onkeydown: keys,
                div { class: "st-session-top",
                    span { class: "st-count", "Question {number} of {total}" }
                    span { class: "st-count", "{right} right" }
                }
                div { class: "st-bar", role: "progressbar", "aria-valuemin": 0, "aria-valuemax": total, "aria-valuenow": at(),
                    span { class: "st-bar-fill", style: "width: {at() * 100 / total}%;" }
                }
                div { class: "st-flash st-question",
                    CardSide { text: question.prompt.clone(), diagram: question.prompt_diagram.clone(), class: "st-flash-front", editor: "quiz-prompt" }
                }
                if typing_now {
                    form { class: "st-typed", onsubmit: check_typed,
                        input {
                            class: "st-field",
                            r#type: "text",
                            value: "{typed}",
                            placeholder: "Type the answer",
                            "aria-label": "Your answer",
                            autofocus: true,
                            readonly: shown.is_some(),
                            oninput: move |event| typed.set(event.value()),
                        }
                        if shown.is_none() {
                            button { class: "button button-primary button-small", r#type: "submit", "Check" }
                        }
                    }
                } else {
                    div { class: "st-choices", role: "group", "aria-label": "Choices",
                        for (n, choice) in question.choices.iter().cloned().enumerate() {
                            button {
                                key: "{at}-{n}",
                                class: choice_class(n, question.answer, shown.as_ref()),
                                r#type: "button",
                                disabled: shown.is_some(),
                                onclick: move |_| answer(Answered::Picked(n), n == question.answer),
                                span { class: "st-choice-key", "aria-hidden": "true", "{n + 1}" }
                                CardSide { text: choice, diagram: None::<models::diagram::DiagramDoc>, class: "st-choice-text" }
                            }
                        }
                    }
                    if shown.is_none() {
                        p { class: "st-keys-hint", "Press {key_range(question.choices.len())} to pick one." }
                    }
                }
                match was_right {
                    Some(true) => rsx! {
                        p { class: "st-feedback st-feedback-right", role: "status",
                            Icon { paths: icon::CHECK, size: 16 }
                            "Right!"
                        }
                    },
                    Some(false) => rsx! {
                        p { class: "st-feedback st-feedback-wrong", role: "status",
                            Icon { paths: icon::CLOSE, size: 16 }
                            "Not quite: it's "
                            CardSide { text: correct_text.clone(), diagram: None::<models::diagram::DiagramDoc>, class: "st-feedback-answer" }
                        }
                    },
                    None => rsx! {},
                }
                if shown.is_some() && !question.explanation.is_empty() {
                    div { class: "st-explanation",
                        Markdown { source: question.explanation.clone() }
                    }
                }
                div { class: "st-answers",
                    if shown.is_some() {
                        button {
                            class: "button button-primary",
                            r#type: "button",
                            onmounted: move |event| async move {
                                let _ = event.set_focus(true).await;
                            },
                            onclick: next,
                            if number == total { "See your score" } else { "Next question" }
                        }
                    } else if !typed_only {
                        button { class: "st-link-button", r#type: "button",
                            onclick: move |_| typing.toggle(),
                            if typing() { "Pick from choices instead" } else { "Type the answer instead" }
                        }
                    }
                }
            }
        }
    };

    rsx! {
        document::Title { "{name}: {deck.title} · {board_name} · SandHouse" }
        PaneHeader {
            DeckCrumbs { space: deck.space_id, deck: deck.id, title: deck.title.clone(), here: Some(name.clone()), via }
        }
        div { class: "bw-scroll", {body} }
    }
}

/// Which choice a key picks: "1" the first, up to as many as there are.
fn choice_for_key(key: &Key, count: usize) -> Option<usize> {
    let Key::Character(text) = key else {
        return None;
    };
    let digit = text.parse::<usize>().ok()?;
    (1..=count.min(9)).contains(&digit).then(|| digit - 1)
}

/// "1–4", or "1 or 2" for two choices.
fn key_range(count: usize) -> String {
    match count {
        0 | 1 => "1".to_owned(),
        2 => "1 or 2".to_owned(),
        n => format!("1–{}", n.min(9)),
    }
}

/// A choice's look: once answered, the right one green, and yours red if
/// it wasn't.
fn choice_class(n: usize, answer: usize, shown: Option<&Answered>) -> &'static str {
    match shown {
        None => "st-choice",
        Some(_) if n == answer => "st-choice st-choice-right",
        Some(Answered::Picked(picked)) if *picked == n => "st-choice st-choice-wrong",
        Some(_) => "st-choice st-choice-dim",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answered_choices_show_right_and_wrong() {
        assert_eq!(choice_class(0, 1, None), "st-choice");
        assert_eq!(choice_class(1, 1, Some(&Answered::Picked(0))), "st-choice st-choice-right");
        assert_eq!(choice_class(0, 1, Some(&Answered::Picked(0))), "st-choice st-choice-wrong");
        assert_eq!(choice_class(2, 1, Some(&Answered::Picked(0))), "st-choice st-choice-dim");
        assert_eq!(choice_class(2, 1, Some(&Answered::Typed("x".into()))), "st-choice st-choice-dim");
    }

    #[test]
    fn number_keys_pick_choices_that_are_there() {
        let key = |text: &str| Key::Character(text.into());
        assert_eq!(choice_for_key(&key("1"), 4), Some(0));
        assert_eq!(choice_for_key(&key("4"), 4), Some(3));
        assert_eq!(choice_for_key(&key("3"), 2), None);
        assert_eq!(choice_for_key(&key("0"), 4), None);
        assert_eq!(choice_for_key(&key("a"), 4), None);
        assert_eq!(choice_for_key(&Key::Named(NamedKey::Enter), 4), None);
        assert_eq!(key_range(4), "1–4");
        assert_eq!(key_range(2), "1 or 2");
    }
}
