//! A study space's Quizzes and Progress tabs (`StudySpace` has Decks and
//! Notes itself): every deck's quizzes in one list, and how you're getting
//! on with each deck, with a way into its own pages.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{super::use_board, learned_percent, menu::Copying, plural, quizzes::QuizRow};
use crate::{
    Route,
    components::{
        EmptyState, LoadError, Loading, Mutation,
        icon::{self, Icon},
    },
    error_text,
};
use models::{board::Permission, study::DeckSummary};

/// The quizzes of the space's decks, deck by deck, each a `QuizRow` as on
/// the deck's own Quizzes page. Loaded again when `version` changes (a
/// quiz was copied, maybe into one of these decks).
#[component]
pub(super) fn SpaceQuizzes(
    space: Uuid,
    decks: Vec<DeckSummary>,
    menu: Mutation,
    copying: Signal<Option<Copying>>,
    version: Signal<u32>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let can_edit = ctx.can_in(space, Permission::Edit);
    let mut quizzes = use_resource(move || async move {
        version();
        api::study::space_quizzes(board, space).await.map_err(|err| error_text(&err))
    });

    let body = match &*quizzes.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load the quizzes", err: err.clone() } },
        Some(Ok(found)) if found.is_empty() => rsx! {
            EmptyState { icon: icon::DECK, title: "No quizzes yet",
                if decks.is_empty() {
                    "Quizzes are on a deck's cards: make a deck first."
                } else {
                    "Open a deck's Quizzes to write one, import one or make one from its cards."
                }
            }
        },
        Some(Ok(found)) => {
            let groups: Vec<(DeckSummary, Vec<_>)> = decks
                .iter()
                .map(|deck| {
                    (deck.clone(), found.iter().filter(|quiz| quiz.deck_id == deck.id).cloned().collect::<Vec<_>>())
                })
                .filter(|(_, quizzes)| !quizzes.is_empty())
                .collect();
            rsx! {
                for (deck, list) in groups {
                    section { key: "{deck.id}", class: "st-section",
                        h2 {
                            Link { class: "st-group-link", to: Route::DeckQuizzes { id: board, deck: deck.id },
                                Icon { paths: icon::DECK, size: 14 }
                                "{deck.title}"
                            }
                        }
                        ul { class: "st-quiz-list",
                            for quiz in list {
                                QuizRow {
                                    key: "{quiz.id}",
                                    quiz,
                                    space,
                                    can_edit,
                                    has_menu: true,
                                    menu,
                                    copying,
                                    on_change: move |_| quizzes.restart(),
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    rsx! {
        div { class: "st-page st-space-tab", {body} }
    }
}

/// How you're getting on with the space's decks: all of them together,
/// then each, linking to its Progress page.
#[component]
pub(super) fn SpaceProgress(decks: Vec<DeckSummary>) -> Element {
    let board = use_board().id();
    let total: i64 = decks.iter().map(|deck| deck.cards).sum();
    let learned: i64 = decks.iter().map(|deck| deck.learned).sum();
    let due: i64 = decks.iter().map(|deck| deck.due).sum();
    let percent = learned_percent(learned, total);

    if total == 0 {
        return rsx! {
            div { class: "st-page st-space-tab",
                EmptyState { icon: icon::DECK, title: "Nothing to study yet",
                    "Your progress shows here once the decks have cards."
                }
            }
        };
    }
    rsx! {
        div { class: "st-page st-space-tab",
            section { class: "st-section st-you",
                h2 { "Your progress" }
                p { class: "st-you-line",
                    "Learned {learned} of {plural(total, \"card\")}"
                    if due > 0 {
                        " · "
                        span { class: "st-due", "{due} to study" }
                    }
                }
                div { class: "st-bar", title: "{learned} of {total} learned ({percent}%)",
                    span { class: "st-bar-fill", style: "width: {percent}%;" }
                }
            }
            section { class: "st-section",
                h2 { "By deck" }
                ul { class: "st-members",
                    for deck in decks {
                        li { key: "{deck.id}", class: "st-member",
                            Link { class: "st-member-who", to: Route::DeckProgress { id: board, deck: deck.id },
                                Icon { paths: icon::DECK, size: 16 }
                                span { class: "st-member-name", "{deck.title}" }
                            }
                            span { class: "st-member-stats",
                                "learned {deck.learned} of {deck.cards}"
                                if deck.due > 0 {
                                    " · "
                                    span { class: "st-due", "{deck.due} to study" }
                                }
                            }
                            span { class: "st-bar st-bar-small", title: "{learned_percent(deck.learned, deck.cards)}% learned",
                                span { class: "st-bar-fill", style: "width: {learned_percent(deck.learned, deck.cards)}%;" }
                            }
                        }
                    }
                }
            }
        }
    }
}
