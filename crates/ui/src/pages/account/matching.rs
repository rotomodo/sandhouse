//! The Find people section (`/account/matching`): how you said you'd use
//! SandHouse, whether you're shown in Find people, who you want to see
//! there (`MatchFilters`), the Verified student badge, and the way back to
//! your profile's answers.

use dioxus::prelude::*;

use models::{
    matching::{Member, MyProfile, filters::MatchFilters},
    onboarding::Intent,
};
use crate::{
    Route,
    components::{DropdownField, DropdownItem, ErrorLine, LoadError, Loading, use_mutation},
    error_text,
};

#[component]
pub fn MatchSettings() -> Element {
    let loaded = use_resource(|| async {
        let mine = api::matching::my_match_card().await.map_err(|err| error_text(&err))?;
        let filters = api::matching::my_match_filters().await.map_err(|err| error_text(&err))?;
        Ok::<_, String>((mine, filters))
    });
    let body = match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load your Find people settings", err } },
        Some(Ok((None, _))) => rsx! {},
        Some(Ok((Some(mine), (filters, verified)))) => rsx! {
            IntentForm { intent: mine.intent }
            Link { class: "button button-ghost", to: Route::Welcome { notice: String::new() },
                if mine.card.is_ready() { "Change your answers" } else { "Set up your profile" }
            }
            MatchForm { mine: mine.clone(), filters: *filters, verified: *verified }
        },
    };
    rsx! {
        header { class: "account-section-head",
            h1 { "Find people" }
            p { "Whether you're in Find people on Discover, and who you want to see there." }
        }
        section { class: "card match-settings", {body} }
    }
}

/// "How will you use SandHouse?", the welcome page's first question. Only
/// people here to find others are reminded to finish their profile.
#[component]
fn IntentForm(intent: Option<Intent>) -> Element {
    let mut picked = use_signal(|| intent);
    let save = use_mutation();
    rsx! {
        p { class: "match-field-label", "I use SandHouse…" }
        DropdownField { id: "match-intent", label: "How you use SandHouse", text: picked().map(|intent| intent.label().to_string()),
            for value in Intent::ALL {
                DropdownItem { key: "{value.slug()}", selected: picked() == Some(value),
                    onclick: move |_| {
                        if picked() != Some(value) && !save.busy() {
                            save.run(api::matching::set_intent(value), move |_| picked.set(Some(value)));
                        }
                    },
                    span { class: "dropdown-item-text", {value.label()} }
                }
            }
        }
        ErrorLine { error: save.error() }
    }
}

#[component]
fn MatchForm(mine: MyProfile, filters: MatchFilters, verified: bool) -> Element {
    let card = mine.card;
    let mut open = use_signal(|| card.open_to_partner);
    let mut draft = use_signal(|| filters);
    let mut saved = use_signal(|| false);
    let save = use_mutation();
    let student = card.member == Some(Member::Student);
    let school = card.school.clone();
    let has_school = !school.is_empty();

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        let filters = draft();
        if let Err(err) = filters.validate() {
            save.fail(err);
            return;
        }
        saved.set(false);
        save.run(api::matching::save_match_filters(filters, open()), move |_| saved.set(true));
    };

    let current = draft();
    rsx! {
        form { class: "form match-settings-form", onsubmit: submit,
            label { class: "match-check",
                input { r#type: "checkbox", checked: open(), onchange: move |evt| open.set(evt.checked()) }
                span {
                    strong { "Show me in Find people" }
                    if !card.is_listed() {
                        " (once your profile is set up)"
                    }
                }
            }

            h2 { "Who you want to see" }
            p { class: "form-hint", "These leave people out of your Find people list." }
            label { class: "match-check",
                input { r#type: "checkbox", checked: current.verified_only,
                    onchange: move |evt| draft.write().verified_only = evt.checked(),
                }
                span { "Only verified students (a confirmed .edu email)" }
            }
            label { class: "match-check",
                input { r#type: "checkbox", checked: current.same_school_only, disabled: !has_school,
                    onchange: move |evt| draft.write().same_school_only = evt.checked(),
                }
                span {
                    if has_school { "Only people at {school}" } else { "Only people at my school (add your school to your profile first)" }
                }
            }
            p { class: "match-field-label", "Time zones" }
            DropdownField { id: "match-gap", label: "Time zones", text: Some(gap_text(current.max_gap_hours)),
                for gap in std::iter::once(None).chain(MatchFilters::GAPS.into_iter().map(Some)) {
                    DropdownItem { key: "{gap:?}", selected: current.max_gap_hours == gap,
                        onclick: move |_| draft.write().max_gap_hours = gap,
                        span { class: "dropdown-item-text", {gap_text(gap)} }
                    }
                }
            }

            h2 { "Verified student" }
            if verified {
                p { class: "match-verified", "✓ You're a verified student. People see the badge on your card." }
            } else if student {
                p { class: "form-hint", "Change your email to your school's .edu address under " Link { to: Route::AccountInfo { notice: String::new() }, "Account" } " and confirm it, and you'll get a Verified student badge." }
            } else {
                p { class: "form-hint", "Students with a confirmed .edu email get a Verified student badge." }
            }

            ErrorLine { error: save.error() }
            div { class: "match-settings-actions",
                button { class: "button button-primary", r#type: "submit", disabled: save.busy(),
                    if save.busy() { "Saving…" } else { "Save" }
                }
                if saved() {
                    span { class: "form-hint", role: "status", "Saved." }
                }
            }
        }
    }
}

/// What the Time zones field says for a largest gap of `gap` hours.
fn gap_text(gap: Option<i16>) -> String {
    match gap {
        None => "Any time zone".into(),
        Some(0) => "My time zone only".into(),
        Some(gap) => format!("Within {gap} hours of me"),
    }
}
