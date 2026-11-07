//! `/welcome`, where a new account lands after signing up (see
//! `backend::routes::auth::landing`). The first screen asks for a username
//! and how they'll use SandHouse (`Intent`), which marks onboarding done.
//! Only people here to find others to build with go on to the Find people
//! profile: who they are, what they want to work on and are good at, and a
//! few lines about them. Everyone else goes straight to a new board or to
//! Discover. "Finish your profile" comes back here, at the first profile
//! screen left (`MatchProfile::next_step`).
//!
//! Each profile screen saves as it's left (`api::matching::save_match_card`),
//! so answering one and skipping keeps it. Finishing, or coming back once
//! listed, shows `Done`. Like the new-post page, this needs the wasm; the
//! buttons stay disabled until it has loaded.

use dioxus::prelude::*;

mod steps;

use models::{
    account::EmailNotice,
    matching::{MatchProfile, Step},
    onboarding::{Intent, OnboardingStatus, StartInput},
};
use crate::{
    Route,
    components::{Brand, ErrorLine, LoadError, Loading, LoadingBoundary, Redirect, use_mutation},
    error_text,
    pages::{FeedQuery, FeedView},
};

#[component]
pub fn Welcome(notice: String) -> Element {
    // Only the confirm-email link's notice is shown here.
    let notice = EmailNotice::from_slug(&notice).filter(|notice| *notice == EmailNotice::Verified);

    rsx! {
        document::Title { "Welcome · SandHouse" }
        main { class: "compose-page",
            Brand {}
            if let Some(notice) = notice {
                p { class: "welcome-notice", role: "status", "{notice.message()}" }
            }
            LoadingBoundary { WelcomeLoader {} }
        }
    }
}

/// Where you are in setting up, then the screen for it.
#[component]
fn WelcomeLoader() -> Element {
    let status = use_server_future(|| async {
        api::onboarding::onboarding_status().await.map_err(|err| error_text(&err))
    })?;

    match &*status.read() {
        None => rsx! { Loading {} },
        Some(Ok(None)) => rsx! { Redirect { to: Route::sign_in() } },
        Some(Ok(Some(status))) => rsx! { Wizard { status: status.clone() } },
        Some(Err(err)) => rsx! { LoadError { what: "load this page", err } },
    }
}

/// The screens, in order. Only `Start` for anyone not here to find people.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Screen {
    /// A username, and how they'll use SandHouse.
    Start,
    Profile(Step),
    /// A few lines about them, for their bio. Optional.
    About,
}

impl Screen {
    /// The profile's screens, for "Step 2 of 3".
    const PROFILE: [Screen; 3] = [Screen::Profile(Step::Who), Screen::Profile(Step::Work), Screen::About];

    fn after(self) -> Option<Screen> {
        match self {
            Screen::Start => Some(Screen::Profile(Step::Who)),
            Screen::Profile(Step::Who) => Some(Screen::Profile(Step::Work)),
            Screen::Profile(Step::Work) => Some(Screen::About),
            Screen::About => None,
        }
    }

    fn before(self) -> Option<Screen> {
        match self {
            Screen::Start => None,
            Screen::Profile(Step::Who) => Some(Screen::Start),
            Screen::Profile(Step::Work) => Some(Screen::Profile(Step::Who)),
            Screen::About => Some(Screen::Profile(Step::Work)),
        }
    }

    /// 1-based, among the profile's screens.
    fn number(self) -> Option<usize> {
        Screen::PROFILE.iter().position(|screen| *screen == self).map(|i| i + 1)
    }
}

/// What the screens share.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Draft {
    pub card: Signal<MatchProfile>,
    pub username: Signal<String>,
    pub intent: Signal<Option<Intent>>,
    pub bio: Signal<String>,
}

