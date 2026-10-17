//! The sticky bar on top of every page: the brand, Post, Messages, the
//! inbox, and who's signed in, whose avatar opens a menu of their settings
//! pages and Log out. Search is Discover's own (`pages::feed`); friends are
//! in Messages. The rail's corner button sits at this bar's left end (see
//! `ui::shell`).
//!
//! Inside a board (for its members) it's `BoardBar` instead: no
//! Post, and the board's own things (who's active, an invite link) in their
//! place.

use dioxus::prelude::*;

use crate::{
    api,
    models::{
        conversation::Folder,
        user::{PublicUser, User},
    },
    ui::{
        Route,
        components::{
            Avatar, Brand, Dropdown, DropdownLink, DropdownSeparator,
            icon::{self, Icon},
        },
        pages::try_use_inbox,
        panels::{Panel, use_panels},
    },
};

#[component]
pub fn TopBar() -> Element {
    rsx! {
        header { class: "topbar",
            Brand {}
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

/// Messages and the inbox, each with a dot when something's waiting:
/// Messages for people writing to you (unread conversations, message and
/// friend requests), the inbox for what happened on your boards. On wide
/// screens they open the side panel (`ui::panels`); narrower, their pages.
#[component]
fn InboxLinks() -> Element {
    // Resolved during server rendering, so the dots arrive with the page;
    // the shell keeps them fresh after that.
    let loaded = use_server_future(|| async { api::conversations::inbox_counts().await.ok().flatten() })?;
    let panels = use_panels();
    let polled = panels.and_then(|panels| panels.counts.cloned());

    let mut counts = polled.or_else(|| loaded.read().flatten()).unwrap_or_default();
    // On the messages pages, count from the list on screen so the two agree.
    if let Some(inbox) = try_use_inbox() {
        let list = inbox.list.read();
        counts.unread = list.iter().filter(|row| row.folder == Folder::Messages && row.unread_count > 0).count() as i64;
        counts.requests = list.iter().filter(|row| row.folder == Folder::Requests).count() as i64;
    }

    rsx! {
        PanelButton { panel: Panel::Messages, to: Route::Inbox {}, icon: icon::CHAT, label: "Messages", waiting: counts.messages() > 0 }
        PanelButton { panel: Panel::Inbox, to: Route::InboxPage {}, icon: icon::INBOX, label: "Inbox", waiting: counts.inbox > 0 }
    }
}

/// One of the top bar's panel buttons: a link to the page, which wide
/// screens swap for a button that opens the side panel (see top_bar.css).
#[component]
fn PanelButton(panel: Panel, to: Route, icon: &'static [&'static str], label: &'static str, waiting: bool) -> Element {
    let panels = use_panels();
    let open = panels.is_some_and(|panels| *panels.open.read() == Some(panel));
    let aria = if waiting { format!("{label} (new)") } else { label.to_owned() };

    rsx! {
        Link { class: if panels.is_some() { "nav-icon nav-narrow" } else { "nav-icon" }, to, title: label, "aria-label": "{aria}",
            Icon { paths: icon }
            if waiting {
                span { class: "nav-dot" }
            }
        }
        if let Some(panels) = panels {
            button {
                class: if open { "nav-icon nav-wide nav-icon-open" } else { "nav-icon nav-wide" },
                r#type: "button",
                title: label,
                "aria-label": "{aria}",
                "aria-expanded": open,
                onclick: move |_| panels.toggle(panel),
                Icon { paths: icon }
                if waiting {
                    span { class: "nav-dot" }
                }
            }
        }
    }
}
