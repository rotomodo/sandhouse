//! `/admin/...`, laid out like Django's admin: a sidebar of sections beside
//! the page, a trail back up above each one, lists narrowed by filters kept
//! in the address. Only admins (`users.is_superuser`) see anything; the
//! server enforces it (every endpoint answers anyone else with `None` or a
//! 404), the pages just say so.
//!
//! - **Overview** (`/admin`): totals, open reports, this month's sources.
//! - **Reports** and **Suspended** (`reports`): moderation.
//! - **Users** and each account's page (`users`).
//! - **Sources** (`sources`): which links brought people, and how far they
//!   got.

mod reports;
mod sources;
mod users;

use chrono::{DateTime, Utc};
use dioxus::prelude::*;

use crate::{
    Route,
    cache::loaded,
    components::{
        LoadingBoundary, TopBar,
        icon::{self, Icon},
    },
    error_text,
    shell::use_me,
};
use models::admin::{Since, UserCounts};

pub use reports::{AdminReports, AdminSuspended};
pub use sources::AdminSources;
pub use users::{AdminUserPage, AdminUsers};

const NOT_ADMIN: &str = "This page is for SandHouse admins.";

/// The frame every admin page sits in: the sidebar (for admins) and the
/// page beside it.
#[component]
pub fn AdminLayout() -> Element {
    let is_admin = use_me().is_some_and(|me| me.is_superuser);
    rsx! {
        document::Title { "Admin · SandHouse" }
        TopBar {}
        div { class: "admin",
            if is_admin {
                AdminNav {}
            }
            main { class: "admin-main", LoadingBoundary { Outlet::<Route> {} } }
        }
    }
}

