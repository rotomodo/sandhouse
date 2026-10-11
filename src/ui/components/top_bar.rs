//! The sticky bar on top of the feed: brand, search, and who's signed in.
//! On wide screens search moves to the feed's side panel instead.

use dioxus::prelude::*;

use crate::{
    api,
    ui::{
        Route,
        components::{Avatar, Brand, SearchBox},
        pages::FeedQuery,
    },
};

#[component]
pub fn TopBar(query: FeedQuery) -> Element {
    rsx! {
        header { class: "topbar",
            Brand {}
            // Keyed so it shows the new text after navigating, say on
            // "Clear search and filters".
            SearchBox { key: "{query.text}", query }
            AccountMenu {}
        }
    }
}

#[component]
fn AccountMenu() -> Element {
    // Resolved during server rendering (the session cookie comes along), so
    // the page arrives already showing the right account state.
    let user = use_server_future(api::current_user)?;

    let account = match &*user.read() {
        None => rsx! {},
        Some(Ok(Some(user))) => rsx! {
            Link {
                class: "nav-avatar",
                to: Route::Account { notice: String::new() },
                title: "Your account",
                "aria-label": "Your account ({user.display_name()})",
                Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 36 }
            }
            // A form, not a fetch: works before the wasm loads, and the
            // server's redirect home refreshes everything that depends on it.
            form { class: "nav-form", method: "post", action: "/api/auth/logout",
                button { class: "button button-ghost", r#type: "submit", "Sign out" }
            }
        },
        Some(_) => rsx! {
            Link { class: "button button-ghost", to: Route::SignIn { error: String::new() }, "Sign in" }
        },
    };

    rsx! {
        nav { class: "nav-account",
            Link { class: "button button-primary", to: "/post", "Post" }
            {account}
        }
    }
}
