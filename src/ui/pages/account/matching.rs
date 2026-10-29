//! The Matching section (`/account/matching`): whether you're open to
//! partners, who you want in your matches (`MatchFilters`), the Verified
//! student badge, and the way back to your match card's answers.

use dioxus::prelude::*;

use crate::{
    api,
    models::matching::{Hours, MatchProfile, Member, filters::MatchFilters},
    ui::{
        Route,
        components::{ErrorLine, LoadError, Loading, StrengthBar, use_mutation},
        error_text,
    },
};

#[component]
pub fn MatchSettings() -> Element {
    let loaded = use_resource(|| async {
        let card = api::matching::my_match_card().await.map_err(|err| error_text(&err))?;
        let filters = api::matching::my_match_filters().await.map_err(|err| error_text(&err))?;
        Ok::<_, String>((card, filters))
    });
    let body = match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load your match settings", err } },
        Some(Ok((None, _))) => rsx! {},
        Some(Ok((Some((card, strength)), (filters, verified)))) => rsx! {
            StrengthBar { strength: strength.clone() }
            Link { class: "button button-ghost", to: Route::Welcome { notice: String::new() },
                if strength.next.is_some() { "Finish match signup" } else { "Change your answers" }
            }
            MatchForm { card: card.clone(), filters: *filters, verified: *verified }
        },
    };
    rsx! {
        header { class: "account-section-head",
            h1 { "Matching" }
            p { "Who you want in Your matches on Discover, and whether you're in other people's." }
        }
        section { class: "card match-settings", {body} }
    }
}

#[component]
fn MatchForm(card: MatchProfile, filters: MatchFilters, verified: bool) -> Element {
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
        let card = MatchProfile { open_to_partner: open(), ..card.clone() };
        save.run(
            async move {
                api::matching::save_match_filters(filters).await?;
                api::matching::save_match_card(card).await
            },
            move |_| saved.set(true),
        );
    };

    let current = draft();
    rsx! {
        form { class: "form match-settings-form", onsubmit: submit,
            label { class: "match-check",
                input { r#type: "checkbox", checked: open(), onchange: move |evt| open.set(evt.checked()) }
                span { strong { "Open to partner" } " Show me in other people's matches." }
            }

            h2 { "Who you want to see" }
            p { class: "form-hint", "These narrow your exact matches. People outside your hours and time zone still show further down, marked as not an exact match." }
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
                    if has_school { "Only people at {school}" } else { "Only people at my school (add your school to your match card first)" }
                }
            }
            label { r#for: "match-gap", "Time zones" }
            select { id: "match-gap",
                onchange: move |evt| draft.write().max_gap_hours = evt.value().parse().ok(),
                option { value: "", selected: current.max_gap_hours.is_none(), "Within 4 hours of me (the default)" }
                for gap in MatchFilters::GAPS {
                    option { value: "{gap}", selected: current.max_gap_hours == Some(gap),
                        if gap == 0 { "My time zone only" } else { "Within {gap} hours of me" }
                    }
                }
            }
            label { r#for: "match-hours", "Time they can give" }
            select { id: "match-hours",
                onchange: move |evt| draft.write().min_hours = Hours::from_slug(&evt.value()),
                option { value: "", selected: current.min_hours.is_none(), "About what I can give (the default)" }
                for hours in Hours::ALL {
                    option { value: "{hours.slug()}", selected: current.min_hours == Some(hours), "At least {hours.label().to_lowercase()}" }
                }
            }

            h2 { "Verified student" }
            if verified {
                p { class: "match-verified", "✓ You're a verified student. Your matches see the badge." }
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
