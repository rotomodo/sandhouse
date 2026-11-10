//! Diagram spaces' diagrams (see `models::diagram`), which are space
//! documents (`db::space_docs`, `models::diagram::DIAGRAM`), and where
//! people's pointers are on them. Callers check the person is on the board
//! and may do what they ask (see `actions::diagrams`); diagrams are found
//! by board and id, so one board's can't be reached through another's.
//!
//! The editor saves a drawing whole, from the version it started from
//! (`save`), and the server merges it with what others changed since. One
//! in the trash (or in a space that is) can't be changed; it can still be
//! opened, put back or deleted for good.

use sqlx::{PgPool, types::Uuid};

use super::space_docs::{self, Saved as Kept};
use models::{
    diagram::{CURSOR_SECS, Cursor, DIAGRAM, Diagram, DiagramDoc, DiagramFile, DiagramSummary, Saved, TrashedDiagram},
    space_doc::Kind,
};

fn file(value: serde_json::Value) -> sqlx::Result<DiagramFile> {
    serde_json::from_value(value).map_err(|err| sqlx::Error::Decode(err.into()))
}

/// The diagrams in a diagram space, but those in the trash, oldest first.
/// Empty if the space isn't one of the board's.
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<DiagramSummary>> {
    space_docs::of_kind(db, board, space, &DIAGRAM)
        .await?
        .into_iter()
        .map(|listed| {
            let file = file(listed.value)?;
            Ok(DiagramSummary {
                id: listed.id,
                space_id: listed.space,
                title: file.title,
                doc: file.doc,
                updated_at: listed.updated_at,
                updated_by: listed.updated_by,
            })
        })
        .collect()
}

/// A diagram, in the trash or not (`trashed_at` says).
pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Diagram>> {
    let Some(read) = space_docs::read(db, board, id).await? else {
        return Ok(None);
    };
    if read.kind.name() != DIAGRAM.name() {
        return Ok(None);
    }
    let file = file(read.value)?;
    Ok(Some(Diagram {
        id,
        space_id: read.space,
        title: file.title,
        doc: file.doc,
        version: read.version,
        updated_at: read.updated_at,
        updated_by: read.updated_by,
        trashed_at: read.trashed_at,
    }))
}

/// A diagram's version, for the editor to check whether someone else has
/// saved. `None` if there's no such diagram.
pub async fn version(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<String>> {
    Ok(find(db, board, id).await?.map(|diagram| diagram.version))
}

/// Saves the drawing, made from version `base`, merged with what others
/// changed since. `None` if there's no such diagram, or it (or its space)
/// is in the trash; `Err` with why if it won't do. Already validated.
pub async fn save(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    base: &str,
    doc: &DiagramDoc,
    by: Uuid,
) -> sqlx::Result<Option<Result<Saved, String>>> {
    let Some(current) = find(db, board, id).await? else {
        return Ok(None);
    };
    let value = serde_json::to_value(DiagramFile { title: current.title, doc: doc.clone() })
        .map_err(|err| sqlx::Error::Decode(err.into()))?;
    Ok(match space_docs::write(db, board, id, Some(base), value, by).await? {
        Kept::Kept { version, value, .. } => {
            let merged = file(value)?.doc;
            Some(Ok(if merged == *doc { Saved::Saved { version } } else { Saved::Merged { version, doc: merged } }))
        }
        Kept::Gone => None,
        Kept::Refused(why) => Some(Err(why)),
        Kept::Removes => Some(Err("removing shapes needs the right to delete".into())),
    })
}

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
