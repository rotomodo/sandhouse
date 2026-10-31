//! `/welcome`: the match card, five short screens, where a new account
//! lands after signing up (see `server::routes::auth::landing`) and where
//! "Finish match signup" comes back to, at the first screen left
//! (`Strength::next`).
//!
//! Each screen saves as it's left (`api::matching::save_match_card`), so
//! answering two and skipping keeps those two. "Skip for now" saves the
//! screen it's on too, when what's there is valid, then marks onboarding
//! done; the profile shows as incomplete until the first four are
//! answered, and only then is someone in the Matches view. Finishing, or
//! coming back once match-ready, shows `Done`. Like the new-post page, this needs the
//! wasm; the buttons stay disabled until it has loaded.

use dioxus::prelude::*;

mod interests;
mod other_role;
mod steps;

use models::{
    account::EmailNotice,
    matching::{MatchProfile, strength::Step},
    onboarding::{OnboardingInput, OnboardingStatus},
    post::PostKind,
};
use crate::{
    Route,
    components::{Brand, ErrorLine, LoadError, Loading, Redirect, finish_tag_draft, use_mutation},
    error_text,
    pages::{FeedQuery, FeedView},
};

#[component]
pub fn Welcome(notice: String) -> Element {
    // Only the confirm-email link's notice is shown here.
    let notice = EmailNotice::from_slug(&notice).filter(|notice| *notice == EmailNotice::Verified);
    let status = use_server_future(|| async {
        api::onboarding::onboarding_status().await.map_err(|err| error_text(&err))
    })?;

    let body = match &*status.read() {
        None => rsx! { Loading {} },
        Some(Ok(None)) => rsx! { Redirect { to: Route::sign_in() } },
        Some(Ok(Some(status))) => rsx! { Wizard { status: status.clone() } },
        Some(Err(err)) => rsx! { LoadError { what: "load this page", err } },
    };

    rsx! {
        document::Title { "Welcome · SandHouse" }
        main { class: "compose-page",
            Brand {}
            if let Some(notice) = notice {
                p { class: "welcome-notice", role: "status", "{notice.message()}" }
            }
            {body}
        }
    }
}

/// What the screens share: the card, and the last screen's interests.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Draft {
    pub card: Signal<MatchProfile>,
    pub username: Signal<String>,
    /// "Other" is on for what they bring, or what they're looking for
    /// (`other_role`): kept apart from the text so an empty box blocks
    /// Continue instead of quietly dropping it.
    pub brings_other_on: Signal<bool>,
    pub seeks_other_on: Signal<bool>,
    pub kinds: Signal<Vec<PostKind>>,
    pub tags: Signal<Vec<String>>,
    pub tag_draft: Signal<String>,
    pub bio: Signal<String>,
}

