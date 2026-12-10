//! The admin pages: reviewing reports, suspending accounts, the list of
//! accounts and each one's page, and where sign-ups came from. Only for
//! accounts with `users.is_superuser`; everyone else gets a 404, as if the
//! endpoints weren't there. Make someone an admin with SQL (see
//! docs/guides/admin.md).

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use models::{
    admin::{AdminUser, AdminUserDetail, SourceReport, UserCounts},
    safety::ReportView,
    user::PublicUser,
};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    auth::session::CurrentUser,
    db::{self, reports::Suspension},
    error::{Found, OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use models::{
    admin::{Since, USERS_PAGE, UserFilter},
    safety::ReportStatus,
};

/// Open reports shown at once; the oldest come first.
pub const REPORTS_PAGE: i64 = 100;

/// Open reports, oldest first. `None` for non-admins, so the page can say
/// so without an error.
#[get("/api/admin/reports", user: CurrentUser, state: Extension<AppState>)]
pub async fn open_reports() -> Result<Option<Vec<ReportView>>, HttpError> {
    if !user.0.is_superuser {
        return Ok(None);
    }
    db::reports::open(&state.db, REPORTS_PAGE).await.or_internal().map(Some)
}

/// Closes the report (and others on the same thing) without doing anything.
#[post("/api/admin/reports/{id}/dismiss", user: CurrentUser, state: Extension<AppState>)]
pub async fn dismiss_report(id: Uuid) -> Result<(), HttpError> {
    ensure_admin(&user)?;
    db::reports::resolve(&state.db, id, ReportStatus::Dismissed, user.0.id).await.or_internal()?;
    tracing::info!(admin = %user.0.id, report = %id, "dismissed a report");
    Ok(())
}

/// Deletes the reported post, comment or message, and closes its reports.
#[post("/api/admin/reports/{id}/remove", user: CurrentUser, state: Extension<AppState>)]
pub async fn remove_reported(id: Uuid) -> Result<(), HttpError> {
    ensure_admin(&user)?;
    let kind = db::reports::remove_reported(&state.db, id, user.0.id).await.found_or("no such report")?;
    tracing::info!(admin = %user.0.id, report = %id, ?kind, "removed reported content");
    Ok(())
}

/// Suspends whoever the report is about and closes its reports: they're
/// signed out everywhere, can't sign in, and their posts and profile are
/// hidden.
#[post("/api/admin/reports/{id}/suspend", user: CurrentUser, state: Extension<AppState>)]
pub async fn suspend_reported(id: Uuid) -> Result<(), HttpError> {
    ensure_admin(&user)?;
    match db::reports::suspend_reported(&state.db, id, user.0.id).await.or_internal()? {
        Suspension::NoReport => Err(HttpError::new(StatusCode::NOT_FOUND, "no such report")),
        Suspension::NoAccount => Err(HttpError::new(StatusCode::NOT_FOUND, "that account is already gone")),
        Suspension::Unchanged => Err(bad_request("that account is already suspended, or is an admin")),
        Suspension::Suspended(subject) => {
            tracing::warn!(admin = %user.0.id, user_id = %subject, report = %id, "suspended an account");
            Ok(())
        }
    }
}

/// Suspended accounts, most recent first; `None` for non-admins.
#[get("/api/admin/suspended", user: CurrentUser, state: Extension<AppState>)]
pub async fn suspended_users() -> Result<Option<Vec<(PublicUser, DateTime<Utc>)>>, HttpError> {
    if !user.0.is_superuser {
        return Ok(None);
    }
    db::reports::suspended(&state.db).await.or_internal().map(Some)
}

#[post("/api/admin/users/{id}/unsuspend", user: CurrentUser, state: Extension<AppState>)]
pub async fn unsuspend_user(id: Uuid) -> Result<(), HttpError> {
    ensure_admin(&user)?;
    db::reports::unsuspend(&state.db, id).await.or_internal()?;
    tracing::warn!(admin = %user.0.id, user_id = %id, "lifted a suspension");
    Ok(())
}

/// Signed-up accounts, newest first, `USERS_PAGE` at a time: those that
/// joined before `before` (the last of the page before) and pass the
/// filter, given as the Users page's address gives it (`UserFilter::parse`).
/// `None` for non-admins.
#[get("/api/admin/users?text&source&sign_in&status&joined&before", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_users(
    text: String,
    source: String,
    sign_in: String,
    status: String,
    joined: String,
    before: Option<DateTime<Utc>>,
) -> Result<Option<Vec<AdminUser>>, HttpError> {
    if !user.0.is_superuser {
        return Ok(None);
    }
    let filter = UserFilter::parse(&text, &source, &sign_in, &status, &joined)?;
    db::users::for_admin(&state.db, &filter, before, USERS_PAGE).await.or_internal().map(Some)
}

/// One account in full; `None` for non-admins, 404 for no such account.
#[get("/api/admin/users/{id}", user: CurrentUser, state: Extension<AppState>)]
pub async fn user_detail(id: Uuid) -> Result<Option<AdminUserDetail>, HttpError> {
    if !user.0.is_superuser {
        return Ok(None);
    }
    db::users::admin_detail(&state.db, id).await.found_or("no such account").map(Some)
}

/// Every sign-up tag seen and how many signed up with it, most first; `None`
/// for non-admins.
#[get("/api/admin/sources/tags", user: CurrentUser, state: Extension<AppState>)]
pub async fn source_tags() -> Result<Option<Vec<(String, i64)>>, HttpError> {
    if !user.0.is_superuser {
        return Ok(None);
    }
    db::signup_sources::tags(&state.db).await.or_internal().map(Some)
}

/// How far each source's sign-ups got, over `since` (a `Since` slug; empty
/// or unknown is all time), and the teams still going by source. `None`
/// for non-admins.
#[get("/api/admin/sources?since", user: CurrentUser, state: Extension<AppState>)]
pub async fn source_report(since: String) -> Result<Option<SourceReport>, HttpError> {
    if !user.0.is_superuser {
        return Ok(None);
    }
    let days = Since::from_slug(&since).map(Since::days);
    db::signup_sources::report(&state.db, days).await.or_internal().map(Some)
}

/// Totals over every account; `None` for non-admins.
#[get("/api/admin/users/counts", user: CurrentUser, state: Extension<AppState>)]
pub async fn user_counts() -> Result<Option<UserCounts>, HttpError> {
    if !user.0.is_superuser {
        return Ok(None);
    }
    db::users::counts(&state.db).await.or_internal().map(Some)
}

/// 404 for anyone but an admin.
#[cfg(feature = "server")]
fn ensure_admin(user: &CurrentUser) -> Result<(), HttpError> {
    user.0.is_superuser.or_not_found("not found")
}
