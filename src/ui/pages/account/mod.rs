//! `/account/…`: your settings, split into sections behind a sidebar.
//!
//! - Profile (`/account`, the landing one): your public profile as others
//!   see it, but editable: photo, username, bio and links.
//! - Account (`/account/info`): email, password, signing out, and
//!   deleting the account.
//! - Preferences (`/account/preferences`): theme.
//! - Access tokens (`/account/tokens`): personal access tokens for MCP
//!   clients.
//!
//! New accounts land on `/welcome` after signing up, which asks for a
//! username among other things; anyone who skipped it lands on Profile when
//! a link signs them in (see `server::routes::auth::landing`).
//!
//! The account is loaded once by the layout and shared with the sections
//! (see `AccountContext`), so moving between them doesn't reload it, and a
//! change in one (say, the email) shows up everywhere.

use dioxus::prelude::*;

mod blocked;
mod details;
mod preferences;
mod profile;
mod tokens;

pub use details::AccountInfo;
pub use preferences::Preferences;
pub use profile::Account;
pub use tokens::AccessTokens;

use crate::{
    api,
    models::{account::AccountDetails, user::User},
    ui::{
        Route,
        components::{Redirect, TopBar},
        error_text,
    },
};

/// The signed-in account, for the section on screen.
#[derive(Clone, Copy)]
struct AccountContext {
    user: Signal<User>,
    has_password: Signal<bool>,
    google_linked: bool,
}

fn use_account() -> AccountContext {
    use_context()
}

/// Wraps every `/account/…` page: the top bar, the sidebar, and the section.
#[component]
pub fn AccountLayout() -> Element {
    // Resolved during server rendering, like the nav, so a signed-out visit
    // knows to redirect as soon as the wasm runs.
    let details = use_server_future(|| async {
        api::account::account_details().await.map_err(|err| error_text(&err))
    })?;

    let body = match &*details.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Ok(Some(details))) => rsx! { AccountShell { details: details.clone() } },
        Some(Ok(None)) => rsx! { Redirect { to: Route::SignIn { error: String::new() } } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't load your account: {err}" } },
    };

    rsx! {
        document::Title { "Your account · SandHouse" }
        TopBar {}
        div { class: "account-page", {body} }
    }
}

#[component]
fn AccountShell(details: AccountDetails) -> Element {
    let user = use_signal(|| details.user.clone());
    let has_password = use_signal(|| details.has_password);
    use_context_provider(|| AccountContext { user, has_password, google_linked: details.google_linked });

    rsx! {
        div { class: "account-shell",
            AccountNav {}
            main { class: "account-main", Outlet::<Route> {} }
        }
    }
}

/// The sidebar; a row of tabs on narrow screens.
#[component]
fn AccountNav() -> Element {
    let route = use_route::<Route>();
    let is_admin = use_account().user.read().is_superuser;
    let items = [
        (Route::Account { notice: String::new() }, "Profile", Icon::Person),
        (Route::AccountInfo { notice: String::new() }, "Account", Icon::Lock),
        (Route::Preferences {}, "Preferences", Icon::Sliders),
        (Route::AccessTokens {}, "Access tokens", Icon::Key),
    ];

    rsx! {
        nav { class: "account-nav", "aria-label": "Settings",
            p { class: "account-nav-title", "Settings" }
            ul {
                for (to, label, icon) in items {
                    li { key: "{label}",
                        Link {
                            // Notices are part of some routes, so match on the
                            // section, not the whole route.
                            class: if std::mem::discriminant(&route) == std::mem::discriminant(&to) { "account-nav-item account-nav-item-active" } else { "account-nav-item" },
                            to,
                            NavIcon { icon }
                            "{label}"
                        }
                    }
                }
                if is_admin {
                    li {
                        Link { class: "account-nav-item", to: Route::Admin {},
                            NavIcon { icon: Icon::Shield }
                            "Admin"
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Person,
    Lock,
    Sliders,
    Shield,
    Key,
}

#[component]
fn NavIcon(icon: Icon) -> Element {
    let paths: &[&str] = match icon {
        Icon::Person => &["M8 8a2.75 2.75 0 1 0 0-5.5A2.75 2.75 0 0 0 8 8Z", "M2.75 13.5c.6-2.4 2.7-3.75 5.25-3.75s4.65 1.35 5.25 3.75"],
        Icon::Lock => &["M4 7h8a1 1 0 0 1 1 1v4.5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1Z", "M5.5 7V5a2.5 2.5 0 0 1 5 0v2"],
        Icon::Sliders => &["M2.5 4.5h6M11.5 4.5h2", "M2.5 11.5h2M7.5 11.5h6", "M10 3v3", "M6 10v3"],
        Icon::Key => &["M5.5 10.5a2.75 2.75 0 1 0 0-5.5 2.75 2.75 0 0 0 0 5.5Z", "M8.25 7.75h6", "M12.25 7.75v2", "M14.25 7.75v1.5"],
        Icon::Shield => &["M8 1.75 13 3.5v4c0 3-2.1 5.4-5 6.75C5.1 12.9 3 10.5 3 7.5v-4L8 1.75Z", "M5.75 8l1.6 1.6L10.5 6.5"],
    };
    rsx! {
        svg {
            class: "account-nav-icon",
            width: "16",
            height: "16",
            view_box: "0 0 16 16",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.4",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            for d in paths {
                path { d: *d }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Form plumbing, shared by the sections
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum FormStatus {
    Idle,
    Saving,
    Saved(&'static str),
    Failed(String),
}

#[component]
fn StatusLine(status: Signal<FormStatus>) -> Element {
    match status() {
        FormStatus::Saved(message) => rsx! { p { class: "form-saved", role: "status", "{message}" } },
        FormStatus::Failed(message) => rsx! { p { class: "form-error", role: "alert", "{message}" } },
        FormStatus::Idle | FormStatus::Saving => rsx! {},
    }
}

#[component]
fn SubmitButton(status: Signal<FormStatus>, disabled: bool, label: &'static str) -> Element {
    let saving = status() == FormStatus::Saving;
    rsx! {
        button {
            class: "button button-primary",
            r#type: "submit",
            disabled: saving || disabled,
            if saving { "Saving…" } else { "{label}" }
        }
    }
}