#[component]
fn Wizard(status: OnboardingStatus) -> Element {
    let needs_username = status.user.username.is_none();
    let draft = Draft {
        card: use_signal(|| status.card.clone()),
        username: use_signal(String::new),
        brings_other_on: use_signal(|| !status.card.brings_other.is_empty()),
        seeks_other_on: use_signal(|| !status.card.seeks_other.is_empty()),
        kinds: use_signal(|| status.kinds.clone()),
        tags: use_signal(|| status.tags.clone()),
        tag_draft: use_signal(String::new),
        bio: use_signal(|| status.user.bio.clone().unwrap_or_default()),
    };
    let mut step = use_signal(|| status.strength.next.unwrap_or(Step::Who));
    let mut done = use_signal(|| status.done && status.strength.is_match_ready());
    let save = use_mutation();
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));
    // The time zone, for "3h ahead" and the time zone filter: from the
    // browser, never asked.
    let mut card = draft.card;
    use_future(move || async move {
        let offset = document::eval("return -new Date().getTimezoneOffset();").join::<i16>().await;
        if let Ok(offset) = offset {
            card.write().utc_offset = Some(offset);
        }
    });

    let at = step();
    let last = at == Step::Interests;
    let next = move |from: Step| Step::ALL.get(from.number()).copied();

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        if save.busy() {
            return;
        }
        save.clear();
        if last {
            if let Err(err) = finish_tag_draft(draft.tags, draft.tag_draft) {
                save.fail(err);
                return;
            }
            let input = OnboardingInput {
                username: String::new(),
                kinds: (draft.kinds)(),
                tags: (draft.tags)(),
                bio: (draft.bio)(),
            };
            // Only "You're in the match pool" if they are; Continue makes sure
            // of it, but the card is checked as saved, not as remembered.
            save.run(
                async move {
                    api::onboarding::finish_onboarding(input).await?;
                    api::matching::my_match_card().await
                },
                move |card| match card.and_then(|(_, strength)| strength.next.filter(|_| !strength.is_match_ready())) {
                    Some(next) => step.set(next),
                    None => done.set(true),
                },
            );
            return;
        }
        let card = match screen(draft, at, needs_username) {
            Ok(card) => card,
            Err(err) => {
                save.fail(err);
                return;
            }
        };
        let username = username_to_set(draft, needs_username);
        save.run(
            async move {
                if let Some(name) = username {
                    api::account::set_username(name).await?;
                }
                api::matching::save_match_card(card).await
            },
            move |_| step.set(next(at).unwrap_or(Step::Interests)),
        );
    };

    // Keeps the screen it's on when what's there can be saved, so skipping
    // never loses an answer; a half-filled screen is left as it was.
    let skip = move |_| {
        save.clear();
        let card = if last { None } else { savable(draft).ok() };
        let username = username_to_set(draft, needs_username);
        save.run(
            async move {
                if let Some(card) = card {
                    if let Some(name) = username {
                        api::account::set_username(name).await?;
                    }
                    api::matching::save_match_card(card).await?;
                }
                api::onboarding::skip_onboarding().await
            },
            |_| {
                navigator().replace(Route::discover());
            },
        );
    };

    if done() {
        return rsx! {
            Done {
                edit: move |_| {
                    done.set(false);
                    step.set(Step::Who);
                },
            }
        };
    }

    rsx! {
        h1 { {heading(at)} }
        p { class: "compose-intro", {intro(at)} }
        div { class: "welcome-progress", role: "progressbar",
            "aria-valuemin": "1",
            "aria-valuemax": "5",
            "aria-valuenow": "{at.number()}",
            "aria-label": "Step {at.number()} of 5",
            for s in Step::ALL {
                span { key: "{s:?}", class: if s.number() <= at.number() { "welcome-progress-bit welcome-progress-on" } else { "welcome-progress-bit" } }
            }
        }
        form { class: "card form compose", onsubmit: submit,
            match at {
                Step::Who => rsx! { steps::Who { draft, needs_username } },
                Step::Goals => rsx! { steps::Goals { draft } },
                Step::Roles => rsx! { steps::Roles { draft } },
                Step::TimeAndStage => rsx! { steps::TimeAndStage { draft } },
                Step::Interests => rsx! { interests::Interests { draft } },
            }
            ErrorLine { error: save.error() }
            div { class: "welcome-actions",
                button {
                    class: "button button-primary",
                    r#type: "submit",
                    disabled: !hydrated() || save.busy(),
                    if save.busy() { "Saving…" } else if last { "Finish" } else { "Continue" }
                }
                if at != Step::Who {
                    button {
                        class: "button button-ghost",
                        r#type: "button",
                        disabled: !hydrated() || save.busy(),
                        onclick: move |_| {
                            if let Some(back) = Step::ALL.get(at.number().saturating_sub(2)) {
                                step.set(*back);
                            }
                        },
                        "Back"
                    }
                }
                button {
                    class: "button button-ghost welcome-skip",
                    r#type: "button",
                    disabled: !hydrated() || save.busy(),
                    onclick: skip,
                    "Skip for now"
                }
            }
            p { class: "form-hint welcome-skip-hint",
                "Skipping keeps what you've answered, this screen included. You won't be in anyone's matches until the first four are done."
            }
        }
    }
}

/// The card as the current screen leaves it, or why Continue can't go on:
/// each of the first four screens has to be answered (`Step::answered_by`;
/// Skip is the way past one), screen 1 needs a username when they have
/// none, and a ticked "Other" needs a typed role.
fn screen(draft: Draft, at: Step, needs_username: bool) -> Result<MatchProfile, String> {
    if at == Step::Who && needs_username && draft.username.read().trim().is_empty() {
        return Err("Pick a username.".into());
    }
    let card = savable(draft)?;
    if !at.answered_by(&card) {
        return Err(at.unanswered().into());
    }
    Ok(card)
}

/// The card as it stands, if it can be saved at all: what Skip keeps, even
/// from a half-answered screen.
fn savable(draft: Draft) -> Result<MatchProfile, String> {
    if let Some(err) = other_role::missing(draft) {
        return Err(err);
    }
    let mut card = (draft.card)();
    card.normalize();
    card.validate()?;
    Ok(card)
}

fn username_to_set(draft: Draft, needs_username: bool) -> Option<String> {
    needs_username.then(|| draft.username.read().trim().to_owned()).filter(|name| !name.is_empty())
}

/// After Finish (or back here once match-ready): they're in the pool.
#[component]
fn Done(edit: EventHandler<MouseEvent>) -> Element {
    let matches = Route::Feed { query: FeedQuery { view: FeedView::Matches, ..Default::default() } };
    rsx! {
        section { class: "card welcome-done",
            h1 { "You're in the match pool" }
            p { class: "compose-intro",
                "People who need what you bring now see you in their matches, and you see the people who fit you."
            }
            div { class: "welcome-actions",
                Link { class: "button button-primary", to: matches, "See your matches" }
                button { class: "button button-ghost", r#type: "button", onclick: move |evt| edit.call(evt), "Edit your answers" }
            }
        }
    }
}

fn heading(step: Step) -> &'static str {
    match step {
        Step::Who => "Welcome to SandHouse",
        Step::Goals => "What are you here to do?",
        Step::Roles => "What you bring, and who you need",
        Step::TimeAndStage => "Time and stage",
        Step::Interests => "What you're into",
    }
}

fn intro(step: Step) -> &'static str {
    match step {
        Step::Who => "Answer 5 quick questions and we'll find people who fit. First, who are you?",
        Step::Goals => "Pick all that apply.",
        Step::Roles => "This is what matches you: people who need what you bring, and bring what you need.",
        Step::TimeAndStage => "So your matches can give about the same time, and want the same thing.",
        Step::Interests => "Topics and a few lines about you, so people into the same things find you.",
    }
}