/// The sections, grouped as Django groups its apps.
#[component]
fn AdminNav() -> Element {
    let route = use_route::<Route>();
    let groups = [
        ("", vec![NavItem::new(Route::Admin {}, "Overview", icon::HOME)]),
        (
            "Moderation",
            vec![
                NavItem::new(Route::AdminReports {}, "Reports", icon::FLAG),
                NavItem::new(Route::AdminSuspended {}, "Suspended", icon::LOCK),
            ],
        ),
        ("People", vec![NavItem::new(users_route(), "Users", icon::PEOPLE)]),
        ("Growth", vec![NavItem::new(Route::AdminSources { since: String::new() }, "Sign-up sources", icon::LINK)]),
    ];
    // A user's own page belongs to Users.
    let current = match &route {
        Route::AdminUserPage { .. } => users_route(),
        other => other.clone(),
    };

    rsx! {
        nav { class: "admin-nav", "aria-label": "Admin",
            p { class: "admin-nav-brand",
                Icon { paths: icon::SHIELD, size: 16 }
                "SandHouse admin"
            }
            for (heading, items) in groups {
                div { key: "{heading}", class: "admin-nav-group",
                    if !heading.is_empty() {
                        p { class: "admin-nav-heading", "{heading}" }
                    }
                    ul {
                        for NavItem { to, label, icon: paths } in items {
                            li { key: "{label}",
                                Link {
                                    // Filters are part of some routes, so match
                                    // on the section, not the whole route.
                                    class: if std::mem::discriminant(&current) == std::mem::discriminant(&to) { "admin-nav-item admin-nav-item-active" } else { "admin-nav-item" },
                                    to,
                                    Icon { paths, size: 16 }
                                    "{label}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One of the sidebar's sections.
struct NavItem {
    to: Route,
    label: &'static str,
    icon: &'static [&'static str],
}

impl NavItem {
    fn new(to: Route, label: &'static str, icon: &'static [&'static str]) -> Self {
        Self { to, label, icon }
    }
}

/// Users with no filter.
fn users_route() -> Route {
    Route::AdminUsers {
        q: String::new(),
        source: String::new(),
        sign_in: String::new(),
        status: String::new(),
        joined: String::new(),
    }
}

/// The trail back up (Django's breadcrumbs) and the page's heading.
#[component]
fn PageHead(title: String, trail: Vec<(Route, &'static str)>, children: Element) -> Element {
    rsx! {
        header { class: "admin-head",
            nav { class: "admin-crumbs", "aria-label": "Breadcrumb",
                Link { to: Route::Admin {}, "Admin" }
                for (to, label) in trail {
                    span { "aria-hidden": "true", "›" }
                    Link { to, "{label}" }
                }
            }
            div { class: "admin-head-row",
                h1 { "{title}" }
                {children}
            }
        }
    }
}

/// `/admin`: what needs looking at, and how sign-ups are going.
#[component]
pub fn Admin() -> Element {
    let counts = use_resource(|| async { api::admin::user_counts().await.map_err(|err| error_text(&err)) });
    let reports = use_resource(|| async { api::admin::open_reports().await.map_err(|err| error_text(&err)) });
    let sources = use_resource(|| async {
        api::admin::source_report(Since::Month.slug().to_owned()).await.map_err(|err| error_text(&err))
    });

    let counts = match loaded(counts, "load the totals") {
        Err(shown) => return shown,
        Ok(None) => return rsx! { p { class: "feed-note", "{NOT_ADMIN}" } },
        Ok(Some(counts)) => counts,
    };
    let open = reports.read().as_ref().and_then(|r| r.as_ref().ok()).cloned().flatten().map(|list| list.len());
    let top = sources.read().as_ref().and_then(|r| r.as_ref().ok()).cloned().flatten().map(|report| report.funnel);

    rsx! {
        PageHead { title: "Overview", trail: vec![] }
        UserTotals { counts }
        div { class: "admin-cards",
            section { class: "admin-card",
                h2 { "Moderation" }
                match open {
                    None => rsx! { p { class: "form-hint", "…" } },
                    Some(0) => rsx! { p { class: "admin-big", "0" } p { class: "form-hint", "No open reports." } },
                    Some(n) => rsx! {
                        p { class: "admin-big admin-bad", "{n}" }
                        p { class: "form-hint", if n == 1 { "open report" } else { "open reports" } }
                    },
                }
                Link { class: "admin-card-link", to: Route::AdminReports {}, "Review reports →" }
            }
            section { class: "admin-card admin-card-wide",
                h2 { "Sign-ups by source, past 30 days" }
                match top {
                    None => rsx! { p { class: "form-hint", "…" } },
                    Some(rows) if rows.is_empty() => rsx! { p { class: "form-hint", "No sign-ups." } },
                    Some(rows) => {
                        let most = rows.iter().map(|row| row.signups).max().unwrap_or(1).max(1);
                        rsx! {
                            ul { class: "admin-bars",
                                for row in rows.into_iter().take(6) {
                                    li { key: "{row.source.as_deref().unwrap_or_default()}",
                                        sources::SourceName { source: row.source.clone() }
                                        span { class: "admin-bar-track",
                                            span { class: "admin-bar-fill", style: "width: {row.signups * 100 / most}%" }
                                        }
                                        span { class: "admin-num", "{row.signups}" }
                                    }
                                }
                            }
                        }
                    }
                }
                Link { class: "admin-card-link", to: Route::AdminSources { since: String::new() }, "All sources →" }
            }
        }
    }
}

#[component]
fn UserTotals(counts: UserCounts) -> Element {
    let tiles = [
        ("Accounts", counts.accounts),
        ("Verified email", counts.verified),
        ("New this week", counts.new_this_week),
        ("New this month", counts.new_this_month),
        ("Guests", counts.guests),
    ];
    rsx! {
        dl { class: "admin-stats",
            for (label, value) in tiles {
                div { key: "{label}", class: "admin-stat",
                    dt { "{label}" }
                    dd { "{value}" }
                }
            }
        }
    }
}

/// A time, with the exact moment on hover.
#[component]
fn When(at: DateTime<Utc>, text: String) -> Element {
    let exact = exact(at);
    rsx! {
        time { datetime: "{at.to_rfc3339()}", title: "{exact}", "{text}" }
    }
}

fn exact(at: DateTime<Utc>) -> String {
    at.format("%b %-d, %Y, %H:%M UTC").to_string()
}

fn day(at: DateTime<Utc>) -> String {
    at.format("%b %-d, %Y").to_string()
}
