//! Diagram spaces' diagrams (see `models::diagram`). Callers check the
//! person is on the board and may do what they ask (see
//! `api::boards::ensure_can`); diagrams are found by board and id, so one
//! board's can't be reached through another's.
//!
//! A diagram is saved whole, and only over the version the save started
//! from (`save`), so two people drawing at once merge rather than undo
//! each other. One in the trash can't be changed; it can still be opened,
//! put back or deleted for good. One whose space is in the trash is out of
//! sight the same way (see `db::spaces`).

use sqlx::{PgPool, types::Json, types::Uuid};

use models::{
    diagram::{CURSOR_SECS, Cursor, Diagram, DiagramDoc, DiagramSummary, Saved, TrashedDiagram},
    user::PublicUser,
};
use super::{trash::trash_ops, Affects};

/// The diagrams in a diagram space, but those in the trash, in their
/// order. Empty if the space isn't one of the board's.
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<DiagramSummary>> {
    let rows = sqlx::query!(
        r#"SELECT g.id, g.space_id, g.title, g.doc AS "doc: Json<DiagramDoc>", g.updated_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM diagrams g
           LEFT JOIN users u ON u.id = g.updated_by
           WHERE g.board_id = $1 AND g.space_id = $2 AND g.trashed_at IS NULL
           ORDER BY g.position, g.created_at, g.id"#,
        board,
        space,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| DiagramSummary {
            id: row.id,
            space_id: row.space_id,
            title: row.title,
            doc: row.doc.0,
            updated_at: row.updated_at,
            updated_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        })
        .collect())
}

/// Adds a diagram after the others in `space`, and returns its id. `None`
/// if the space isn't one of the board's diagram spaces, or is in the
/// trash. Already validated.
pub async fn create(
    db: &PgPool,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    title: &str,
    doc: &DiagramDoc,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "INSERT INTO diagrams (board_id, space_id, title, doc, created_by, updated_by, position)
         SELECT $1, $2, $3, $4, $5, $5,
                (SELECT COALESCE(max(position), -1) + 1 FROM diagrams WHERE space_id = $2)
         WHERE EXISTS (SELECT 1 FROM spaces
                       WHERE id = $2 AND board_id = $1 AND kind = 'diagram' AND trashed_at IS NULL)
         RETURNING id",
        board,
        space,
        title,
        Json(doc) as _,
        by,
    )
    .fetch_optional(db)
    .await
}

/// A diagram, in the trash or not (`trashed_at` says).
pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Diagram>> {
    let row = sqlx::query!(
        r#"SELECT g.id, g.space_id, g.title, g.doc AS "doc: Json<DiagramDoc>", g.version, g.updated_at, g.trashed_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM diagrams g
           LEFT JOIN users u ON u.id = g.updated_by
           WHERE g.board_id = $1 AND g.id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| Diagram {
        id: row.id,
        space_id: row.space_id,
        title: row.title,
        doc: row.doc.0,
        version: row.version,
        updated_at: row.updated_at,
        updated_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        trashed_at: row.trashed_at,
    }))
}

/// A diagram's version, for the editor to check whether someone else has
/// saved. `None` if there's no such diagram.
pub async fn version(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<i32>> {
    sqlx::query_scalar!("SELECT version FROM diagrams WHERE board_id = $1 AND id = $2", board, id)
        .fetch_optional(db)
        .await
}

/// Saves the drawing over version `base`. If someone saved since, it's
/// left as they had it and comes back as `Saved::Behind`. `None` if there's
/// no such diagram, or it (or its space) is in the trash. Already
/// validated.
pub async fn save(db: &PgPool, board: Uuid, id: Uuid, base: i32, doc: &DiagramDoc, by: Uuid) -> sqlx::Result<Option<Saved>> {
    let saved = sqlx::query_scalar!(
        "UPDATE diagrams g SET doc = $4, version = version + 1, updated_by = $5
         WHERE g.board_id = $1 AND g.id = $2 AND g.version = $3 AND g.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = g.space_id AND s.trashed_at IS NULL)
         RETURNING version",
        board,
        id,
        base,
        Json(doc) as _,
        by,
    )
    .fetch_optional(db)
    .await?;
    if let Some(version) = saved {
        return Ok(Some(Saved::Saved { version }));
    }
    // Not saved: gone, in the trash, or someone got there first.
    let live = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM diagrams g JOIN spaces s ON s.id = g.space_id
                          WHERE g.board_id = $1 AND g.id = $2 AND g.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!""#,
        board,
        id,
    )
    .fetch_one(db)
    .await?;
    if !live {
        return Ok(None);
    }
    Ok(find(db, board, id).await?.map(|latest| Saved::Behind { latest }))
}

