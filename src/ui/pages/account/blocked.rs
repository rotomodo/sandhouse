//! The Account section's list of people you've blocked, to unblock them.

use dioxus::prelude::*;

use crate::{
    api,
    models::user::PublicUser,
    ui::{
        Route,
        components::{Avatar, ErrorLine, use_mutation},
        error_text,
    },
};

#[component]
pub fn BlockedSection() -> Element {
    let mut loaded = use_resource(|| async { api::safety::blocked_users().await.map_err(|err| error_text(&err)) });

    let body = match &*loaded.read() {
        None => rsx! { p { class: "form-hint", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "form-error", "Couldn't load them: {err}" } },
        Some(Ok(people)) if people.is_empty() => rsx! {
            p { class: "form-hint", "Nobody. You can block someone from their profile." }
        },
        Some(Ok(people)) => rsx! {
            ul { class: "blocked-list",
                for person in people.clone() {
                    BlockedRow { key: "{person.id}", person, on_unblock: move |_| loaded.restart() }
                }
            }
        },
    };

    rsx! {
        section { class: "card", "aria-labelledby": "blocked-heading",
            h2 { id: "blocked-heading", "Blocked people" }
            p { class: "form-hint",
                "You and they can't see each other's posts, message, friend or comment on each other. They aren't told."
            }
            {body}
        }
    }
}

#[component]
fn BlockedRow(person: PublicUser, on_unblock: EventHandler<()>) -> Element {
    let unblock = use_mutation();
    let id = person.id;

    rsx! {
        li { class: "blocked-row",
            Link { class: "blocked-who", to: Route::Profile { handle: person.handle() },
                Avatar { user_id: person.id, url: person.avatar_url.clone(), size: 28 }
                span { "{person.display_name()}" }
            }
            button { class: "button button-ghost button-small", r#type: "button", disabled: unblock.busy(),
                onclick: move |_| unblock.run(api::safety::unblock_user(id), move |()| on_unblock.call(())),
                "Unblock"
            }
            ErrorLine { error: unblock.error(), inline: true }
        }
    }
}
