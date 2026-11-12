//! `/boards/<id>/decks/<deck>/quizzes`: a deck's saved quizzes, to take or
//! change, and, from each one's ⋯ (or right-clicking it), to rename, copy
//! to another deck or move to the trash; and, in the New quiz dialog
//! (`NEW_QUIZ`), the ways to add one: writing it on a page of its own
//! (`quiz_edit::NewQuiz`), importing it (pasted text or JSON,
//! `models::study::parse_quiz`), making it from the deck's cards, or
//! copying a prompt for an assistant to write one over MCP (a `.squiz`
//! file). A quick quiz from the cards, made as it's taken, is a
//! link away.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, pages_space::when_edited, use_board},
    DeckCrumbs, DeckMissing, capitalized,
    menu::{CopyDialog, Copying, StudyMenu, Thing, open_study_menu, start_copy},
    plural, quiz_summary, use_deck,
};
use crate::{
    Route,
    components::{
        EmptyState, ErrorLine, Mutation, PopoverDialog, TitleField, ago,
        icon::{self, Icon},
        popover, use_mutation,
    },
    device_docs::{DeviceDocs, use_device_docs},
    keyed,
};
use models::{
    board::Permission,
    space_doc::Kind,
    study::{
        Deck, GENERATED_QUIZ_LENGTH, IMPORTED_QUIZ_TITLE, MAX_QUIZ_QUESTIONS, MAX_QUIZ_TITLE, QUIZ, QuizInput,
        QuizSummary, parse_quiz, quiz,
    },
};

#[component]
pub fn DeckQuizzes(id: Uuid, deck: Uuid) -> Element {
    let used = use_deck(id, deck);
    let docs = use_device_docs();
    let records = used.records.read().clone().flatten();
    let scores = records.as_ref().map_or(&[][..], |records| &records.quizzes[..]);
    let mut quizzes: Vec<_> = docs
        .metas(id)
        .into_iter()
        .filter(|meta| meta.parent == Some(deck) && meta.kind == QUIZ.name() && meta.trashed_at.is_none())
        .collect();
    quizzes.sort_by_key(|meta| meta.position);
    let quizzes: Vec<QuizSummary> = quizzes.iter().map(|meta| quiz_summary(meta, scores)).collect();
    match used.deck {
        Some(Ok(found)) => keyed(rsx! { QuizzesView { key: "{found.id}", deck: found, quizzes } }),
        None => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err) } },
    }
}

/// Saves `quiz` on `deck`, here: its id.
pub(super) fn add_quiz(docs: DeviceDocs, board: Uuid, deck: &Deck, quiz: QuizInput) -> Result<Uuid, String> {
    let value = serde_json::to_value(quiz).map_err(|err| err.to_string())?;
    docs.create(board, deck.space_id, Some(deck.id), &QUIZ, &value)
}

/// The New quiz dialog: the ways to add one, from the header's New quiz
/// and the empty list's.
const NEW_QUIZ: &str = "st-new-quiz";

