//! The welcome screens (see `super`): how they'll use SandHouse, then the
//! Find people profile. Taps for the first two, their own words after.

use dioxus::prelude::*;

use super::Draft;
use models::{
    matching::{MatchProfile, Member},
    onboarding::Intent,
    user::{ProfileInput, User},
};

#[component]
pub(super) fn Start(draft: Draft, needs_username: bool) -> Element {
    let mut username = draft.username;
    let mut intent = draft.intent;
    let picked = intent();
    rsx! {
        if needs_username {
            label { r#for: "welcome-username", "Username" }
            input {
                id: "welcome-username",
                name: "username",
                autocomplete: "username",
                placeholder: "yourname",
                minlength: "{User::MIN_USERNAME}",
                maxlength: "{User::MAX_USERNAME}",
                "aria-describedby": "welcome-username-hint",
                value: "{username}",
                oninput: move |evt| username.set(evt.value()),
            }
            p { id: "welcome-username-hint", class: "form-hint",
                "What people see and find you by. It doesn't have to be your real name."
            }
        }
        fieldset { class: "welcome-intents",
            legend { "I'll use SandHouse…" }
            for value in Intent::ALL {
                button {
                    key: "{value.slug()}",
                    class: if picked == Some(value) { "welcome-intent welcome-intent-on" } else { "welcome-intent" },
                    r#type: "button",
                    "aria-pressed": picked == Some(value),
                    onclick: move |_| intent.set(Some(value)),
                    strong { {value.label()} }
                    span { {value.description()} }
                }
            }
        }
    }
}

#[component]
pub(super) fn Who(draft: Draft) -> Element {
    let mut card = draft.card;
    let member = card.read().member;
    let student = member == Some(Member::Student);
    rsx! {
        Chips { legend: "I'm a…",
            for value in Member::ALL {
                Chip { key: "{value.slug()}", label: value.label(), on: member == Some(value),
                    onclick: move |_| card.write().member = Some(value),
                }
            }
        }
        if student {
            div { class: "welcome-pair",
                div {
                    label { r#for: "welcome-school", "School" }
                    input {
                        id: "welcome-school",
                        placeholder: "University of Michigan",
                        maxlength: "{MatchProfile::MAX_TEXT}",
                        value: "{card.read().school}",
                        oninput: move |evt| card.write().school = evt.value(),
                    }
                }
                div {
                    label { r#for: "welcome-year", "Graduating" }
                    input {
                        id: "welcome-year",
                        r#type: "number",
                        min: "1950",
                        max: "2100",
                        placeholder: "2028",
                        value: card.read().grad_year.map(|year| year.to_string()).unwrap_or_default(),
                        oninput: move |evt| card.write().grad_year = evt.value().trim().parse().ok(),
                    }
                }
            }
        }
        label { r#for: "welcome-major", if student { "Major" } else { "Field (optional)" } }
        input {
            id: "welcome-major",
            placeholder: if student { "Computer science" } else { "Fintech, climate, game design…" },
            maxlength: "{MatchProfile::MAX_TEXT}",
            value: "{card.read().major}",
            oninput: move |evt| card.write().major = evt.value(),
        }
    }
}

#[component]
pub(super) fn Work(draft: Draft) -> Element {
    let mut card = draft.card;
    let (works_on, good_at) = {
        let read = card.read();
        (read.works_on.clone(), read.good_at.clone())
    };
    let max = MatchProfile::MAX_ANSWER;
    rsx! {
        label { r#for: "welcome-works-on", "What do you want to work on?" }
        textarea {
            id: "welcome-works-on",
            rows: "3",
            placeholder: "A climate app for my portfolio, an indie game, a startup in fintech…",
            maxlength: "{max}",
            value: "{works_on}",
            oninput: move |evt| card.write().works_on = evt.value(),
        }
        label { r#for: "welcome-good-at", "What are you good at?" }
        textarea {
            id: "welcome-good-at",
            rows: "3",
            placeholder: "Front-end code, drawing, video editing, talking to customers…",
            maxlength: "{max}",
            value: "{good_at}",
            oninput: move |evt| card.write().good_at = evt.value(),
        }
        p { class: "form-hint", "Up to {max} characters each. Shown on your Find people card." }
    }
}

#[component]
pub(super) fn About(draft: Draft) -> Element {
    let mut bio = draft.bio;
    rsx! {
        label { r#for: "welcome-bio", "About you" }
        textarea {
            id: "welcome-bio",
            name: "bio",
            rows: "4",
            placeholder: "I'm building… The best thing I've made is…",
            maxlength: "{ProfileInput::MAX_BIO}",
            value: "{bio}",
            oninput: move |evt| bio.set(evt.value()),
        }
    }
}

/// A question answered with chips.
#[component]
fn Chips(legend: String, children: Element) -> Element {
    rsx! {
        fieldset { class: "welcome-kinds",
            legend { "{legend}" }
            ul { class: "chips", {children} }
        }
    }
}

#[component]
fn Chip(label: &'static str, on: bool, onclick: EventHandler<MouseEvent>) -> Element {
    rsx! {
        li {
            button {
                class: if on { "chip chip-active" } else { "chip" },
                r#type: "button",
                "aria-pressed": on,
                onclick: move |evt| onclick.call(evt),
                "{label}"
            }
        }
    }
}
