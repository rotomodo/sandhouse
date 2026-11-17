//! `/admin`, in two tabs. **Reports**: open reports, oldest first, with what
//! can be done about each (dismiss, remove the content, suspend the
//! account), and the list of suspended accounts. **Users**: every
//! signed-up account, newest first, with totals and a search. Only admins
//! (`users.is_superuser`) see anything; the server enforces it, the page
//! just says so.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    Route,
    cache::loaded,
    components::{
        Avatar, ErrorLine, Footer, TopBar, ago,
        icon::{self, Icon},
        use_mutation,
    },
    error_text,
};
use models::{
    admin::{AdminUser, USERS_PAGE, UserCounts},
    safety::{ReportTarget, ReportView},
};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Reports,
    Users,
}

#[component]
pub fn Admin() -> Element {
    let mut tab = use_signal(|| Tab::Reports);

    rsx! {
        document::Title { "Admin · SandHouse" }
        TopBar {}
        main { class: "admin-page",
            header { class: "admin-head",
                h1 { "Admin" }
                div { class: "segmented", role: "tablist", "aria-label": "Admin sections",
                    for (which, label) in [(Tab::Reports, "Reports"), (Tab::Users, "Users")] {
                        button {
                            key: "{label}",
                            class: if tab() == which { "segmented-on" } else { "" },
                            r#type: "button",
                            role: "tab",
                            "aria-selected": tab() == which,
                            onclick: move |_| tab.set(which),
                            "{label}"
                        }
                    }
                }
            }
            match tab() {
                Tab::Reports => rsx! { Reports {} },
                Tab::Users => rsx! { Users {} },
            }
        }
        Footer {}
    }
}

const NOT_ADMIN: &str = "This page is for SandHouse admins.";

