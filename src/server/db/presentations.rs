//! Slide spaces' presentations (see `models::slides`). Callers check the
//! person is on the board and may do what they ask (see
//! `api::boards::ensure_can`); presentations are found by board and id, so one
//! board's can't be reached through another's.
//!
//! A presentation is saved whole, and only over the version the save
//! started from (`save`), so two people editing at once merge rather than
//! undo each other. One in the trash can't be changed; it can still be opened,
//! put back or deleted for good. One whose space is in the trash is out of
//! sight the same way (see `db::spaces`).

use sqlx::{PgPool, types::Json, types::Uuid};

use crate::models::{
    slides::{Presentation, PresentationSummary, Saved, SlideDoc, TrashedPresentation},
    user::PublicUser,
};
use super::{trash::trash_ops, Affects};

/// The presentations in a slide space, but those in the trash, in their
/// order. Empty if the space isn't one of the board's.
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<PresentationSummary>> {
    let rows = sqlx::query!(
        r#"SELECT p.id, p.space_id, p.title, p.doc AS "doc: Json<SlideDoc>", p.updated_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM presentations p
           LEFT JOIN users u ON u.id = p.updated_by
           WHERE p.board_id = $1 AND p.space_id = $2 AND p.trashed_at IS NULL
           ORDER BY p.position, p.created_at, p.id"#,
        board,
        space,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let by = PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url);
            PresentationSummary::of(row.id, row.space_id, row.title, row.doc.0, row.updated_at, by)
        })
        .collect())
}

/// Adds a presentation after the others in `space`, and returns its id. `None`
/// if the space isn't one of the board's slide spaces, or is in the
/// trash. Already validated.
pub async fn create(
    db: &PgPool,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    title: &str,
    doc: &SlideDoc,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "INSERT INTO presentations (board_id, space_id, title, doc, created_by, updated_by, position)
         SELECT $1, $2, $3, $4, $5, $5,
                (SELECT COALESCE(max(position), -1) + 1 FROM presentations WHERE space_id = $2)
         WHERE EXISTS (SELECT 1 FROM spaces
                       WHERE id = $2 AND board_id = $1 AND kind = 'slides' AND trashed_at IS NULL)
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

/// A presentation, in the trash or not (`trashed_at` says).
pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Presentation>> {
    let row = sqlx::query!(
        r#"SELECT p.id, p.space_id, p.title, p.doc AS "doc: Json<SlideDoc>", p.version, p.updated_at, p.trashed_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM presentations p
           LEFT JOIN users u ON u.id = p.updated_by
           WHERE p.board_id = $1 AND p.id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| Presentation {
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

/// A presentation's version, for the editor to check whether someone else has
/// saved. `None` if there's no such presentation.
pub async fn version(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<i32>> {
    sqlx::query_scalar!("SELECT version FROM presentations WHERE board_id = $1 AND id = $2", board, id)
        .fetch_optional(db)
        .await
}

/// Saves the presentation over version `base`. If someone saved since, it's
/// left as they had it and comes back as `Saved::Behind`. `None` if there's
/// no such presentation, or it (or its space) is in the trash. Already
/// validated.
pub async fn save(db: &PgPool, board: Uuid, id: Uuid, base: i32, doc: &SlideDoc, by: Uuid) -> sqlx::Result<Option<Saved>> {
    let saved = sqlx::query_scalar!(
        "UPDATE presentations p SET doc = $4, version = version + 1, updated_by = $5
         WHERE p.board_id = $1 AND p.id = $2 AND p.version = $3 AND p.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = p.space_id AND s.trashed_at IS NULL)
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
        r#"SELECT EXISTS (SELECT 1 FROM presentations p JOIN spaces s ON s.id = p.space_id
                          WHERE p.board_id = $1 AND p.id = $2 AND p.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!""#,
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

/// A new title. False if there's no such presentation, or it (or its space) is
/// in the trash. Already validated.
pub async fn rename(db: &PgPool, board: Uuid, id: Uuid, title: &str) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE presentations p SET title = $3
         WHERE p.board_id = $1 AND p.id = $2 AND p.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = p.space_id AND s.trashed_at IS NULL)",
        board,
        id,
        title,
    )
    .one(db)
    .await
}

/// Copies a presentation, just after it in its space, as "Copy of …", and
/// returns the copy's id. `None` if there's no such presentation, or it (or its
/// space) is in the trash.
pub async fn duplicate(db: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    let Some(row) = sqlx::query!(
        "SELECT p.space_id, p.title, p.position FROM presentations p JOIN spaces s ON s.id = p.space_id
         WHERE p.board_id = $1 AND p.id = $2 AND p.trashed_at IS NULL AND s.trashed_at IS NULL
         FOR NO KEY UPDATE OF p",
        board,
        id,
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(None);
    };
    sqlx::query!(
        "UPDATE presentations SET position = position + 1 WHERE space_id = $1 AND position > $2",
        row.space_id,
        row.position,
    )
    .execute(&mut *tx)
    .await?;
    let title: String = format!("Copy of {}", row.title).chars().take(crate::models::slides::MAX_TITLE).collect();
    let copy = sqlx::query_scalar!(
        "INSERT INTO presentations (board_id, space_id, title, doc, created_by, updated_by, position)
         SELECT board_id, space_id, $3, doc, $4, $4, position + 1 FROM presentations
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

trash_ops! { "presentations", "id": Uuid;
    /// Moves a presentation to the trash. False if there's no such presentation, or
    /// it's there already.
    trash => pub trash;
    /// Takes a presentation out of the trash. False if there's no such presentation
    /// there.
    restore => pub restore;
    /// Deletes a presentation for good. Only from the trash: false if there's no
    /// such presentation there.
    delete => pub delete;
}

/// The presentations in the board's trash, most recently trashed first. Not
/// those in a space that's in the trash: they're in it with their space.
/// Nor those in someone else's private space.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedPresentation>> {
    let rows = sqlx::query!(
        r#"SELECT p.id, p.space_id, s.title AS space_title, p.title, p.trashed_at AS "trashed_at!",
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM presentations p
           JOIN spaces s ON s.id = p.space_id
           LEFT JOIN users u ON u.id = p.trashed_by
           WHERE p.board_id = $1 AND p.trashed_at IS NOT NULL AND s.trashed_at IS NULL
             AND (s.private_to IS NULL OR s.private_to = $2)
           ORDER BY p.trashed_at DESC, p.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedPresentation {
            id: row.id,
            space_id: row.space_id,
            space_title: row.space_title,
            title: row.title,
            trashed_at: row.trashed_at,
            trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        })
        .collect())
}