#[component]
fn Wizard(status: OnboardingStatus) -> Element {
    let needs_username = status.user.username.is_none();
    let draft = Draft {
        card: use_signal(|| status.card.clone()),
        username: use_signal(String::new),
        intent: use_signal(|| status.intent),
        bio: use_signal(|| status.user.bio.clone().unwrap_or_default()),
    };
    // New, or never asked: the first question. Otherwise they're here to
    // finish their profile, at the first screen left.
    let first = if needs_username || !status.done || status.intent.is_none() {
        Screen::Start
    } else {
        status.card.next_step().map_or(Screen::About, Screen::Profile)
    };
    let mut screen = use_signal(|| first);
    let mut done = use_signal(|| status.done && first != Screen::Start && status.card.is_ready());
    let save = use_mutation();
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));
    // The time zone, for the time zone filter: from the browser, never
    // asked.
    let mut card = draft.card;
    use_future(move || async move {
        let offset = document::eval("return -new Date().getTimezoneOffset();").join::<i16>().await;
        if let Ok(offset) = offset {
            card.write().utc_offset = Some(offset);
        }
    });

    let at = screen();
    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        if save.busy() {
            return;
        }
        save.clear();
        match at {
            Screen::Start => {
                let Some(intent) = (draft.intent)() else {
                    save.fail("Pick how you'll use SandHouse.".to_owned());
                    return;
                };
                let username = draft.username.read().trim().to_owned();
                if needs_username && username.is_empty() {
                    save.fail("Pick a username.".to_owned());
                    return;
                }
                save.run(api::onboarding::start_onboarding(StartInput { username, intent }), move |_| match intent {
                    Intent::FindPeople => screen.set(Screen::Profile(Step::Who)),
                    Intent::Personal | Intent::Group => {
                        navigator().replace(Route::NewBoard {});
                    }
                    Intent::Looking => {
                        navigator().replace(Route::discover());
                    }
                });
            }
            Screen::Profile(step) => {
                let card = match savable(draft) {
                    Ok(card) if step.answered_by(&card) => card,
                    Ok(_) => {
                        save.fail(step.unanswered().to_owned());
                        return;
                    }
                    Err(err) => {
                        save.fail(err);
                        return;
                    }
                };
                save.run(api::matching::save_match_card(card), move |_| {
                    screen.set(at.after().unwrap_or(Screen::About));
                });
            }
            Screen::About => {
                let bio = draft.bio.read().trim().to_owned();
                // Listed only once both screens are, so Done says so only
                // then; Continue makes sure of it, but the card is checked
                // as saved, not as remembered.
                save.run(
                    async move {
                        api::onboarding::save_onboarding_bio(bio).await?;
                        api::matching::my_match_card().await
                    },
                    move |mine| match mine.and_then(|mine| mine.card.next_step()) {
                        Some(step) => screen.set(Screen::Profile(step)),
                        None => done.set(true),
                    },
                );
            }
        }
    };

    // Keeps the screen it's on when what's there can be saved, so skipping
    // never loses an answer; a half-filled screen is left as it was.
    let skip = move |_| {
        save.clear();
        let card = matches!(at, Screen::Profile(_)).then(|| savable(draft).ok()).flatten();
        save.run(
            async move {
                if let Some(card) = card {
                    api::matching::save_match_card(card).await?;
                }
                Ok(())
            },
            |_| {
                navigator().replace(Route::Feed { query: FeedQuery { view: FeedView::People, ..Default::default() } });
            },
        );
    };

    if done() {
        return rsx! {
            Done {
                edit: move |_| {
                    done.set(false);
                    screen.set(Screen::Profile(Step::Who));
                },
            }
        };
    }

    let last = at == Screen::About;
    rsx! {
        h1 { {heading(at)} }
        p { class: "compose-intro", {intro(at)} }
        if let Some(number) = at.number() {
            div { class: "welcome-progress", role: "progressbar",
                "aria-valuemin": "1",
                "aria-valuemax": "3",
                "aria-valuenow": "{number}",
                "aria-label": "Step {number} of 3",
                for (i, s) in Screen::PROFILE.into_iter().enumerate() {
                    span { key: "{s:?}", class: if i < number { "welcome-progress-bit welcome-progress-on" } else { "welcome-progress-bit" } }
                }
            }
        }
        form { class: "card form compose", onsubmit: submit,
            match at {
                Screen::Start => rsx! { steps::Start { draft, needs_username } },
                Screen::Profile(Step::Who) => rsx! { steps::Who { draft } },
                Screen::Profile(Step::Work) => rsx! { steps::Work { draft } },
                Screen::About => rsx! { steps::About { draft } },
            }
            ErrorLine { error: save.error() }
            div { class: "welcome-actions",
                button {
                    class: "button button-primary",
                    r#type: "submit",
                    disabled: !hydrated() || save.busy(),
                    if save.busy() { "Saving…" } else if last { "Finish" } else { "Continue" }
                }
                if let Some(back) = at.before() {
                    button {
                        class: "button button-ghost",
                        r#type: "button",
                        disabled: !hydrated() || save.busy(),
                        onclick: move |_| screen.set(back),
                        "Back"
                    }
                }
                if at != Screen::Start {
                    button {
                        class: "button button-ghost welcome-skip",
                        r#type: "button",
                        disabled: !hydrated() || save.busy(),
                        onclick: skip,
                        "Skip for now"
                    }
                }
            }
            if at != Screen::Start {
                p { class: "form-hint welcome-skip-hint",
                    "Skipping keeps what you've answered, this screen included. You'll be in Find people once you've said who you are and answered both questions."
                }
            }
        }
    }
}

/// The card as it stands, if it can be saved at all: what Skip keeps, even
/// from a half-answered screen.
fn savable(draft: Draft) -> Result<MatchProfile, String> {
    let mut card = (draft.card)();
    card.normalize();
    card.validate()?;
    Ok(card)
}

/// After Finish (or back here once listed): they're in Find people.
#[component]
fn Done(edit: EventHandler<MouseEvent>) -> Element {
    let people = Route::Feed { query: FeedQuery { view: FeedView::People, ..Default::default() } };
    rsx! {
        section { class: "card welcome-done",
            h1 { "You're in Find people" }
            p { class: "compose-intro",
                "People looking for someone like you can find you now, and you can see who wants to build what."
            }
            div { class: "welcome-actions",
                Link { class: "button button-primary", to: people, "See who's there" }
                button { class: "button button-ghost", r#type: "button", onclick: move |evt| edit.call(evt), "Edit your answers" }
            }
        }
    }
}

fn heading(screen: Screen) -> &'static str {
    match screen {
        Screen::Start => "Welcome to SandHouse",
        Screen::Profile(Step::Who) => "Who are you?",
        Screen::Profile(Step::Work) => "What you want to build",
        Screen::About => "A few lines about you",
    }
}

fn intro(screen: Screen) -> &'static str {
    match screen {
        Screen::Start => "How will you use SandHouse? You can change this later.",
        Screen::Profile(Step::Who) => "So people know who they're talking to.",
        Screen::Profile(Step::Work) => {
            "In your own words. This is how the right people find you: anyone into the same thing, or who needs what you're good at."
        }
        Screen::About => "Optional. Shown on your profile.",
    }
}
