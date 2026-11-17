//! Reports, and what admins do about them: dismiss, remove the content, or
//! suspend its author.

use chrono::{DateTime, Utc};
use sqlx::{Acquire, PgExecutor, PgPool, Postgres, types::Uuid};

use super::Affects;
use models::{
    safety::{ReportReason, ReportStatus, ReportTarget, ReportView},
    user::PublicUser,
};

/// What's being reported: whose it is and its text, which the report keeps.
pub struct Target {
    pub subject: Uuid,
    pub excerpt: String,
}

/// Looks up the thing `reporter` wants to report. `None` if it doesn't
/// exist or isn't theirs to see (a message from a conversation they're not
/// in, an account that's already suspended).
pub async fn target(db: &PgPool, reporter: Uuid, kind: ReportTarget, id: Uuid) -> sqlx::Result<Option<Target>> {
    let row = match kind {
        ReportTarget::User => sqlx::query!(
            r#"SELECT id AS "subject!",
                          left(coalesce(username, '(no username)') || coalesce(E'\n' || bio, ''), 2000) AS "excerpt!"
                   FROM users WHERE id = $1 AND suspended_at IS NULL"#,
            id,
        )
        .fetch_optional(db)
        .await?
        .map(|r| (r.subject, r.excerpt)),
        ReportTarget::Post => sqlx::query!(
            r#"SELECT author_id AS "subject!", left(title || E'\n\n' || body, 2000) AS "excerpt!"
                   FROM posts WHERE id = $1"#,
            id,
        )
        .fetch_optional(db)
        .await?
        .map(|r| (r.subject, r.excerpt)),
        ReportTarget::Comment => sqlx::query!(
            r#"SELECT author_id AS "subject!", left(body, 2000) AS "excerpt!"
                   FROM post_comments WHERE id = $1"#,
            id,
        )
        .fetch_optional(db)
        .await?
        .map(|r| (r.subject, r.excerpt)),
        ReportTarget::Message => sqlx::query!(
            r#"SELECT m.author_id AS "subject!", left(m.body, 2000) AS "excerpt!"
                   FROM channel_messages m
                   WHERE m.id = $1 AND m.deleted_at IS NULL AND chat_sees(m.channel_id, $2)"#,
            id,
            reporter,
        )
        .fetch_optional(db)
        .await?
        .map(|r| (r.subject, r.excerpt)),
    };
    Ok(row.map(|(subject, excerpt)| Target { subject, excerpt }))
}

/// Files a report, or refreshes `reporter`'s earlier one on the same thing
/// (new reason, note and excerpt, back to open).
#[allow(clippy::too_many_arguments)]
pub async fn create(
    db: &PgPool,
    reporter: Uuid,
    kind: ReportTarget,
    id: Uuid,
    target: &Target,
    reason: ReportReason,
    note: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO reports (reporter_id, target_kind, target_id, subject_id, reason, note, excerpt)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (reporter_id, target_kind, target_id) DO UPDATE
         SET reason = EXCLUDED.reason, note = EXCLUDED.note, excerpt = EXCLUDED.excerpt,
             status = 'open', created_at = now(), resolved_at = NULL, resolved_by = NULL",
        reporter,
        kind as ReportTarget,
        id,
        target.subject,
        reason as ReportReason,
        note,
        target.excerpt,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Reports `reporter` filed in the last hour.
pub async fn filed_last_hour(db: &PgPool, reporter: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM reports
           WHERE reporter_id = $1 AND created_at > now() - interval '1 hour'"#,
        reporter,
    )
    .fetch_one(db)
    .await
}

/// Open reports, oldest first, so nothing waits forever.
pub async fn open(db: &PgPool, limit: i64) -> sqlx::Result<Vec<ReportView>> {
    let rows = sqlx::query!(
        r#"SELECT r.id, r.target_kind AS "target_kind: ReportTarget", r.target_id,
                  r.reason AS "reason: ReportReason", r.note, r.excerpt, r.created_at,
                  rep.id AS reporter_id, rep.username AS reporter_username,
                  rep.avatar_url AS reporter_avatar_url,
                  s.id AS "subject_id?", s.username AS "subject_username?",
                  s.avatar_url AS "subject_avatar_url?",
                  (s.suspended_at IS NOT NULL) AS "subject_suspended?",
                  (SELECT count(*) FROM reports o
                   WHERE o.target_kind = r.target_kind AND o.target_id = r.target_id
                     AND o.status = 'open') AS "same_target_count!"
           FROM reports r
           JOIN users rep ON rep.id = r.reporter_id
           LEFT JOIN users s ON s.id = r.subject_id
           WHERE r.status = 'open'
           ORDER BY r.created_at
           LIMIT $1"#,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| ReportView {
            id: r.id,
            target_kind: r.target_kind,
            target_id: r.target_id,
            reason: r.reason,
            note: r.note,
            excerpt: r.excerpt,
            reporter: PublicUser::new(r.reporter_id, r.reporter_username, r.reporter_avatar_url),
            subject: PublicUser::maybe(r.subject_id, r.subject_username, r.subject_avatar_url),
            subject_suspended: r.subject_suspended.unwrap_or(false),
            same_target_count: r.same_target_count,
            created_at: r.created_at,
        })
        .collect())
}

