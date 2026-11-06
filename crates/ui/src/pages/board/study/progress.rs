//! `/boards/<id>/decks/<deck>/progress`: how you're getting on with a
//! deck (cards seen and learned, how many sit in each box, starting over)
//! and how everyone else on the board is: what they've learned and their
//! latest quiz. The deck's header links here, beside studying and its
//! quizzes.

use chrono::Utc;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    super::{PaneHeader, pages_space::when_edited, refresh::use_refreshed, use_board},
    DeckCrumbs, DeckMissing, box_title, due_in, learned_percent, load_deck,
};
use crate::{
    Route,
    cache::{Key as CacheKey, use_cached},
    components::{
        Avatar, ConfirmAction, EmptyState, ErrorLine, ago,
        icon::{self, Icon},
        use_mutation,
    },
    keyed,
};
use models::study::{Card, Deck, MemberProgress, TOP_BOX};

#[component]
pub fn DeckProgress(id: Uuid, deck: Uuid) -> Element {
    // The deck page's copy: seen before, shown at once and fetched again.
    let loaded = use_cached((id, deck), |(_, deck)| CacheKey::Deck(*deck), |_| true, |(id, deck)| load_deck(id, deck))?;
    let shown = use_refreshed(&loaded, (id, deck), |(gone, _)| *gone, |(id, deck)| load_deck(id, deck));
    let refresh = shown.refresh;
    match &shown.result {
        Some(Ok(found)) if found.id == deck => keyed(rsx! {
            ProgressView { key: "{found.id}", deck: found.clone(), on_reload: move |_| refresh.restart() }
        }),
        None | Some(Ok(_)) => rsx! { DeckMissing { error: None } },
        Some(Err(err)) => rsx! { DeckMissing { error: Some(err.clone()) } },
    }
}

#[component]
fn ProgressView(deck: Deck, on_reload: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let board_name = ctx.board.read().name.clone();
    let total = deck.cards.len();
    let trashed = deck.trashed_at.is_some();

    rsx! {
        document::Title { "Progress: {deck.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                Link { class: "button button-ghost button-small", to: Route::DeckPage { id: board, deck: deck.id }, "Back to the cards" }
            },
            DeckCrumbs { deck: deck.clone(), here: Some("Progress".to_owned()) }
        }
        div { class: "bw-scroll",
            div { class: "st-page",
                if total == 0 {
                    EmptyState { icon: icon::DECK, title: "No cards to study yet",
                        action: rsx! { Link { class: "button button-ghost button-small", to: Route::DeckPage { id: board, deck: deck.id }, "Add cards" } },
                        "Your progress, and everyone else's, shows here once the deck has cards and someone has studied them."
                    }
                } else {
                    YourProgress { cards: deck.cards.clone(), deck: deck.id, can_reset: !trashed, on_reset: move |_| on_reload.call(()) }
                    section { class: "st-section",
                        h2 { "How everyone's doing" }
                        if deck.members.is_empty() {
                            p { class: "st-hint", "No one has studied this deck or taken a quiz on it yet." }
                        } else {
                            ul { class: "st-members",
                                for member in deck.members.clone() {
                                    MemberRow { key: "{member.user.id}", member, total }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// How you're getting on: how many cards you've seen and learned, how
/// many sit in each box, and starting over.
#[component]
fn YourProgress(cards: Vec<Card>, deck: Uuid, can_reset: bool, on_reset: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let reset = use_mutation();
    let total = cards.len() as i64;
    let seen = cards.iter().filter(|card| card.progress.is_some()).count() as i64;
    let learned = cards.iter().filter(|card| card.progress.is_some_and(|p| p.box_ >= TOP_BOX)).count() as i64;
    let boxes: Vec<(i16, usize)> = (1..=TOP_BOX)
        .map(|box_| (box_, cards.iter().filter(|card| card.progress.is_some_and(|p| p.box_ == box_)).count()))
        .collect();
    let unseen = (total - seen) as usize;
    let next_due = cards.iter().filter_map(|card| card.progress.map(|p| p.due_at)).filter(|at| *at > Utc::now()).min();
    let due_now = cards.iter().filter(|card| card.is_due(Utc::now())).count();
    let percent = learned_percent(learned, total);

    rsx! {
        section { class: "st-section st-you",
            h2 { "Your progress" }
            p { class: "st-you-line",
                if seen == 0 {
                    "You haven't studied this deck yet."
                } else {
                    "Seen {seen} of {total} · learned {learned}"
                    if due_now > 0 {
                        " · "
                        span { class: "st-due", "{due_now} to study now" }
                    } else if let Some(at) = next_due {
                        " · next due {due_in(at)}"
                    }
                }
            }
            div { class: "st-bar", title: "{learned} of {total} learned ({percent}%)",
                span { class: "st-bar-fill", style: "width: {percent}%;" }
            }
            if seen > 0 {
                div { class: "st-boxes", "aria-label": "Cards in each box",
                    span { class: "st-box st-box-new", title: "Not studied yet",
                        strong { "{unseen}" }
                        span { "new" }
                    }
                    for (box_, count) in boxes {
                        span { key: "{box_}", class: "st-box st-box-{box_}", title: "{box_title(box_)}",
                            strong { "{count}" }
                            span { if box_ == TOP_BOX { "learned" } else { "box {box_}" } }
                        }
                    }
                }
                if can_reset {
                    div { class: "st-you-actions",
                        ConfirmAction {
                            mutation: reset,
                            prompt: if cards.iter().any(|card| card.from.is_some()) {
                                "Forget your progress on every card here, those in its included decks too?"
                            } else {
                                "Forget your progress on every card here?"
                            },
                            label: "Start over",
                            on_confirm: move |_| reset.run_as("start over", api::study::reset_progress(board, deck), move |()| on_reset.call(())),
                            Icon { paths: icon::RESTORE, size: 14 }
                            "Start over"
                        }
                    }
                }
            }
            ErrorLine { error: reset.error() }
        }
    }
}

/// One member who's studied the deck: how far they've got.
#[component]
fn MemberRow(member: MemberProgress, total: usize) -> Element {
    let name = member.user.display_name().to_owned();
    let percent = learned_percent(member.learned, total as i64);
    rsx! {
        li { class: "st-member",
            Link { class: "st-member-who", to: Route::Profile { handle: member.user.handle() },
                Avatar { user_id: member.user.id, url: member.user.avatar_url.clone(), size: 28 }
                span { class: "st-member-name", "{name}" }
            }
            span { class: "st-member-stats",
                "learned {member.learned} of {total}"
                if let Some((right, out_of)) = member.last_quiz { " · quiz {right}/{out_of}" }
                if let Some(at) = member.last_studied { " · {when_edited(&ago(at))}" }
            }
            span { class: "st-bar st-bar-small", title: "{percent}% learned",
                span { class: "st-bar-fill", style: "width: {percent}%;" }
            }
        }
    }
}
