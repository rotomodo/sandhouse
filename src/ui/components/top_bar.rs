//! The sticky bar on top of the feed: brand, search, messages, and who's
//! signed in, whose avatar opens a menu of their settings pages and Log
//! out. On wide screens search
//! moves to the feed's side panel instead. Friends are reached from
//! Messages. The rail's corner button sits at this bar's left end (see
//! `ui::shell`).
//!
//! Inside a board (for its members) it's `BoardBar` instead: no search or
//! Post, and the board's own things (who's active, an invite link) in their
//! place.

use dioxus::prelude::*;

use crate::{
    api,
    models::{
        conversation::{Folder, InboxCounts},
        user::{PublicUser, User},
    },
    ui::{
        Route,
        components::{
            Avatar, Brand, Dropdown, DropdownLink, DropdownSeparator, SearchBox,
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
            // "Clear search and filters". In a list of one, since Dioxus
            // ignores the key of a lone component.
            for query in [query] {
                SearchBox { key: "{query.text}", query }
            }
            AccountMenu {}
        }
        VerifyEmailBanner {}
    }
}

/// A strip under the bar for signed-in users whose email isn't verified yet:
/// posting, messaging, friending and boards wait on it (see
/// `CurrentUser::require_verified`), so say so before they try.
#[component]
fn VerifyEmailBanner() -> Element {
    // Resolved during server rendering, like `AccountMenu`, so it never
    // pops in after the page loads.
    let user = use_server_future(api::current_user)?;
    let unverified = matches!(&*user.read(), Some(Ok(Some(user))) if !user.email_verified);
    if !unverified {
        return rsx! {};
    }
    rsx! {
        p { class: "verify-banner", role: "status",
            "Confirm your email to post, message and join boards. "
            Link { to: Route::AccountInfo { notice: String::new() }, "Resend the link" }
        }
    }
}

/// The bar inside a board: `children` go on the right, before Messages and
/// your account.
#[component]
pub fn BoardBar(children: Element) -> Element {
    rsx! {
        header { class: "topbar topbar-board",
            Brand {}
            nav { class: "nav-account",
                div { class: "nav-board", {children} }
                AccountLinks {}
            }
        }
    }
}

#[component]
fn AccountMenu() -> Element {
    rsx! {
        nav { class: "nav-account",
            Link { class: "button button-primary", to: "/post", "Post" }
            AccountLinks {}
        }
    }
}

/// Messages and your avatar, or Sign in.
#[component]
fn AccountLinks() -> Element {
    // Resolved during server rendering (the session cookie comes along), so
    // the page arrives already showing the right account state.
    let user = use_server_future(api::current_user)?;

    match &*user.read() {
        None => rsx! {},
        Some(Ok(Some(user))) => rsx! {
            InboxLinks {}
            UserMenu { user: user.clone() }
        },
        Some(_) => rsx! {
            Link { class: "button button-ghost", to: Route::SignIn { error: String::new() }, "Sign in" }
        },
    }
}

/// Your avatar, opening a menu: your profile and settings pages, then Log
/// out.
#[component]
fn UserMenu(user: User) -> Element {
    let handle = PublicUser::from(user.clone()).handle();
    rsx! {
        Dropdown {
            id: "account-menu",
            class: "nav-avatar",
            label: format!("Your account ({})", user.display_name()),
            align_end: true,
            trigger: rsx! {
                Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 36 }
            },
            div { class: "account-menu-who",
                Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 32 }
                span { class: "account-menu-names",
                    span { class: "account-menu-name", "{user.display_name()}" }
                    if user.username.is_some() {
                        span { class: "account-menu-email", "{user.email}" }
                    }
                }
            }
            DropdownSeparator {}
            DropdownLink { to: Route::Profile { handle },
                Icon { paths: icon::PERSON, size: 16 }
                span { class: "dropdown-item-text", "Profile" }
            }
            DropdownLink { to: Route::Account { notice: String::new() },
                Icon { paths: icon::GEAR, size: 16 }
                span { class: "dropdown-item-text", "Account" }
            }
            DropdownLink { to: Route::Preferences {},
                Icon { paths: icon::SLIDERS, size: 16 }
                span { class: "dropdown-item-text", "Preferences" }
            }
            DropdownSeparator {}
            // A form, like the Account page's: works before the wasm loads,
            // and the server's redirect home resets everything.
            form { method: "post", action: "/api/auth/logout",
                button { class: "dropdown-item", r#type: "submit", role: "menuitem",
                    Icon { paths: icon::LOG_OUT, size: 16 }
                    span { class: "dropdown-item-text", "Log out" }
                }
            }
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
