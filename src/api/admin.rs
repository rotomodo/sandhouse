//! The admin page: reviewing reports and suspending accounts. Only for
//! accounts with `users.is_superuser`; everyone else gets a 404, as if the
//! endpoints weren't there. Make someone an admin with SQL (see
//! docs/guides/admin.md).

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::{safety::ReportView, user::PublicUser};

#[cfg(feature = "server")]
use crate::{
    models::safety::ReportStatus,
    server::{auth::session::CurrentUser, db, error::OrInternal, state::AppState},
};
#[cfg(feature = "server")]
use axum::Extension;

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
    let report = db::reports::find(&state.db, id).await.or_internal()?;
    let report = report.or_not_found("no such report")?;
    db::reports::remove_content(&state.db, report.target_kind, report.target_id).await.or_internal()?;
    db::reports::resolve(&state.db, id, ReportStatus::Actioned, user.0.id).await.or_internal()?;
    tracing::info!(admin = %user.0.id, report = %id, kind = ?report.target_kind, "removed reported content");
    Ok(())
}

/// Suspends whoever the report is about and closes its reports: they're
/// signed out everywhere, can't sign in, and their posts and profile are
/// hidden.
#[post("/api/admin/reports/{id}/suspend", user: CurrentUser, state: Extension<AppState>)]
pub async fn suspend_reported(id: Uuid) -> Result<(), HttpError> {
    ensure_admin(&user)?;
    let report = db::reports::find(&state.db, id).await.or_internal()?;
    let report = report.or_not_found("no such report")?;
    let subject = report.subject_id.or_not_found("that account is already gone")?;
    let suspended = db::reports::suspend(&state.db, subject).await.or_internal()?;
    suspended.or_bad_request("that account is already suspended, or is an admin")?;
    db::reports::resolve(&state.db, id, ReportStatus::Actioned, user.0.id).await.or_internal()?;
    tracing::warn!(admin = %user.0.id, user_id = %subject, report = %id, "suspended an account");
    Ok(())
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

/// 404 for anyone but an admin.
#[cfg(feature = "server")]
fn ensure_admin(user: &CurrentUser) -> Result<(), HttpError> {
    user.0.is_superuser.or_not_found("not found")
}
