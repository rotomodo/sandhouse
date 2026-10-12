//! Friend requests and friendships: one `friendships` row per pair, pending
//! until accepted. Every function takes the user acting first, then the
//! other person.

use chrono::{DateTime, Utc};
use sqlx::{PgPool, types::Uuid};

use crate::models::{
    friend::{Friend, FriendLists, Friendship},
    user::PublicUser,
};

/// The pair as the table keys it, lower id first.
fn pair(a: Uuid, b: Uuid) -> (Uuid, Uuid) {
    if a < b { (a, b) } else { (b, a) }
}

pub async fn status(db: &PgPool, me: Uuid, other: Uuid) -> sqlx::Result<Friendship> {
    let (low, high) = pair(me, other);
    let row = sqlx::query!(
        "SELECT requested_by, accepted_at FROM friendships WHERE user_low = $1 AND user_high = $2",
        low,
        high,
    )
    .fetch_optional(db)
    .await?;
    Ok(match row {
        None => Friendship::None,
        Some(row) if row.accepted_at.is_some() => Friendship::Friends,
        Some(row) if row.requested_by == me => Friendship::Requested,
        Some(_) => Friendship::Incoming,
    })
}

/// Asks `other` to be friends. If they'd already asked, this accepts.
/// Callers check that `other` exists and isn't `me`.
pub async fn request(db: &PgPool, me: Uuid, other: Uuid) -> sqlx::Result<Friendship> {
    let (low, high) = pair(me, other);
    sqlx::query!(
        "INSERT INTO friendships (user_low, user_high, requested_by) VALUES ($1, $2, $3)
         ON CONFLICT (user_low, user_high) DO UPDATE SET accepted_at = now()
         WHERE friendships.accepted_at IS NULL AND friendships.requested_by <> EXCLUDED.requested_by",
        low,
        high,
        me,
    )
    .execute(db)
    .await?;
    status(db, me, other).await
}

/// Accepts `other`'s request. False if there's no request from them.
pub async fn accept(db: &PgPool, me: Uuid, other: Uuid) -> sqlx::Result<bool> {
    let (low, high) = pair(me, other);
    let result = sqlx::query!(
        "UPDATE friendships SET accepted_at = now()
         WHERE user_low = $1 AND user_high = $2 AND requested_by = $3 AND accepted_at IS NULL",
        low,
        high,
        other,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Unfriends, cancels a request, or declines one: whatever there is between
/// the two goes. The other person isn't told.
pub async fn remove(db: &PgPool, me: Uuid, other: Uuid) -> sqlx::Result<()> {
    let (low, high) = pair(me, other);
    sqlx::query!("DELETE FROM friendships WHERE user_low = $1 AND user_high = $2", low, high)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn list(db: &PgPool, me: Uuid) -> sqlx::Result<FriendLists> {
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url, f.requested_by, f.created_at, f.accepted_at
           FROM friendships f
           JOIN users u ON u.id = CASE WHEN f.user_low = $1 THEN f.user_high ELSE f.user_low END
           WHERE f.user_low = $1 OR f.user_high = $1
           ORDER BY f.created_at DESC"#,
        me,
    )
    .fetch_all(db)
    .await?;

    let mut lists = FriendLists::default();
    for row in rows {
        let user = PublicUser { id: row.id, username: row.username, avatar_url: row.avatar_url };
        let since: DateTime<Utc> = row.accepted_at.unwrap_or(row.created_at);
        let friend = Friend { user, since };
        match (row.accepted_at, row.requested_by == me) {
            (Some(_), _) => lists.friends.push(friend),
            (None, true) => lists.outgoing.push(friend),
            (None, false) => lists.incoming.push(friend),
        }
    }
    lists.friends.sort_by_key(|friend| friend.user.display_name().to_lowercase());
    Ok(lists)
}

/// Requests to `me` waiting for an answer.
pub async fn incoming_count(db: &PgPool, me: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM friendships
           WHERE (user_low = $1 OR user_high = $1) AND requested_by <> $1 AND accepted_at IS NULL"#,
        me,
    )
    .fetch_one(db)
    .await
}
