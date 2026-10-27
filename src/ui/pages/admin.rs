//! `/admin`: open reports, oldest first, with what can be done about each
//! (dismiss, remove the content, suspend the account), and the list of
//! suspended accounts. Only admins (`users.is_superuser`) see anything; the
//! server enforces it, the page just says so.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::safety::{ReportTarget, ReportView},
    ui::{Route, components::{Footer, TopBar, ago}, error_text},
};

#[component]
pub fn Admin() -> Element {
    let mut reports = use_resource(|| async { api::admin::open_reports().await.map_err(|err| error_text(&err)) });
    let mut suspended = use_resource(|| async { api::admin::suspended_users().await.map_err(|err| error_text(&err)) });
    let refresh = move |_| {
        reports.restart();
        suspended.restart();
    };

    let body = match &*reports.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't load reports: {err}" } },
        Some(Ok(None)) => rsx! { p { class: "feed-note", "This page is for SandHouse admins." } },
        Some(Ok(Some(list))) => rsx! {
            section { "aria-labelledby": "reports-heading",
                h2 { id: "reports-heading", "Open reports ({list.len()})" }
                if list.is_empty() {
                    p { class: "form-hint", "Nothing to review." }
                }
                for report in list.clone() {
                    ReportCard { key: "{report.id}", report, on_done: refresh }
                }
            }
            SuspendedList { suspended: suspended.read().clone().and_then(|r| r.ok()).flatten().unwrap_or_default(), on_done: refresh }
        },
    };

    rsx! {
        document::Title { "Admin · SandHouse" }
        TopBar {}
        main { class: "admin-page",
            h1 { "Admin" }
            {body}
        }
        Footer {}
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
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let id = report.id;

    let mut act = move |action: Action| {
        busy.set(true);
        spawn(async move {
            let result = match action {
                Action::Dismiss => api::admin::dismiss_report(id).await,
                Action::Remove => api::admin::remove_reported(id).await,
                Action::Suspend => api::admin::suspend_reported(id).await,
            };
            match result {
                Ok(()) => on_done.call(()),
                Err(err) => error.set(Some(error_text(&err))),
            }
            busy.set(false);
        });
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
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
        }
    }
}

#[component]
fn SuspendedList(suspended: Vec<(crate::models::user::PublicUser, chrono::DateTime<chrono::Utc>)>, on_done: EventHandler<()>) -> Element {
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
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let lift = move |_| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::admin::unsuspend_user(id).await {
                Ok(()) => on_done.call(()),
                Err(err) => error.set(Some(error_text(&err))),
            }
            busy.set(false);
        });
    };
    rsx! {
        li { class: "blocked-row",
            span { class: "blocked-who", "{name}" }
            span { class: "form-hint", "suspended {since}" }
            button { class: "button button-ghost button-small", r#type: "button", disabled: busy(), onclick: lift, "Lift suspension" }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
        }
    }
}