/// A new title. False if there's no such diagram, or it (or its space) is
/// in the trash. Already validated.
pub async fn rename(db: &PgPool, board: Uuid, id: Uuid, title: &str) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE diagrams g SET title = $3
         WHERE g.board_id = $1 AND g.id = $2 AND g.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = g.space_id AND s.trashed_at IS NULL)",
        board,
        id,
        title,
    )
    .one(db)
    .await
}

/// Copies a diagram, just after it in its space, as "Copy of …", and
/// returns the copy's id. `None` if there's no such diagram, or it (or its
/// space) is in the trash.
pub async fn duplicate(db: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    let Some(row) = sqlx::query!(
        "SELECT g.space_id, g.title, g.position FROM diagrams g JOIN spaces s ON s.id = g.space_id
         WHERE g.board_id = $1 AND g.id = $2 AND g.trashed_at IS NULL AND s.trashed_at IS NULL
         FOR NO KEY UPDATE OF g",
        board,
        id,
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(None);
    };
    sqlx::query!(
        "UPDATE diagrams SET position = position + 1 WHERE space_id = $1 AND position > $2",
        row.space_id,
        row.position,
    )
    .execute(&mut *tx)
    .await?;
    let title: String = format!("Copy of {}", row.title).chars().take(models::diagram::MAX_TITLE).collect();
    let copy = sqlx::query_scalar!(
        "INSERT INTO diagrams (board_id, space_id, title, doc, created_by, updated_by, position)
         SELECT board_id, space_id, $3, doc, $4, $4, position + 1 FROM diagrams
         WHERE board_id = $1 AND id = $2
         RETURNING id",
        board,
        id,
        title,
        by,
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(copy))
}

trash_ops! { "diagrams", "id": Uuid;
    /// Moves a diagram to the trash. False if there's no such diagram, or
    /// it's there already.
    trash => pub trash;
    /// Takes a diagram out of the trash. False if there's no such diagram
    /// there.
    restore => pub restore;
    /// Deletes a diagram for good. Only from the trash: false if there's no
    /// such diagram there.
    delete => pub delete;
}

/// The diagrams in the board's trash, most recently trashed first. Not
/// those in a space that's in the trash: they're in it with their space.
/// Nor those in someone else's private space.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedDiagram>> {
    let rows = sqlx::query!(
        r#"SELECT g.id, g.space_id, s.title AS space_title, g.title, g.trashed_at AS "trashed_at!",
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM diagrams g
           JOIN spaces s ON s.id = g.space_id
           LEFT JOIN users u ON u.id = g.trashed_by
           WHERE g.board_id = $1 AND g.trashed_at IS NOT NULL AND s.trashed_at IS NULL
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY g.trashed_at DESC, g.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedDiagram {
            id: row.id,
            space_id: row.space_id,
            space_title: row.space_title,
            title: row.title,
            trashed_at: row.trashed_at,
            trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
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
    sqlx::query!("DELETE FROM diagram_cursors WHERE diagram_id = $1 AND user_id = $2", diagram, user).execute(db).await?;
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