#[component]
fn QuizzesView(deck: Deck, quizzes: Vec<QuizSummary>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let id = deck.id;
    let board_name = ctx.board.read().name.clone();
    let trashed = deck.trashed_at.is_some();
    let can_edit = ctx.can_in(deck.space_id, Permission::Edit) && !trashed;
    // The quizzes' ⋯: what goes wrong, what's being copied, and what was.
    let menu = use_mutation();
    let copying = use_signal(|| None::<Copying>);
    let mut copied = use_signal(|| None::<String>);
    // Importing one: its form, open above the list.
    let mut importing = use_signal(|| false);
    let generating = use_mutation();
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
    let most = usable.clamp(1, MAX_QUIZ_QUESTIONS);
    // As typed: checked when the quiz is made.
    let mut length = use_signal(move || GENERATED_QUIZ_LENGTH.min(most).to_string());

    // Made the same for everyone: no one's progress picks the cards.
    let fresh: Vec<_> = deck.cards.iter().map(|card| models::study::Card { progress: None, ..card.clone() }).collect();
    let made_title = match quizzes.len() {
        0 => format!("{} quiz", deck.title),
        n => format!("{} quiz {}", deck.title, n + 1),
    };
    let made_title: String = made_title.chars().take(MAX_QUIZ_TITLE).collect();
    let in_deck = deck.clone();
    let generate = use_callback(move |()| {
        let Some(n) = length.peek().trim().parse::<usize>().ok().filter(|n| (1..=most).contains(n)) else {
            generating.fail(format!("Pick between 1 and {most} questions."));
            return;
        };
        let seed = chrono::Utc::now().timestamp_millis() as u64;
        let Some(questions) = quiz(&fresh, seed, n) else {
            return generating.fail("It needs at least two cards with different answers on their backs.");
        };
        match add_quiz(docs, board, &in_deck, QuizInput { title: made_title.clone(), questions }) {
            Ok(quiz) => {
                popover::hide(NEW_QUIZ);
                navigator().push(Route::QuizPage { id: board, deck: id, quiz });
            }
            Err(err) => generating.fail(capitalized(&err)),
        }
    });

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
                    button { class: "button button-primary button-small", r#type: "button", "popovertarget": NEW_QUIZ,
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
                    if importing() {
                        ImportQuiz {
                            deck: deck.clone(),
                            on_imported: move |_| importing.set(false),
                            on_cancel: move |_| importing.set(false),
                        }
                    }
                }
                section { class: "st-section",
                    h2 { "Quizzes" }
                    ErrorLine { error: menu.error(), class: "form-error st-card-error" }
                    if let Some(done) = copied() {
                        p { class: "st-hint st-copied", role: "status", "{done}" }
                    }
                    if quizzes.is_empty() {
                        EmptyState {
                            icon: icon::DECK,
                            title: "No quizzes yet",
                            action: can_edit.then(|| rsx! {
                                button { class: "button button-primary st-new-quiz-button", r#type: "button", "popovertarget": NEW_QUIZ,
                                    Icon { paths: icon::PLUS, size: 16 }
                                    "New quiz"
                                }
                            }),
                            if can_edit {
                                "Write one, import one or make one from the cards. Everyone on the board can take it."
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
                                }
                            }
                        }
                    }
                }
            }
        }
        if can_edit {
            PopoverDialog { id: NEW_QUIZ, class: "st-new-quiz", title: "New quiz",
                div { class: "st-quiz-ways",
                    button {
                        class: "st-way st-way-click",
                        r#type: "button",
                        onclick: move |_| {
                            popover::hide(NEW_QUIZ);
                            navigator().push(Route::NewQuiz { id: board, deck: id });
                        },
                        Icon { paths: icon::PENCIL, size: 18 }
                        strong { "Write a quiz" }
                        span { class: "st-hint", "Your own questions, multiple choice or typed answers, with explanations." }
                    }
                    button {
                        class: "st-way st-way-click",
                        r#type: "button",
                        onclick: move |_| {
                            popover::hide(NEW_QUIZ);
                            importing.set(true);
                        },
                        Icon { paths: icon::UPLOAD, size: 18 }
                        strong { "Import a quiz" }
                        span { class: "st-hint", "Paste one written elsewhere, as text or JSON." }
                    }
                    if can_generate {
                        div {
                            class: "st-way st-way-click",
                            role: "button",
                            tabindex: 0,

                            onclick: move |_| generate(()),
                            onkeydown: move |event| {
                                if matches!(event.key(), Key::Named(NamedKey::Enter)) || event.key() == Key::Character(" ".into()) {
                                    event.prevent_default();
                                    generate(());
                                }
                            },
                            Icon { paths: icon::DECK, size: 18 }
                            strong { "Make one from the cards" }
                            span { class: "st-hint",
                                "Each card's front, with its back among others' to choose from."
                            }
                            // Typing here doesn't make the quiz; Enter does.
                            div { class: "st-way-row",
                                onclick: move |event| event.stop_propagation(),
                                label { class: "st-hint", r#for: "st-gen-length", "Questions" }
                                input {
                                    id: "st-gen-length",
                                    class: "st-field st-gen-length",
                                    r#type: "number",
                                    min: 1,
                                    max: most as i64,
                                    value: "{length}",
                                    oninput: move |event| length.set(event.value()),
                                    onkeydown: move |event| {
                                        event.stop_propagation();
                                        if matches!(event.key(), Key::Named(NamedKey::Enter)) {
                                            event.prevent_default();
                                            generate(());
                                        }
                                    },
                                }
                                span { class: "st-hint", "of {most}" }
                            }
                            ErrorLine { error: generating.error() }
                        }
                    } else {
                        div { class: "st-way",
                            Icon { paths: icon::DECK, size: 18 }
                            strong { "Make one from the cards" }
                            span { class: "st-hint", "Needs at least two cards with different answers on their backs." }
                        }
                    }
                    AssistantWay { deck: deck.title.clone() }
                }
            }
        }
        CopyDialog { copying, on_copied: move |done| copied.set(Some(done)) }
    }
}

