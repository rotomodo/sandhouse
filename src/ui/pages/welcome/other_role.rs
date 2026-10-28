//! "Other" on the roles screen: a chip that opens a box for a role that
//! isn't listed. Once it's on, the box must be filled in to continue
//! (`missing`). "Did you mean Design?" swaps a write-in that's really a
//! listed role for the role itself, so it matches exactly.

use dioxus::prelude::*;

use super::{Draft, steps::Chip};
use crate::models::matching::{MatchProfile, Skill, write_in};

/// Which of the two questions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Brings,
    Seeks,
}

impl Side {
    fn on(self, draft: Draft) -> Signal<bool> {
        match self {
            Side::Brings => draft.brings_other_on,
            Side::Seeks => draft.seeks_other_on,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Side::Brings => "welcome-brings-other",
            Side::Seeks => "welcome-seeks-other",
        }
    }
}

/// The typed-in role on `side`.
fn text(card: &mut MatchProfile, side: Side) -> &mut String {
    match side {
        Side::Brings => &mut card.brings_other,
        Side::Seeks => &mut card.seeks_other,
    }
}

fn picked(card: &mut MatchProfile, side: Side) -> &mut Vec<Skill> {
    match side {
        Side::Brings => &mut card.brings,
        Side::Seeks => &mut card.seeks,
    }
}

/// The "Other" chip, at the end of a question's chips.
#[component]
pub(super) fn OtherChip(draft: Draft, side: Side) -> Element {
    let mut on = side.on(draft);
    let mut card = draft.card;
    rsx! {
        Chip { label: "Other", on: on(),
            onclick: move |_| {
                let now = !on();
                on.set(now);
                let mut card = card.write();
                if !now {
                    text(&mut card, side).clear();
                    return;
                }
                // It takes one of the slots.
                let roles = picked(&mut card, side);
                if roles.len() >= MatchProfile::MAX_SKILLS {
                    roles.remove(0);
                }
            },
        }
    }
}

/// The box under a question once "Other" is on.
#[component]
pub(super) fn OtherBox(draft: Draft, side: Side) -> Element {
    let mut on = side.on(draft);
    let mut card = draft.card;
    if !on() {
        return rsx! {};
    }
    let (value, suggestion) = {
        let read = card.read();
        let (value, roles) = match side {
            Side::Brings => (&read.brings_other, &read.brings),
            Side::Seeks => (&read.seeks_other, &read.seeks),
        };
        (value.clone(), write_in::suggest(value).filter(|skill| !roles.contains(skill)))
    };
    let mut use_it = move |skill: Skill| {
        let mut card = card.write();
        text(&mut card, side).clear();
        let roles = picked(&mut card, side);
        if roles.len() >= MatchProfile::MAX_SKILLS {
            roles.remove(0);
        }
        roles.push(skill);
        on.set(false);
    };
    rsx! {
        div { class: "welcome-other",
            label { r#for: side.id(), "Other role" }
            input {
                id: side.id(),
                required: true,
                maxlength: "{write_in::MAX_LEN}",
                placeholder: "Video editing, hardware, legal…",
                value: "{value}",
                oninput: move |evt| *text(&mut card.write(), side) = evt.value(),
            }
            if let Some(skill) = suggestion {
                p { class: "form-hint welcome-other-hint",
                    "Did you mean {skill.label()}? "
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| use_it(skill), "Use {skill.label()}" }
                }
            } else {
                p { class: "form-hint welcome-other-hint", "A word or a few. We'll match it with people who typed the same." }
            }
        }
    }
}

/// Why the roles screen can't continue yet: "Other" is on with nothing
/// typed in.
pub(super) fn missing(draft: Draft) -> Option<String> {
    let card = draft.card.read();
    if (draft.brings_other_on)() && card.brings_other.trim().is_empty() {
        return Some("Type the role you bring, or untick Other.".into());
    }
    if (draft.seeks_other_on)() && card.seeks_other.trim().is_empty() {
        return Some("Type the role you're looking for, or untick Other.".into());
    }
    None
}