pub struct ReportRef {
    pub target_kind: ReportTarget,
    pub target_id: Uuid,
    pub subject_id: Option<Uuid>,
}

pub async fn find(db: impl PgExecutor<'_>, id: Uuid) -> sqlx::Result<Option<ReportRef>> {
    sqlx::query_as!(
        ReportRef,
        r#"SELECT target_kind AS "target_kind: ReportTarget", target_id, subject_id
           FROM reports WHERE id = $1"#,
        id,
    )
    .fetch_optional(db)
    .await
}

/// Closes every open report on the same thing as report `id`: dealing with
/// one deals with them all. Returns how many it closed.
pub async fn resolve(db: impl PgExecutor<'_>, id: Uuid, status: ReportStatus, admin: Uuid) -> sqlx::Result<u64> {
    let result = sqlx::query!(
        "UPDATE reports o SET status = $2, resolved_at = now(), resolved_by = $3
         FROM reports r
         WHERE r.id = $1 AND o.status = 'open'
           AND o.target_kind = r.target_kind AND o.target_id = r.target_id",
        id,
        status as ReportStatus,
        admin,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

/// Deletes reported content, whoever wrote it. `false` if it was already
/// gone; a user can't be "removed" this way (suspend them instead).
pub async fn remove_content(
    db: impl Acquire<'_, Database = Postgres>,
    kind: ReportTarget,
    id: Uuid,
) -> sqlx::Result<bool> {
    if let ReportTarget::User = kind {
        return Ok(false);
    }
    let mut conn = db.acquire().await?;
    match kind {
        ReportTarget::User => Ok(false),
        ReportTarget::Post => sqlx::query!("DELETE FROM posts WHERE id = $1", id).any(&mut *conn).await,
        ReportTarget::Comment => sqlx::query!("DELETE FROM post_comments WHERE id = $1", id).any(&mut *conn).await,
        ReportTarget::Message => super::channels::remove(&mut *conn, id).await,
    }
}

/// Deletes what report `id` is about and closes every open report on it,
/// in one go. What it was, or `None` if there's no such report.
pub async fn remove_reported(db: &PgPool, id: Uuid, admin: Uuid) -> sqlx::Result<Option<ReportTarget>> {
    let mut tx = db.begin().await?;
    let Some(report) = find(&mut *tx, id).await? else {
        return Ok(None);
    };
    remove_content(&mut *tx, report.target_kind, report.target_id).await?;
    resolve(&mut *tx, id, ReportStatus::Actioned, admin).await?;
    tx.commit().await?;
    Ok(Some(report.target_kind))
}

/// What came of `suspend_reported`.
#[derive(Debug, PartialEq)]
pub enum Suspension {
    /// No such report.
    NoReport,
    /// The account it's about has since been deleted.
    NoAccount,
    /// They're suspended already, or an admin: nothing changed.
    Unchanged,
    /// This account is suspended now, and the reports on it are closed.
    Suspended(Uuid),
}

/// Suspends whoever report `id` is about (`suspend`) and closes every open
/// report on the same thing, in one go.
pub async fn suspend_reported(db: &PgPool, id: Uuid, admin: Uuid) -> sqlx::Result<Suspension> {
    let mut tx = db.begin().await?;
    let Some(report) = find(&mut *tx, id).await? else {
        return Ok(Suspension::NoReport);
    };
    let Some(subject) = report.subject_id else {
        return Ok(Suspension::NoAccount);
    };
    if !suspend(&mut *tx, subject).await? {
        return Ok(Suspension::Unchanged);
    }
    resolve(&mut *tx, id, ReportStatus::Actioned, admin).await?;
    tx.commit().await?;
    Ok(Suspension::Suspended(subject))
}

/// Suspends an account and ends its sessions. Admins can't be suspended
/// this way, so nobody locks the last admin out by mistake.
pub async fn suspend(db: impl Acquire<'_, Database = Postgres>, user: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let suspended = sqlx::query_scalar!(
        r#"UPDATE users SET suspended_at = now()
           WHERE id = $1 AND NOT is_superuser AND suspended_at IS NULL
           RETURNING suspended_at AS "at!""#,
        user,
    )
    .fetch_optional(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM sessions WHERE user_id = $1", user).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(suspended.is_some())
}

pub async fn unsuspend(db: &PgPool, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("UPDATE users SET suspended_at = NULL WHERE id = $1 AND suspended_at IS NOT NULL", user).any(db).await
}

/// Accounts that are suspended right now, most recent first, so they can be
/// lifted.
pub async fn suspended(db: &PgPool) -> sqlx::Result<Vec<(PublicUser, DateTime<Utc>)>> {
    let rows = sqlx::query!(
        r#"SELECT id, username, avatar_url, suspended_at AS "suspended_at!"
           FROM users WHERE suspended_at IS NOT NULL
           ORDER BY suspended_at DESC LIMIT 200"#,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| (PublicUser::new(r.id, r.username, r.avatar_url), r.suspended_at)).collect())
}
