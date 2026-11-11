//! The sticky bar on top of every page: the brand, Post, Messages, the
//! inbox, and who's signed in, whose avatar opens a menu of their settings
//! pages and Log out. Signed out, Sign in and Join free instead. Search is Discover's own (`pages::feed`); friends are
//! in Messages. Just before Messages, the ways to Discover and your boards
//! (`ui::shell::SideLinks`); on phones the logo loses its name to make
//! room for them.
//!
//! Inside a board (for its members) it's `BoardBar` instead: no
//! Post, and the board's own things (who's active, an invite link) in their
//! place. On pages for reading (`Route::is_simple`: About, the policies,
//! the help centre, public wikis) it's just the brand, then Discover, your
//! boards and your avatar, or Sign in.

use dioxus::prelude::*;

use crate::{
    Route,
    components::{
        Avatar, Brand, Dropdown, DropdownLink, DropdownSeparator, NewBoardLink, PostForm,
        icon::{self, Icon},
    },
    pages::try_use_inbox,
    panels::{Panel, use_panels},
    shell::{SideLinks, use_me},
};
use models::{
    conversation::Folder,
    user::{PublicUser, User},
};

#[component]
pub fn TopBar() -> Element {
    let simple = use_route::<Route>().is_simple();
    rsx! {
        header { class: "topbar",
            Brand {}
            if simple {
                SimpleAccount {}
            } else {
                AccountMenu {}
            }
        }
        VerifyEmailBanner {}
    }
}

/// The simple bar's right end: Discover, your boards, and your avatar and
/// its menu; or Sign in.
#[component]
fn SimpleAccount() -> Element {
    rsx! {
        nav { class: "nav-account",
            match use_me() {
                Some(user) => rsx! {
                    SideLinks {}
                    UserMenu { user }
                },
                None => rsx! { Link { class: "button button-ghost", to: Route::sign_in(), "Sign in" } },
            }
        }
    }
}

/// A strip under the bar for signed-in users whose email isn't verified yet:
/// posting, messaging, friending and boards wait on it (see
/// `CurrentUser::require_verified`), so say so before they try.
#[component]
fn VerifyEmailBanner() -> Element {
    // The shell's, loaded with the page, so it never pops in after.
    let unverified = use_me().is_some_and(|user| !user.email_verified);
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
            if use_me().is_some() {
                NewBoardLink { class: "button button-primary nav-new-board", "Create board" }
            }
            AccountLinks {}
        }
    }
}

/// Discover and your boards, then Messages and your avatar, or Sign in and
/// Join free.
#[component]
fn AccountLinks() -> Element {
    // The shell's, loaded during server rendering (the session cookie comes
    // along), so the page arrives already showing the right account state.
    rsx! {
        SideLinks {}
        match use_me() {
            Some(user) => rsx! {
                InboxLinks {}
                UserMenu { user }
            },
            None => rsx! {
                Link { class: "button button-ghost", to: Route::sign_in(), "Sign in" }
                Link { class: "button button-primary", to: Route::sign_up(), "Join free" }
            },
        }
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
            // Help, in the app too: the help centre, the policies and
            // the contact form are all a tap from there (`pages::support`).
            DropdownLink { to: Route::Support {},
                Icon { paths: icon::WIKI, size: 16 }
                span { class: "dropdown-item-text", "Help" }
            }
            DropdownSeparator {}
            // A form, like the Account page's: works before the wasm loads,
            // and the server's redirect home resets everything.
            PostForm { action: "/api/auth/logout",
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
pub fn InboxLinks() -> Element {
    // The shell's: loaded with the page, so the dots arrive with it, and
    // kept fresh after that.
    let panels = use_panels();
    let mut counts = panels.and_then(|panels| panels.counts.cloned()).unwrap_or_default();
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

/// Whether Messages or the inbox has something waiting: their dots,
/// together, for where they're left out (a space's header on phones,
/// `board::PaneHeader`).
pub(crate) fn use_waiting() -> bool {
    let panels = use_panels();
    let counts = panels.and_then(|panels| panels.counts.cloned()).unwrap_or_default();
    counts.messages() > 0 || counts.inbox > 0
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
