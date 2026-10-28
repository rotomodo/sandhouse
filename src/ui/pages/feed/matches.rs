//! Discover's Matches view (`?view=matches`, `api::matching::my_matches`):
//! people who need what you bring and bring what you need. With few exact
//! matches, labelled sections that loosen one thing at a time follow, so
//! there's something to look at whenever anyone's around. Before the
//! match card's first four screens are done, a gate that sends you to
//! finish them, and on the other views a banner saying the same.

use dioxus::prelude::*;

use super::people::PersonCard;
use crate::{
    api,
    models::matching::{
        ranking::{Match, Matches, MatchesPage, names},
        strength::{Level, Strength},
    },
    ui::{
        Route,
        components::{LoadError, Loading},
        error_text,
    },
};

#[component]
pub(super) fn MatchesList() -> Element {
    let loaded = use_server_future(|| async { api::matching::my_matches().await.map_err(|err| error_text(&err)) })?;
    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load your matches", err } },
        Some(Ok(MatchesPage::SignedOut)) => rsx! {
            div { class: "feed-empty",
                p { "Sign in to see people who fit what you're building." }
                Link { to: Route::sign_in(), "Sign in" }
            }
        },
        Some(Ok(MatchesPage::Gate { strength, seeking_you })) => rsx! {
            Gate { strength: strength.clone(), seeking_you: *seeking_you }
        },
        Some(Ok(MatchesPage::Ready(matches))) => rsx! { Ready { matches: matches.clone() } },
    }
}

/// Not match-ready: what's waiting, and the way to finish.
#[component]
fn Gate(strength: Strength, seeking_you: i64) -> Element {
    rsx! {
        section { class: "match-gate card",
            h2 { "Finish your match card to see who fits you" }
            p {
                match seeking_you {
                    0 => "It takes about 2 minutes. Until then you're not in anyone's matches either.".to_owned(),
                    1 => "1 person is looking for what you bring. It takes about 2 minutes.".to_owned(),
                    n => format!("{n} people are looking for what you bring. It takes about 2 minutes."),
                }
            }
            StrengthBar { strength: strength.clone() }
            Link { class: "button button-primary", to: Route::Welcome {}, "Finish match signup" }
        }
    }
}

#[component]
fn Ready(matches: Matches) -> Element {
    let wanted = names(&matches.looking_for).to_lowercase();
    let post = Route::NewPost { board: String::new() };
    if matches.exact.is_empty() && matches.more.is_empty() {
        return rsx! {
            div { class: "feed-empty",
                p { "No one's looking for a match yet. Post what you're after so the first people in find you." }
                Link { to: post, "Post that you're looking for {wanted}" }
            }
        };
    }
    rsx! {
        if matches.exact.is_empty() {
            div { class: "match-none",
                p { class: "match-none-title", "No exact matches for {wanted} yet." }
                p {
                    "You might be interested in these. Or "
                    Link { to: post.clone(), "post that you're looking for {wanted}" }
                    ", so they find you."
                }
            }
        } else {
            MatchGrid { matches: matches.exact.clone(), note: None }
        }
        for section in matches.more {
            section { key: "{section.loosened:?}", class: "match-section",
                h2 { class: "match-section-title", "{section.heading}" }
                MatchGrid { matches: section.matches, note: Some("Not an exact match") }
            }
        }
    }
}

#[component]
fn MatchGrid(matches: Vec<Match>, note: Option<&'static str>) -> Element {
    rsx! {
        ul { class: "people-grid",
            for m in matches {
                PersonCard { key: "{m.person.user.id}", person: m.person, signed_in: true, reasons: m.reasons, note }
            }
        }
    }
}

/// "Match card · 3 of 5", as a bar.
#[component]
pub(crate) fn StrengthBar(strength: Strength) -> Element {
    let answered = strength.answered();
    rsx! {
        div { class: "strength",
            div { class: "strength-label",
                span { class: "strength-level strength-level-{level_slug(strength.level)}", {strength.level.label()} }
                span { "{answered} of 5 answered" }
            }
            div { class: "strength-track", role: "progressbar",
                "aria-valuemin": "0",
                "aria-valuemax": "5",
                "aria-valuenow": "{answered}",
                "aria-label": "Match card, {answered} of 5 answered",
                div { class: "strength-fill", style: "width: {answered * 20}%" }
            }
        }
    }
}

fn level_slug(level: Level) -> &'static str {
    match level {
        Level::Incomplete => "incomplete",
        Level::Basic => "basic",
        Level::MatchReady => "ready",
        Level::AllStar => "allstar",
    }
}

/// localStorage key: until when (ms since the epoch) the banner stays
/// hidden after "Not now".
const BANNER_KEY: &str = "sh-match-banner-until";
const BANNER_SNOOZE_DAYS: u32 = 7;

/// Over Posts and People, for someone signed in who isn't match-ready:
/// their profile is incomplete, and the way to finish. Loaded after the
/// page, so it never holds up the feed.
#[component]
pub(super) fn MatchBanner() -> Element {
    let mut snoozed = use_signal(|| true);
    let card = use_resource(|| async { api::matching::my_match_card().await.ok().flatten() });
    use_future(move || async move {
        let script = format!(
            "try {{ return Number(localStorage.getItem('{BANNER_KEY}') || 0) > Date.now(); }} catch {{ return false; }}"
        );
        snoozed.set(document::eval(&script).join::<bool>().await.unwrap_or(false));
    });
    let Some(Some((_, strength))) = card.read().clone() else {
        return rsx! {};
    };
    if snoozed() || strength.is_match_ready() {
        return rsx! {};
    }
    let nudge = strength.next.map(|step| step.nudge()).unwrap_or_default();
    let snooze = move |_| {
        snoozed.set(true);
        let days = BANNER_SNOOZE_DAYS;
        document::eval(&format!(
            "try {{ localStorage.setItem('{BANNER_KEY}', String(Date.now() + {days} * 864e5)); }} catch {{}}"
        ));
    };
    rsx! {
        aside { class: "match-banner", "aria-label": "Your profile",
            div { class: "match-banner-text",
                strong { "Your profile is incomplete · {strength.answered()} of 5" }
                span { "{nudge}" }
            }
            Link { class: "button button-primary", to: Route::Welcome {}, "Finish match signup" }
            button { class: "button button-ghost", r#type: "button", onclick: snooze, "Not now" }
        }
    }
}
