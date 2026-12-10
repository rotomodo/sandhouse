//! Which link brought someone (`signup_sources`): the `?src=` tag they
//! arrived with, noted when they make an account. How it's caught is
//! `signup_source`.

use models::admin::{SourceFunnel, SourceReport, SourceTeams};
use sqlx::{PgPool, types::Uuid};

/// Notes `source` for `user` if the account is new: made in the last ten
/// minutes, which every browser sign-up is, since it signs in straight after
/// making the account. An older account signing in again gets nothing, so a
/// tag picked up years after joining isn't taken for how they joined. The
/// first one noted stays.
pub async fn record(db: &PgPool, user: Uuid, source: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO signup_sources (user_id, source)
         SELECT id, $2 FROM users
         WHERE id = $1 AND NOT is_guest AND created_at > now() - interval '10 minutes'
         ON CONFLICT (user_id) DO NOTHING",
        user,
        source,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The tag `user` signed up with, if any.
pub async fn find(db: &PgPool, user: Uuid) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar!("SELECT source FROM signup_sources WHERE user_id = $1", user).fetch_optional(db).await
}

/// Every tag anyone signed up with, and how many did, most first: the
/// Users list's Source filter.
pub async fn tags(db: &PgPool) -> sqlx::Result<Vec<(String, i64)>> {
    let rows =
        sqlx::query!(r#"SELECT source, count(*) AS "signups!" FROM signup_sources GROUP BY source ORDER BY 2 DESC, 1"#)
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().map(|row| (row.source, row.signups)).collect())
}

/// The admin Sources page: `funnel` over the last `days`, and
/// `active_teams`.
pub async fn report(db: &PgPool, days: Option<i32>) -> sqlx::Result<SourceReport> {
    let (funnel, teams) = tokio::try_join!(funnel(db, days), active_teams(db))?;
    Ok(SourceReport { funnel, teams })
}

/// How far each source's sign-ups of the last `days` (all time for `None`)
/// got, most sign-ups first, untagged as `source: None`. The steps are the
/// ones docs/guides/signup-sources.md describes.
pub async fn funnel(db: &PgPool, days: Option<i32>) -> sqlx::Result<Vec<SourceFunnel>> {
    sqlx::query_as!(
        SourceFunnel,
        r#"WITH people AS (
               SELECT u.id, u.email_verified, s.source
               FROM users u
               LEFT JOIN signup_sources s ON s.user_id = u.id
               WHERE NOT u.is_guest AND NOT u.is_app
                 AND ($1::int IS NULL OR u.created_at > now() - make_interval(days => $1))
           )
           SELECT p.source AS "source?",
                  count(*) AS "signups!",
                  count(*) FILTER (WHERE p.email_verified) AS "verified!",
                  count(*) FILTER (WHERE EXISTS (
                      SELECT 1 FROM user_match_profiles m
                      WHERE m.user_id = p.id AND match_card_listed(m))) AS "listed!",
                  count(*) FILTER (WHERE EXISTS (
                      SELECT 1 FROM friendships f
                      WHERE p.id IN (f.user_low, f.user_high) AND f.accepted_at IS NOT NULL)) AS "has_a_friend!",
                  count(*) FILTER (WHERE EXISTS (
                      SELECT 1 FROM board_members me
                      JOIN board_members other ON other.board_id = me.board_id
                           AND other.user_id <> me.user_id AND other.joined_at IS NOT NULL
                      WHERE me.user_id = p.id AND me.joined_at IS NOT NULL)) AS "on_a_team!"
           FROM people p
           GROUP BY p.source
           ORDER BY 2 DESC, 1 NULLS LAST"#,
        days,
    )
    .fetch_all(db)
    .await
}

/// Teams still going, by where the board's owner came from, most first:
/// boards at least 28 days old with two or more members, two of whom
/// opened it in the last week.
pub async fn active_teams(db: &PgPool) -> sqlx::Result<Vec<SourceTeams>> {
    sqlx::query_as!(
        SourceTeams,
        r#"SELECT s.source AS "source?", count(*) AS "active_teams!"
           FROM boards b
           LEFT JOIN signup_sources s ON s.user_id = b.owner_id
           WHERE b.created_at < now() - interval '28 days'
             AND (SELECT count(*) FROM board_members bm
                  WHERE bm.board_id = b.id AND bm.joined_at IS NOT NULL) >= 2
             AND (SELECT count(*) FROM board_members bm
                  WHERE bm.board_id = b.id AND bm.last_visited_at > now() - interval '7 days') >= 2
           GROUP BY s.source
           ORDER BY 2 DESC, 1 NULLS LAST"#,
    )
    .fetch_all(db)
    .await
}
