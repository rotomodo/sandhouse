//! The sticky bar on top of the feed: brand, search, messages and friends,
//! and who's signed in. On wide screens search moves to the feed's side
//! panel instead.

use dioxus::prelude::*;

use crate::{
    api,
    models::conversation::{Folder, InboxCounts},
    ui::{
        Route,
        components::{Avatar, Brand, SearchBox},
        pages::{FeedQuery, try_use_inbox},
        sleep,
    },
};

/// How often the badges check for news, in milliseconds.
const BADGE_POLL_MS: u32 = 30_000;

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
            InboxLinks {}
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

/// Messages and Friends, each with a count of what's waiting.
#[component]
fn InboxLinks() -> Element {
    let loaded = use_server_future(|| async { api::conversations::inbox_counts().await.ok().flatten() })?;
    let mut polled = use_signal(|| None::<InboxCounts>);
    use_future(move || async move {
        loop {
            sleep(BADGE_POLL_MS).await;
            if let Ok(Some(counts)) = api::conversations::inbox_counts().await {
                polled.set(Some(counts));
            }
        }
    });

    let mut counts = polled().or_else(|| loaded.read().flatten()).unwrap_or_default();
    // On the messages pages, count from the list on screen so the two agree.
    if let Some(inbox) = try_use_inbox() {
        let list = inbox.list.read();
        counts.unread = list.iter().filter(|row| row.folder == Folder::Messages && row.unread_count > 0).count() as i64;
        counts.requests = list.iter().filter(|row| row.folder == Folder::Requests).count() as i64;
    }
    let messages = counts.unread + counts.requests;
    let friends = counts.friend_requests;

    rsx! {
        Link { class: "nav-icon", to: Route::Inbox {}, title: "Messages",
            "aria-label": if messages > 0 { format!("Messages ({messages} new)") } else { "Messages".to_owned() },
            NavIcon { paths: &["M3 4.5A1.5 1.5 0 0 1 4.5 3h11A1.5 1.5 0 0 1 17 4.5v8a1.5 1.5 0 0 1-1.5 1.5H8l-3.5 3v-3h0A1.5 1.5 0 0 1 3 12.5Z"] }
            if messages > 0 {
                span { class: "nav-badge", "{messages}" }
            }
        }
        Link { class: "nav-icon", to: Route::Friends {}, title: "Friends",
            "aria-label": if friends > 0 { format!("Friends ({friends} requests)") } else { "Friends".to_owned() },
            NavIcon { paths: &["M7.5 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z", "M2 16.5c.5-2.6 2.8-4.25 5.5-4.25s5 1.65 5.5 4.25", "M13 3.2a3 3 0 0 1 0 5.6", "M15 12.6c1.5.6 2.6 1.9 3 3.9"] }
            if friends > 0 {
                span { class: "nav-badge", "{friends}" }
            }
        }
    }
}

#[component]
fn NavIcon(paths: &'static [&'static str]) -> Element {
    rsx! {
        svg {
            width: "20",
            height: "20",
            view_box: "0 0 20 20",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.5",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            for d in paths {
                path { d: *d }
            }
        }
    }
}
