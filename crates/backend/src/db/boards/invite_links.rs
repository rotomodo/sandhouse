//! Invite links (`models::invite`): made by a member who may invite, to
//! copy or to email; used by whoever has one to join the board in its
//! default role, whatever its join setting. A link is live until it
//! expires, once if it was emailed, and only while whoever made it may
//! still invite (`preview` and `redeem` check the same three).

use chrono::{DateTime, Utc};
use sqlx::{PgExecutor, PgPool, types::Uuid};

use super::members;
use crate::db::{blocks, inbox};
use models::{
    board::{BoardImageKind, Membership},
    invite::{INVITE_EXPIRY, InvitePreview},
    user::PublicUser,
};

/// A link just made (`create`).
#[derive(Clone, Debug)]
pub struct Made {
    pub expires_at: DateTime<Utc>,
    /// The board's, for the email that sends it.
    pub board_name: String,
}

/// Stores a new link to `board` from `by` (who callers check may invite),
/// working for `INVITE_EXPIRY`; with `email`, for that address and once.
pub async fn create(
    db: impl PgExecutor<'_>,
    board: Uuid,
    by: Uuid,
    token_hash: &[u8],
    email: Option<&str>,
) -> sqlx::Result<Made> {
    let row = sqlx::query!(
        "WITH made AS (
             INSERT INTO board_invite_links (token_hash, board_id, created_by, email, expires_at)
             VALUES ($1, $2, $3, $4, now() + make_interval(secs => $5))
             RETURNING board_id, expires_at
         )
         SELECT made.expires_at, b.name FROM made JOIN boards b ON b.id = made.board_id",
        token_hash,
        board,
        by,
        email,
        INVITE_EXPIRY.as_secs() as f64,
    )
    .fetch_one(db)
    .await?;
    Ok(Made { expires_at: row.expires_at, board_name: row.name })
}

/// What a live link shows of its board, to `viewer` if signed in; `None`
/// if the link is dead or was never made.
pub async fn preview(db: &PgPool, token_hash: &[u8], viewer: Option<Uuid>) -> sqlx::Result<Option<InvitePreview>> {
    let row = sqlx::query!(
        r#"SELECT b.id, b.name, b.description, b.color, l.expires_at,
                  u.id AS "inviter_id?", u.username AS inviter_username, u.avatar_url AS inviter_avatar,
                  (SELECT (extract(epoch FROM i.updated_at) * 1000)::bigint FROM board_images i
                   WHERE i.board_id = b.id AND i.kind = 'icon') AS icon_version,
                  (SELECT count(*) FROM board_members m
                   WHERE m.board_id = b.id AND m.joined_at IS NOT NULL) AS "member_count!"
           FROM board_invite_links l
           JOIN boards b ON b.id = l.board_id
           LEFT JOIN users u ON u.id = l.created_by AND u.suspended_at IS NULL
           WHERE l.token_hash = $1 AND l.expires_at > now() AND l.used_at IS NULL
             AND 'members.invite' = ANY (board_member_permissions(l.board_id, l.created_by))"#,
        token_hash,
    )
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let membership = match viewer {
        Some(viewer) => members::membership(db, row.id, viewer).await?.unwrap_or_default(),
        None => Membership::None,
    };
    Ok(Some(InvitePreview {
        board: row.id,
        name: row.name,
        description: row.description,
        image_url: row.icon_version.map(|version| BoardImageKind::Icon.url(row.id, version)),
        color: row.color,
        member_count: row.member_count,
        invited_by: PublicUser::maybe(row.inviter_id, row.inviter_username, row.inviter_avatar),
        expires_at: row.expires_at,
        membership,
    }))
}

/// What came of using a link (`redeem`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redeemed {
    /// Expired, used, its maker can't invite any more, or never made.
    Dead,
    /// They and the board's owner have blocked one another.
    Blocked,
    /// On the board now (or already were): which one.
    Joined(Uuid),
}

/// `user` uses the link: they join its board in the default role, even if
/// they'd asked and been turned down, and an emailed link is used up. An
/// invite from inside the app, or a request to join, is taken up with it.
/// Whoever made the link, and the owner, hear of it. Already on the board,
/// nothing changes and the link isn't used up. One transaction.
pub async fn redeem(db: &PgPool, token_hash: &[u8], user: Uuid) -> sqlx::Result<Redeemed> {
    let mut tx = db.begin().await?;
    // Locked, so an emailed link can't be used twice at once.
    let link = sqlx::query!(
        r#"SELECT l.board_id, l.created_by, l.email IS NOT NULL AS "once!"
           FROM board_invite_links l
           WHERE l.token_hash = $1 AND l.expires_at > now() AND l.used_at IS NULL
             AND 'members.invite' = ANY (board_member_permissions(l.board_id, l.created_by))
           FOR UPDATE OF l"#,
        token_hash,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(link) = link else {
        return Ok(Redeemed::Dead);
    };
    let board = link.board_id;
    if members::membership(&mut *tx, board, user).await?.is_some_and(|membership| membership.is_member()) {
        return Ok(Redeemed::Joined(board));
    }
    if blocks::with_board_owner(&mut *tx, board, user).await? {
        return Ok(Redeemed::Blocked);
    }
    sqlx::query!("DELETE FROM board_invites WHERE board_id = $1 AND user_id = $2", board, user)
        .execute(&mut *tx)
        .await?;
    members::add_member(&mut *tx, board, user).await?;
    inbox::forget_request(&mut *tx, board, user).await?;
    if link.once {
        sqlx::query!("UPDATE board_invite_links SET used_at = now() WHERE token_hash = $1", token_hash)
            .execute(&mut *tx)
            .await?;
    }
    members::joined(&mut tx, board, user, Some(link.created_by)).await?;
    tx.commit().await?;
    Ok(Redeemed::Joined(board))
}

/// Forgets links that have expired. Returns how many.
pub async fn prune(db: &PgPool) -> sqlx::Result<u64> {
    let done = sqlx::query!("DELETE FROM board_invite_links WHERE expires_at <= now()").execute(db).await?;
    Ok(done.rows_affected())
}
