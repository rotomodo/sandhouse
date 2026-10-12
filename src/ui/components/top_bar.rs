//! The sticky bar on top of the feed: brand, search, messages, and who's
//! signed in. On wide screens search moves to the feed's side panel
//! instead. Friends are reached from Messages; the two-people icon is the
//! rail's Discover switch (see `ui::shell`).

use dioxus::prelude::*;

use crate::{
    api,
    models::conversation::{Folder, InboxCounts},
    ui::{
        Route,
        components::{
            Avatar, Brand, SearchBox,
            icon::{self, Icon},
        },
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

/// Messages, with a count of what's waiting: unread conversations, message
/// requests and friend requests (the friends page is a link from Messages).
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
    let waiting = counts.unread + counts.requests + counts.friend_requests;

    rsx! {
        Link { class: "nav-icon", to: Route::Inbox {}, title: "Messages",
            "aria-label": if waiting > 0 { format!("Messages ({waiting} new)") } else { "Messages".to_owned() },
            Icon { paths: icon::CHAT }
            if waiting > 0 {
                span { class: "nav-badge", "{waiting}" }
            }
        }
    }
}