/// Having an assistant write a quiz: copies a prompt to give it, with a
/// ? to the guide to connecting one.
#[component]
fn AssistantWay(deck: String) -> Element {
    let board_name = use_board().board.read().name.clone();
    // Whether the prompt was copied, once it's tried.
    let mut copied = use_signal(|| None::<bool>);
    let prompt = format!(
        "Write a quiz on the deck “{deck}” on my SandHouse board “{board_name}”. Read its cards and the notes beside it first."
    );
    let copy = move |_| {
        let prompt = prompt.clone();
        spawn(async move {
            let eval = document::eval(
                "const text = await dioxus.recv();
                 try { await navigator.clipboard.writeText(text); return true; } catch (err) { return false; }",
            );
            let ok = eval.send(prompt).is_ok() && eval.join::<bool>().await.unwrap_or(false);
            copied.set(Some(ok));
        });
    };
    rsx! {
        div { class: "st-way-wrap",
            button { class: "st-way st-way-click", r#type: "button", onclick: copy,
                Icon { paths: icon::PLUG, size: 18 }
                strong { "Have an assistant write one" }
                span { class: "st-hint", role: "status",
                    match copied() {
                        None => "Copies a prompt to give it.",
                        Some(true) => "Copied: paste it to your assistant.",
                        Some(false) => "Couldn't copy it. Ask your assistant to write a quiz on this deck.",
                    }
                }
            }
            Link {
                class: "st-help",
                to: Route::DocsArticle { slug: "connect-an-assistant".into() },
                title: "How to connect an assistant",
                "aria-label": "How to connect an assistant",
                "?"
            }
        }
    }
}

/// One saved quiz in the list: what it is, your last score, and ways in.
/// Its title and what's under it are one link to take it; its ⋯
/// (`StudyMenu`, also on right-clicking it) renames it in place, copies
/// it to another deck or moves it to the trash.
#[component]
pub(super) fn QuizRow(
    quiz: QuizSummary,
    space: Uuid,
    can_edit: bool,
    has_menu: bool,
    menu: Mutation,
    copying: Signal<Option<Copying>>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let (deck, id) = (quiz.deck_id, quiz.id);
    let thing = Thing::Quiz { id, deck };
    let mut renaming = use_signal(|| false);
    let title = quiz.title.clone();
    let rename = move |next: Option<String>| {
        renaming.set(false);
        let Some(next) = next else { return };
        if let Err(err) = docs.change::<QuizInput, _>(board, id, |quiz| quiz.title = next) {
            menu.fail(format!("Couldn't rename it: {err}"));
        }
    };
    let about = rsx! {
        if renaming() {
            TitleField { title: title.clone(), label: "Quiz title", max: MAX_QUIZ_TITLE, class: "dg-title-input st-rename", on_done: rename }
        } else {
            span { class: "st-quiz-title", "{title}" }
        }
        span { class: "st-hint",
            "{plural(quiz.questions, \"question\")}"
            if let Some(by) = quiz.created_by.and_then(|user| ctx.member_name(user)) { " · by {by}" }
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
                            on_trashed: move |_| docs.refresh(board),
                        }
                    }
                }
            }
        }
    }
}

/// Importing a quiz: pasted text or JSON, checked as it's typed.
#[component]
fn ImportQuiz(deck: Deck, on_imported: EventHandler<()>, on_cancel: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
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
        let added = parse_quiz(&pasted(), IMPORTED_QUIZ_TITLE).and_then(|quiz| add_quiz(docs, board, &deck, quiz));
        match added {
            Ok(_) => on_imported.call(()),
            Err(err) => importing.fail(capitalized(&err)),
        }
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
                button { class: "button button-primary button-small", r#type: "submit", disabled: parsed.is_err(), "Import it" }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
                span { class: "st-hint", role: "status", "{ready}" }
            }
        }
    }
}
