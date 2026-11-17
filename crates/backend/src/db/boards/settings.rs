//! A board's settings, one at a time: its profile, look and pictures, who
//! can see and join it, and what it has turned on.

use sqlx::{PgExecutor, PgPool, types::Uuid};

use crate::db::Affects;
use models::board::{BoardBackground, BoardImageKind, BoardTheme, JoinPolicy, Visibility};

/// A new name and description. False if there's no such board. Callers
/// validate them.
pub async fn set_profile(db: &PgPool, board: Uuid, name: &str, description: &str) -> sqlx::Result<bool> {
    sqlx::query!("UPDATE boards SET name = $2, description = $3 WHERE id = $1", board, name, description).one(db).await
}

/// The tile color (`None` to pick by id), theme and background. A picture
/// background needs a picture; false without one, or if there's no such
/// board.
pub async fn set_look(
    db: &PgPool,
    board: Uuid,
    color: Option<i16>,
    theme: BoardTheme,
    background: BoardBackground,
) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE boards SET color = $2, theme = $3, background = $4
         WHERE id = $1
           AND ($4 <> 'image' OR EXISTS (SELECT 1 FROM board_images WHERE board_id = $1 AND kind = 'background'))",
        board,
        color,
        theme.slug(),
        background.slug(),
    )
    .one(db)
    .await
}

/// Puts up a board picture, its bytes already kept as `image.object_key`,
/// replacing the last one (whose object goes), and returns its URL. A new
/// background picture becomes the background. Callers check the board
/// exists.
pub async fn save_image(db: &PgPool, board: Uuid, kind: BoardImageKind, image: &BoardImage) -> sqlx::Result<String> {
    let mut tx = db.begin().await?;
    let version = sqlx::query_scalar!(
        r#"INSERT INTO board_images (board_id, kind, content_type, object_key) VALUES ($1, $2, $3, $4)
           ON CONFLICT (board_id, kind) DO UPDATE
           SET content_type = EXCLUDED.content_type, object_key = EXCLUDED.object_key, updated_at = now()
           RETURNING (extract(epoch FROM updated_at) * 1000)::bigint AS "version!""#,
        board,
        kind.slug(),
        image.content_type,
        image.object_key,
    )
    .fetch_one(&mut *tx)
    .await?;
    if kind == BoardImageKind::Background {
        sqlx::query!("UPDATE boards SET background = 'image' WHERE id = $1", board).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(kind.url(board, version))
}

/// Takes a board picture down. Without its background picture, a board
/// showing it goes plain. False if there wasn't one.
pub async fn remove_image(db: &PgPool, board: Uuid, kind: BoardImageKind) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let removed = sqlx::query!("DELETE FROM board_images WHERE board_id = $1 AND kind = $2", board, kind.slug())
        .one(&mut *tx)
        .await?;
    if kind == BoardImageKind::Background {
        sqlx::query!("UPDATE boards SET background = 'none' WHERE id = $1 AND background = 'image'", board)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(removed)
}

/// A board picture: its type, and the object its bytes are (see
/// `crate::files`).
pub struct BoardImage {
    pub content_type: String,
    pub object_key: String,
}

/// A board picture, to serve.
pub async fn image(db: &PgPool, board: Uuid, kind: BoardImageKind) -> sqlx::Result<Option<BoardImage>> {
    sqlx::query_as!(
        BoardImage,
        "SELECT content_type, object_key FROM board_images WHERE board_id = $1 AND kind = $2",
        board,
        kind.slug(),
    )
    .fetch_optional(db)
    .await
}

/// Who can see the board and how people get on it. False if there's no
/// such board.
pub async fn set_access(db: &PgPool, board: Uuid, visibility: Visibility, policy: JoinPolicy) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE boards SET visibility = $2, join_policy = $3 WHERE id = $1",
        board,
        visibility as Visibility,
        policy as JoinPolicy,
    )
    .one(db)
    .await
}

/// How people get on the board, private boards counting as invite only;
/// `None` if there's no such board.
pub async fn join_policy(db: impl PgExecutor<'_>, board: Uuid) -> sqlx::Result<Option<JoinPolicy>> {
    let row = sqlx::query!(
        r#"SELECT visibility AS "visibility: Visibility", join_policy AS "join_policy: JoinPolicy"
           FROM boards WHERE id = $1"#,
        board,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| row.join_policy.effective(row.visibility)))
}

/// Whether the board is public; `None` if there's no such board.
pub async fn is_public(db: &PgPool, board: Uuid) -> sqlx::Result<Option<bool>> {
    sqlx::query_scalar!(r#"SELECT visibility = 'public' AS "public!" FROM boards WHERE id = $1"#, board)
        .fetch_optional(db)
        .await
}

/// Whether MCP clients may work in the board; `None` if there's no such
/// board.
pub async fn mcp_enabled(db: &PgPool, board: Uuid) -> sqlx::Result<Option<bool>> {
    sqlx::query_scalar!("SELECT mcp_enabled FROM boards WHERE id = $1", board).fetch_optional(db).await
}

/// Turns MCP on or off for the board. False if there's no such board.
pub async fn set_mcp_enabled(db: &PgPool, board: Uuid, enabled: bool) -> sqlx::Result<bool> {
    sqlx::query!("UPDATE boards SET mcp_enabled = $2 WHERE id = $1", board, enabled).one(db).await
}

/// Turns meetings on or off for the board (the side panel's Meetings link
/// and the overview's "Coming up" card). False if there's no such board.
pub async fn set_show_meetings(db: &PgPool, board: Uuid, show: bool) -> sqlx::Result<bool> {
    sqlx::query!("UPDATE boards SET show_meetings = $2 WHERE id = $1", board, show).one(db).await
}
