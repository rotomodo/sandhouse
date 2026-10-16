//! `/welcome`: where a new account lands after signing up (see
//! `server::routes::auth::landing`). Asks what they're after (kinds of
//! post, interests, a few lines about themselves, and a username if they
//! haven't one) so Discover can put that first (see
//! `api::posts::recommended_posts`).
//!
//! Everything is optional, and "Skip for now" counts as done too: either
//! way it doesn't come back. Like the new-post page, this needs the wasm;
//! the buttons stay disabled until it has loaded.

use dioxus::prelude::*;

use crate::{
    api,
    models::{
        onboarding::OnboardingInput,
        post::{PostInput, PostKind},
        user::{ProfileInput, User},
    },
    ui::{
        Route,
        components::{Brand, Redirect, TagField, finish_tag_draft},
        error_text,
        pages::FeedQuery,
    },
};

#[component]
pub fn Welcome() -> Element {
    let status = use_server_future(|| async {
        api::onboarding::onboarding_status().await.map_err(|err| error_text(&err))
    })?;

    let body = match &*status.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Ok(None)) => rsx! { Redirect { to: Route::SignIn { error: String::new() } } },
        Some(Ok(Some(status))) if status.done => rsx! { Redirect { to: Route::Feed { query: FeedQuery::default() } } },
        Some(Ok(Some(status))) => rsx! { WelcomeForm { user: status.user.clone() } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't load this page: {err}" } },
    };

    rsx! {
        document::Title { "Welcome · SandHouse" }
        main { class: "compose-page",
            Brand {}
            h1 { "Welcome to SandHouse" }
            p { class: "compose-intro",
                "Tell us what you're after and we'll put it first in your feed. It's all optional."
            }
            {body}
        }
    }
}

#[component]
fn WelcomeForm(user: User) -> Element {
    let needs_username = user.username.is_none();
    let mut username = use_signal(String::new);
    let mut kinds = use_signal(Vec::<PostKind>::new);
    let tags = use_signal(Vec::<String>::new);
    let tag_draft = use_signal(String::new);
    let mut bio = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut saving = use_signal(|| false);
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));

    // Both buttons end up here: Continue with the form, Skip with nothing.
    let mut save = move |mut input: OnboardingInput| {
        if saving() {
            return;
        }
        // Same checks as the server, to answer without a round trip.
        input.normalize();
        if let Err(err) = input.validate() {
            error.set(Some(err));
            return;
        }
        error.set(None);
        saving.set(true);
        spawn(async move {
            match api::onboarding::finish_onboarding(input).await {
                // Replace, so Back doesn't come back here.
                Ok(_) => {
                    navigator().replace(Route::Feed { query: FeedQuery::default() });
                }
                Err(err) => {
                    error.set(Some(error_text(&err)));
                    saving.set(false);
                }
            }
        });
    };

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        if let Err(err) = finish_tag_draft(tags, tag_draft) {
            error.set(Some(err));
            return;
        }
        save(OnboardingInput { username: username(), kinds: kinds(), tags: tags(), bio: bio() });
    };

    rsx! {
        form { class: "card form compose", onsubmit: submit,
            if needs_username {
                label { r#for: "welcome-username", "Username" }
                input {
                    id: "welcome-username",
                    name: "username",
                    autocomplete: "username",
                    placeholder: "maya",
                    minlength: "{User::MIN_USERNAME}",
                    maxlength: "{User::MAX_USERNAME}",
                    "aria-describedby": "welcome-username-hint",
                    value: "{username}",
                    oninput: move |evt| username.set(evt.value()),
                }
                p { id: "welcome-username-hint", class: "form-hint",
                    "What people see on your posts and find you by. You can also pick one later."
                }
            }

            fieldset { class: "welcome-kinds",
                legend { "What kinds of projects?" }
                ul { class: "chips",
                    for kind in PostKind::OFFERED {
                        li { key: "{kind.slug()}",
                            button {
                                class: if kinds.read().contains(&kind) { "chip chip-active" } else { "chip" },
                                r#type: "button",
                                "aria-pressed": kinds.read().contains(&kind),
                                onclick: move |_| {
                                    let mut picked = kinds.write();
                                    match picked.iter().position(|k| *k == kind) {
                                        Some(i) => {
                                            picked.remove(i);
                                        }
                                        None => picked.push(kind),
                                    }
                                },
                                "{kind.label()}"
                            }
                        }
                    }
                }
            }

            TagField {
                id: "welcome-tags",
                label: "Interests",
                placeholder: "Rust, Hiking, Synths…",
                hint: format!(
                    "Topics and skills you're into, up to {}. Press Enter or type a comma after each.",
                    PostInput::MAX_TAGS,
                ),
                tags,
                draft: tag_draft,
            }

            label { r#for: "welcome-bio", "About you" }
            textarea {
                id: "welcome-bio",
                name: "bio",
                rows: "4",
                placeholder: "What you do, and what you'd like to make or try with other people.",
                maxlength: "{ProfileInput::MAX_BIO}",
                "aria-describedby": "welcome-bio-hint",
                value: "{bio}",
                oninput: move |evt| bio.set(evt.value()),
            }
            p { id: "welcome-bio-hint", class: "form-hint", "Shown on your profile." }

            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
            div { class: "welcome-actions",
                button {
                    class: "button button-primary",
                    r#type: "submit",
                    disabled: !hydrated() || saving(),
                    if saving() { "Saving…" } else { "Continue" }
                }
                button {
                    class: "button button-ghost",
                    r#type: "button",
                    disabled: !hydrated() || saving(),
                    onclick: move |_| save(OnboardingInput::default()),
                    "Skip for now"
                }
            }
        }
    }
}
