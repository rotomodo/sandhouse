//! The match card's first four screens (see `super`): taps, not typing,
//! apart from a student's school and major.

use dioxus::prelude::*;

use super::{
    Draft,
    other_role::{OtherBox, OtherChip, Side},
};
use crate::models::{
    matching::{Ambition, Goal, Hours, MatchProfile, Member, Skill, Stage, strength::wants_partners},
    user::User,
};

#[component]
pub(super) fn Who(draft: Draft, needs_username: bool) -> Element {
    let mut card = draft.card;
    let mut username = draft.username;
    let member = card.read().member;
    let student = member == Some(Member::Student);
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
pub(super) fn Goals(draft: Draft) -> Element {
    let mut card = draft.card;
    let goals = card.read().goals.clone();
    rsx! {
        Chips { legend: "I'm here to…",
            for value in Goal::ALL {
                Chip { key: "{value.slug()}", label: value.label(), on: goals.contains(&value),
                    onclick: move |_| toggle(&mut card.write().goals, value, Goal::ALL.len()),
                }
            }
        }
    }
}

#[component]
pub(super) fn Roles(draft: Draft) -> Element {
    let mut card = draft.card;
    let (brings, seeks, partners) = {
        let read = card.read();
        (read.brings.clone(), read.seeks.clone(), wants_partners(&read))
    };
    let max = MatchProfile::MAX_SKILLS;
    // "Other" takes one of the slots.
    let listed = |other_on: Signal<bool>| max - usize::from(other_on());
    let (brings_max, seeks_max) = (listed(draft.brings_other_on), listed(draft.seeks_other_on));
    rsx! {
        Chips { legend: "I bring… (up to {max})",
            for value in Skill::ALL {
                Chip { key: "{value.slug()}", label: value.label(), on: brings.contains(&value),
                    onclick: move |_| toggle(&mut card.write().brings, value, brings_max),
                }
            }
            OtherChip { draft, side: Side::Brings }
        }
        OtherBox { draft, side: Side::Brings }
        Chips { legend: if partners { format!("I'm looking for… (up to {max})") } else { format!("I'm looking for… (optional, up to {max})") },
            for value in Skill::ALL {
                Chip { key: "{value.slug()}", label: value.label(), on: seeks.contains(&value),
                    onclick: move |_| toggle(&mut card.write().seeks, value, seeks_max),
                }
            }
            OtherChip { draft, side: Side::Seeks }
        }
        OtherBox { draft, side: Side::Seeks }
    }
}

#[component]
pub(super) fn TimeAndStage(draft: Draft) -> Element {
    let mut card = draft.card;
    let (hours, stage, ambition) = {
        let read = card.read();
        (read.hours, read.stage, read.ambition)
    };
    rsx! {
        Chips { legend: "Time I can give",
            for value in Hours::ALL {
                Chip { key: "{value.slug()}", label: value.label(), on: hours == Some(value),
                    onclick: move |_| card.write().hours = Some(value),
                }
            }
        }
        Chips { legend: "Stage I want to work on",
            for value in Stage::ALL {
                Chip { key: "{value.slug()}", label: value.label(), on: stage == Some(value),
                    onclick: move |_| card.write().stage = Some(value),
                }
            }
        }
        Chips { legend: "I want it to become…",
            for value in Ambition::ALL {
                Chip { key: "{value.slug()}", label: value.label(), on: ambition == Some(value),
                    onclick: move |_| card.write().ambition = Some(value),
                }
            }
        }
    }
}

/// A question answered with chips.
#[component]
pub(super) fn Chips(legend: String, children: Element) -> Element {
    rsx! {
        fieldset { class: "welcome-kinds",
            legend { "{legend}" }
            ul { class: "chips", {children} }
        }
    }
}

#[component]
pub(super) fn Chip(label: &'static str, on: bool, onclick: EventHandler<MouseEvent>) -> Element {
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

/// Adds `value`, or takes it out if it's there; past `max`, the oldest
/// pick makes way (with `max` 0, nothing is added).
fn toggle<T: PartialEq + Copy>(picked: &mut Vec<T>, value: T, max: usize) {
    if let Some(i) = picked.iter().position(|v| *v == value) {
        picked.remove(i);
        return;
    }
    while !picked.is_empty() && picked.len() >= max {
        picked.remove(0);
    }
    if max > 0 {
        picked.push(value);
    }
}
