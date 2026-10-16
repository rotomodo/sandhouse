//! Blocking. A block works both ways for everything that reaches the other
//! person (messages, friend requests, comments, responses, board requests)
//! and for seeing each other's posts; only the blocker can lift it.

use sqlx::{PgPool, types::Uuid};

use crate::models::user::PublicUser;

/// `me` blocks `other`, and any friendship or friend request between them
/// ends. Blocking twice is fine.
pub async fn block(db: &PgPool, me: Uuid, other: Uuid) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query!(
        "INSERT INTO user_blocks (blocker_id, blocked_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        me,
        other,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM friendships WHERE user_low = LEAST($1::uuid, $2::uuid) AND user_high = GREATEST($1::uuid, $2::uuid)",
        me,
        other,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

pub async fn unblock(db: &PgPool, me: Uuid, other: Uuid) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM user_blocks WHERE blocker_id = $1 AND blocked_id = $2", me, other)
        .execute(db)
        .await?;
    Ok(())
}

/// Whether `me` has blocked `other`.
pub async fn has_blocked(db: &PgPool, me: Uuid, other: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM user_blocks WHERE blocker_id = $1 AND blocked_id = $2
           ) AS "blocked!""#,
        me,
        other,
    )
    .fetch_one(db)
    .await
}

/// Whether either of the two has blocked the other.
pub async fn between(db: &PgPool, a: Uuid, b: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM user_blocks
               WHERE (blocker_id = $1 AND blocked_id = $2) OR (blocker_id = $2 AND blocked_id = $1)
           ) AS "blocked!""#,
        a,
        b,
    )
    .fetch_one(db)
    .await
}

/// Whether `user` and anyone else in the conversation have blocked each
/// other, either way.
pub async fn in_conversation(db: &PgPool, conversation: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM conversation_members m
               JOIN user_blocks b
                 ON (b.blocker_id = $2 AND b.blocked_id = m.user_id)
                 OR (b.blocker_id = m.user_id AND b.blocked_id = $2)
               WHERE m.conversation_id = $1 AND m.user_id <> $2
           ) AS "blocked!""#,
        conversation,
        user,
    )
    .fetch_one(db)
    .await
}

/// Whether `user` and the owner of `board` have blocked each other, either
/// way.
pub async fn with_board_owner(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM boards bo
               JOIN user_blocks b
                 ON (b.blocker_id = $2 AND b.blocked_id = bo.owner_id)
                 OR (b.blocker_id = bo.owner_id AND b.blocked_id = $2)
               WHERE bo.id = $1
           ) AS "blocked!""#,
        board,
        user,
    )
    .fetch_one(db)
    .await
}

/// Everyone `me` has blocked, most recent first.
pub async fn list(db: &PgPool, me: Uuid) -> sqlx::Result<Vec<PublicUser>> {
    let rows = sqlx::query!(
        "SELECT u.id, u.username, u.avatar_url
         FROM user_blocks b JOIN users u ON u.id = b.blocked_id
         WHERE b.blocker_id = $1
         ORDER BY b.created_at DESC",
        me,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| PublicUser { id: r.id, username: r.username, avatar_url: r.avatar_url })
        .collect())
}
