//! Diagram spaces' diagrams (see `models::diagram`), which are space
//! documents (`db::space_docs`, `models::diagram::DIAGRAM`): those in the
//! trash, and where people's pointers are on them. Callers check the
//! person is on the board and may do what they ask (see
//! `actions::diagrams`).

use sqlx::{PgPool, types::Uuid};

use super::space_docs;
use models::diagram::{CURSOR_SECS, Cursor, DIAGRAM, TrashedDiagram};

/// The diagrams in the board's trash, most recently trashed first. Not
/// those in a space that's in the trash: they're in it with their space.
/// Nor those in someone else's private space.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedDiagram>> {
    let trashed = space_docs::trashed(db, board, &DIAGRAM, viewer).await?;
    Ok(trashed
        .into_iter()
        .map(|diagram| TrashedDiagram {
            id: diagram.id,
            space_id: diagram.space,
            space_title: diagram.space_title,
            title: diagram.title,
            trashed_at: diagram.trashed_at,
            trashed_by: diagram.trashed_by,
        })
        .collect())
}

/// Notes where `user`'s pointer is on `diagram`, for the others there.
pub async fn point(db: &PgPool, diagram: Uuid, user: Uuid, x: f64, y: f64) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO diagram_cursors (diagram_id, user_id, x, y) VALUES ($1, $2, $3, $4)
         ON CONFLICT (diagram_id, user_id) DO UPDATE SET x = EXCLUDED.x, y = EXCLUDED.y, at = now()",
        diagram,
        user,
        x,
        y,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Takes `user`'s pointer off `diagram`: they've left it.
pub async fn unpoint(db: &PgPool, diagram: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM diagram_cursors WHERE diagram_id = $1 AND user_id = $2", diagram, user)
        .execute(db)
        .await?;
    Ok(())
}

/// Where everyone but `me` has their pointer on `diagram`, moved in the
/// last `CURSOR_SECS`.
pub async fn cursors(db: &PgPool, diagram: Uuid, me: Uuid) -> sqlx::Result<Vec<Cursor>> {
    let rows = sqlx::query!(
        "SELECT user_id, x, y FROM diagram_cursors
         WHERE diagram_id = $1 AND user_id <> $2 AND at > now() - make_interval(secs => $3)
         ORDER BY user_id",
        diagram,
        me,
        CURSOR_SECS as f64,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| Cursor { user: row.user_id, x: row.x, y: row.y }).collect())
}