#[component]
fn Reports() -> Element {
    let mut reports = use_resource(|| async { api::admin::open_reports().await.map_err(|err| error_text(&err)) });
    let mut suspended = use_resource(|| async { api::admin::suspended_users().await.map_err(|err| error_text(&err)) });
    let refresh = move |_| {
        reports.restart();
        suspended.restart();
    };

    match loaded(reports, "load reports") {
        Err(shown) => shown,
        Ok(None) => rsx! { p { class: "feed-note", "{NOT_ADMIN}" } },
        Ok(Some(list)) => rsx! {
            section { "aria-labelledby": "reports-heading",
                h2 { id: "reports-heading", "Open reports ({list.len()})" }
                if list.is_empty() {
                    p { class: "form-hint", "Nothing to review." }
                }
                for report in list {
                    ReportCard { key: "{report.id}", report, on_done: refresh }
                }
            }
            SuspendedList { suspended: suspended.read().clone().and_then(|r| r.ok()).flatten().unwrap_or_default(), on_done: refresh }
        },
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Dismiss,
    Remove,
    Suspend,
}

#[component]
fn ReportCard(report: ReportView, on_done: EventHandler<()>) -> Element {
    let review = use_mutation();
    let id = report.id;
    let busy = review.busy;

    let act = move |action: Action| {
        let call = async move {
            match action {
                Action::Dismiss => api::admin::dismiss_report(id).await,
                Action::Remove => api::admin::remove_reported(id).await,
                Action::Suspend => api::admin::suspend_reported(id).await,
            }
        };
        review.run(call, move |()| on_done.call(()));
    };

    let subject = report.subject.clone();
    rsx! {
        article { class: "card admin-report",
            header { class: "admin-report-head",
                span { class: "prop", "{report.target_kind.label()}" }
                strong { "{report.reason.label()}" }
                if report.same_target_count > 1 {
                    span { class: "admin-report-count", "{report.same_target_count} reports" }
                }
                time { class: "post-sub", datetime: "{report.created_at.to_rfc3339()}", "{ago(report.created_at)}" }
            }
            blockquote { class: "admin-excerpt", "{report.excerpt}" }
            if let Some(note) = &report.note {
                p { class: "admin-note", "Reporter's note: {note}" }
            }
            p { class: "form-hint",
                "Reported by "
                Link { to: Route::Profile { handle: report.reporter.handle() }, "{report.reporter.display_name()}" }
                match &subject {
                    Some(who) => rsx! {
                        " · about "
                        Link { to: Route::Profile { handle: who.handle() }, "{who.display_name()}" }
                        if report.subject_suspended { " (suspended)" }
                    },
                    None => rsx! { " · that account is gone" },
                }
            }
            div { class: "report-actions",
                button { class: "button button-ghost button-small", r#type: "button", disabled: busy(),
                    onclick: move |_| act(Action::Dismiss), "Dismiss"
                }
                if report.target_kind != ReportTarget::User {
                    button { class: "button button-danger button-small", r#type: "button", disabled: busy(),
                        onclick: move |_| act(Action::Remove), "Remove {report.target_kind.label().to_lowercase()}"
                    }
                }
                if subject.is_some() && !report.subject_suspended {
                    button { class: "button button-danger button-small", r#type: "button", disabled: busy(),
                        onclick: move |_| act(Action::Suspend), "Suspend account"
                    }
                }
            }
            ErrorLine { error: review.error() }
        }
    }
}

#[component]
fn SuspendedList(
    suspended: Vec<(models::user::PublicUser, chrono::DateTime<chrono::Utc>)>,
    on_done: EventHandler<()>,
) -> Element {
    rsx! {
        section { class: "admin-suspended", "aria-labelledby": "suspended-heading",
            h2 { id: "suspended-heading", "Suspended accounts ({suspended.len()})" }
            if suspended.is_empty() {
                p { class: "form-hint", "None." }
            }
            ul { class: "blocked-list",
                for (user, at) in suspended {
                    SuspendedRow { key: "{user.id}", id: user.id, name: user.display_name().to_owned(), since: ago(at), on_done }
                }
            }
        }
    }
}

#[component]
fn SuspendedRow(id: Uuid, name: String, since: String, on_done: EventHandler<()>) -> Element {
    let unsuspend = use_mutation();
    let lift = move |_| {
        unsuspend.clear();
        unsuspend.run(api::admin::unsuspend_user(id), move |()| on_done.call(()));
    };
    rsx! {
        li { class: "blocked-row",
            span { class: "blocked-who", "{name}" }
            span { class: "form-hint", "suspended {since}" }
            button { class: "button button-ghost button-small", r#type: "button", disabled: unsuspend.busy(), onclick: lift, "Lift suspension" }
            ErrorLine { error: unsuspend.error() }
        }
    }
}

/// Every signed-up account, newest first, a page at a time, with totals
/// above and a search by email or username.
#[component]
fn Users() -> Element {
    let counts = use_resource(|| async { api::admin::user_counts().await.map_err(|err| error_text(&err)) });
    let mut typed = use_signal(String::new);
    let mut search = use_signal(String::new);
    let first = use_resource(move || async move {
        api::admin::list_users(Some(search()), None).await.map_err(|err| error_text(&err))
    });
    // Pages after the first, from "Show more"; emptied by a new search.
    let mut more = use_signal(Vec::<AdminUser>::new);
    let mut exhausted = use_signal(|| false);
    let load_more = use_mutation();

    let page = match loaded(first, "load accounts") {
        Err(shown) => return shown,
        Ok(None) => return rsx! { p { class: "feed-note", "{NOT_ADMIN}" } },
        Ok(Some(page)) => page,
    };
    let full_page = |len: usize| i64::try_from(len).is_ok_and(|len| len >= USERS_PAGE);
    let has_more = full_page(page.len()) && !exhausted();
    let rows: Vec<AdminUser> = page.into_iter().chain(more.read().iter().cloned()).collect();
    let oldest = rows.last().map(|row| row.created_at);
    let totals = counts.read().as_ref().and_then(|result| result.as_ref().ok()).copied().flatten();

    let show_more = move |_| {
        let Some(before) = oldest else { return };
        load_more.clear();
        load_more.run(api::admin::list_users(Some(search()), Some(before)), move |next: Option<Vec<AdminUser>>| {
            let next = next.unwrap_or_default();
            if !full_page(next.len()) {
                exhausted.set(true);
            }
            more.write().extend(next);
        });
    };

    rsx! {
        if let Some(counts) = totals {
            UserTotals { counts }
        }
        form {
            class: "search admin-search",
            role: "search",
            onsubmit: move |evt| {
                evt.prevent_default();
                more.set(Vec::new());
                exhausted.set(false);
                search.set(typed().trim().to_owned());
            },
            Icon { paths: icon::SEARCH, size: 16 }
            input {
                r#type: "search",
                placeholder: "Email or username",
                "aria-label": "Search accounts",
                value: "{typed}",
                oninput: move |evt| typed.set(evt.value()),
            }
        }
        if rows.is_empty() {
            p { class: "form-hint", "No accounts found." }
        } else {
            div { class: "admin-table-wrap",
                table { class: "admin-table",
                    thead {
                        tr {
                            th { scope: "col", "Account" }
                            th { scope: "col", "Joined" }
                            th { scope: "col", "Sign-in" }
                            th { scope: "col", "Using it for" }
                            th { scope: "col", class: "admin-num", "Boards" }
                            th { scope: "col", "Last sign-in" }
                        }
                    }
                    tbody {
                        for account in rows {
                            UserRow { key: "{account.user.id}", account }
                        }
                    }
                }
            }
        }
        if has_more {
            button { class: "button button-ghost admin-more", r#type: "button", disabled: load_more.busy(), onclick: show_more,
                "Show more"
            }
        }
        ErrorLine { error: load_more.error() }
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

#[component]
fn UserRow(account: AdminUser) -> Element {
    let user = &account.user;
    let joined = account.created_at;
    let sign_in = account.sign_in.iter().map(|way| sign_in_label(way)).collect::<Vec<_>>().join(", ");
    let using_for = account.intent.map(|intent| intent.label());
    let who = match (account.member, &account.school) {
        (Some(member), Some(school)) => Some(format!("{} · {school}", member.label())),
        (Some(member), None) => Some(member.label().to_owned()),
        (None, Some(school)) => Some(school.clone()),
        (None, None) => None,
    };

    rsx! {
        tr {
            td {
                div { class: "admin-who",
                    Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 28 }
                    div { class: "admin-who-text",
                        Link { to: Route::Profile { handle: user.handle() },
                            match &user.username {
                                Some(name) => rsx! { "{name}" },
                                None => rsx! { span { class: "form-hint", "No username" } },
                            }
                        }
                        span { class: "admin-email", "{account.email}" }
                        span { class: "admin-badges",
                            if account.is_superuser {
                                span { class: "prop", "Admin" }
                            }
                            if account.suspended {
                                span { class: "prop admin-bad", "Suspended" }
                            }
                            if !account.email_verified {
                                span { class: "prop", "Unverified" }
                            }
                            if account.verified_student() {
                                span { class: "prop", "Student ✓" }
                            }
                        }
                    }
                }
            }
            td { When { at: joined, text: joined.format("%b %-d, %Y").to_string() } }
            td { "{sign_in}" }
            td {
                if let Some(intent) = using_for {
                    div { "{intent}" }
                }
                if let Some(who) = who {
                    div { class: "form-hint", "{who}" }
                }
            }
            td { class: "admin-num", "{account.boards}" }
            td {
                match account.last_sign_in {
                    Some(at) => rsx! { When { at, text: ago(at) } },
                    None => rsx! { span { class: "form-hint", "—" } },
                }
            }
        }
    }
}

/// A time, with the exact moment on hover.
#[component]
fn When(at: DateTime<Utc>, text: String) -> Element {
    let exact = at.format("%b %-d, %Y, %H:%M UTC").to_string();
    rsx! {
        time { datetime: "{at.to_rfc3339()}", title: "{exact}", "{text}" }
    }
}

fn sign_in_label(way: &str) -> &str {
    match way {
        "password" => "Password",
        "google" => "Google",
        "apple" => "Apple",
        other => other,
    }
}
