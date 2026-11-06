//! How much of a board's chat reaches each person (`models::notify`): their
//! level for a board, and for channels they've set apart from it. Nothing
//! stored is the default (`NotifyLevel::DEFAULT`). The triggers and the
//! inbox read the levels with `chat_notify_level` (see
//! `migrations/*_chat_notifications.sql`). Callers check the person is on
//! the board and sees the channel.

use models::notify::{ChannelLevel, NotifyLevel, NotifySettings};
use sqlx::{PgPool, types::Uuid};

/// `user`'s levels on `board`. A level this server doesn't know (from a
/// newer one) counts as not set.
pub async fn settings(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<NotifySettings> {
    let board_level =
        sqlx::query_scalar!("SELECT level FROM board_notify_levels WHERE board_id = $1 AND user_id = $2", board, user)
            .fetch_optional(db)
            .await?;
    let rows = sqlx::query!(
        "SELECT n.channel_id, n.level FROM channel_notify_levels n
         JOIN board_channels c ON c.id = n.channel_id
         WHERE c.board_id = $1 AND n.user_id = $2
         ORDER BY c.created_at, c.id",
        board,
        user,
    )
    .fetch_all(db)
    .await?;
    Ok(NotifySettings {
        board: board_level.as_deref().and_then(NotifyLevel::from_slug),
        channels: rows
            .into_iter()
            .filter_map(|row| {
                Some(ChannelLevel { channel_id: row.channel_id, level: NotifyLevel::from_slug(&row.level)? })
            })
            .collect(),
    })
}

/// Sets `user`'s level for `board`.
pub async fn set_board(db: &PgPool, board: Uuid, user: Uuid, level: NotifyLevel) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO board_notify_levels (user_id, board_id, level) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, board_id) DO UPDATE SET level = EXCLUDED.level",
        user,
        board,
        level.slug(),
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Sets `user`'s level for a channel or chat on `board` (`None`: a direct
/// chat), or with `None`, has it follow the board's again (for a direct
/// chat, the default: everything). False if there's no such channel
/// there.
pub async fn set_channel(
    db: &PgPool,
    board: Option<Uuid>,
    channel: Uuid,
    user: Uuid,
    level: Option<NotifyLevel>,
) -> sqlx::Result<bool> {
    let Some(level) = level else {
        sqlx::query!(
            "DELETE FROM channel_notify_levels n USING board_channels c
             WHERE n.user_id = $3 AND n.channel_id = $2 AND c.id = n.channel_id AND c.board_id IS NOT DISTINCT FROM $1",
            board,
            channel,
            user,
        )
        .execute(db)
        .await?;
        return Ok(true);
    };
    let set = sqlx::query!(
        "INSERT INTO channel_notify_levels (user_id, channel_id, level)
         SELECT $3, c.id, $4 FROM board_channels c WHERE c.board_id IS NOT DISTINCT FROM $1 AND c.id = $2
         ON CONFLICT (user_id, channel_id) DO UPDATE SET level = EXCLUDED.level",
        board,
        channel,
        user,
        level.slug(),
    )
    .execute(db)
    .await?;
    Ok(set.rows_affected() == 1)
}
