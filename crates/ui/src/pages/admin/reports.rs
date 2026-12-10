//! Moderation: open reports, oldest first, with what can be done about
//! each (dismiss, remove the content, suspend the account), and the
//! suspended accounts.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{NOT_ADMIN, PageHead};
use crate::{
    Route,
    cache::loaded,
    components::{ErrorLine, ago, use_mutation},
    error_text,
};
use models::{
    safety::{ReportTarget, ReportView},
    user::PublicUser,
};

/// `/admin/reports`.
#[component]
pub fn AdminReports() -> Element {
    let mut reports = use_resource(|| async { api::admin::open_reports().await.map_err(|err| error_text(&err)) });

    match loaded(reports, "load reports") {
        Err(shown) => shown,
        Ok(None) => rsx! { p { class: "feed-note", "{NOT_ADMIN}" } },
        Ok(Some(list)) => rsx! {
            PageHead { title: "Open reports ({list.len()})", trail: vec![(Route::AdminReports {}, "Reports")] }
            if list.is_empty() {
                p { class: "form-hint", "Nothing to review." }
            }
            div { class: "admin-reports",
                for report in list {
                    ReportCard { key: "{report.id}", report, on_done: move |_| reports.restart() }
                }
            }
        },
    }
}

/// `/admin/suspended`: suspended accounts, most recent first.
#[component]
pub fn AdminSuspended() -> Element {
    let mut suspended = use_resource(|| async { api::admin::suspended_users().await.map_err(|err| error_text(&err)) });

    match loaded(suspended, "load suspended accounts") {
        Err(shown) => shown,
        Ok(None) => rsx! { p { class: "feed-note", "{NOT_ADMIN}" } },
        Ok(Some(list)) => rsx! {
            PageHead { title: "Suspended accounts ({list.len()})", trail: vec![(Route::AdminSuspended {}, "Suspended")] }
            SuspendedList { suspended: list, on_done: move |_| suspended.restart() }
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
                Link { to: Route::AdminUserPage { user: report.reporter.id }, "{report.reporter.display_name()}" }
                match &subject {
                    Some(who) => rsx! {
                        " · about "
                        Link { to: Route::AdminUserPage { user: who.id }, "{who.display_name()}" }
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
fn SuspendedList(suspended: Vec<(PublicUser, chrono::DateTime<chrono::Utc>)>, on_done: EventHandler<()>) -> Element {
    rsx! {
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

/// One suspended account, and lifting it; also on the account's own page.
#[component]
pub(super) fn SuspendedRow(id: Uuid, name: String, since: String, on_done: EventHandler<()>) -> Element {
    let unsuspend = use_mutation();
    let lift = move |_| {
        unsuspend.clear();
        unsuspend.run(api::admin::unsuspend_user(id), move |()| on_done.call(()));
    };
    rsx! {
        li { class: "blocked-row",
            Link { class: "blocked-who", to: Route::AdminUserPage { user: id }, "{name}" }
            span { class: "form-hint", if since.is_empty() { "suspended" } else { "suspended {since}" } }
            button { class: "button button-ghost button-small", r#type: "button", disabled: unsuspend.busy(), onclick: lift, "Lift suspension" }
            ErrorLine { error: unsuspend.error() }
        }
    }
}
