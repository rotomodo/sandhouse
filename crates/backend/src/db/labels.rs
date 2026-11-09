//! A todo board's labels (`models::work_item::Label`), and which items
//! carry them. Found by board and id, so one board's can't be reached
//! through another's; callers check the person may edit the todo board
//! they're on. Items get theirs with `WorkItemChange::Labels`
//! (`db::work_items::change`, which calls `set`).

use sqlx::{PgConnection, PgPool, types::Uuid};

use super::Affects;
use models::work_item::{Label, LabelColor, LabelInput};

/// What a label row reads as. Its color is only ever written from
/// `LabelColor`, which the CHECK keeps so; one this server doesn't know
/// reads as gray.
fn label(id: Uuid, space_id: Uuid, name: String, color: &str) -> Label {
    Label { id, space_id, name, color: LabelColor::from_slug(color).unwrap_or(LabelColor::Gray) }
}

/// The todo board's labels, by name.
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<Label>> {
    let rows = sqlx::query!(
        "SELECT id, space_id, name, color FROM work_item_labels
         WHERE board_id = $1 AND space_id = $2
         ORDER BY lower(name)",
        board,
        space,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| label(row.id, row.space_id, row.name, &row.color)).collect())
}

/// The todo board a label is on, if it's one of the board's.
pub async fn space_of(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT space_id FROM work_item_labels WHERE board_id = $1 AND id = $2", board, id)
        .fetch_optional(db)
        .await
}

/// What adding or renaming a label came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    Saved(Label),
    /// The space isn't one of the board's todo boards, or it's in the
    /// trash; or there's no such label.
    Gone,
    /// The todo board has a label with that name already.
    Taken,
    /// It has `LabelInput::MAX_PER_SPACE` already.
    Full,
}

/// Whether `err` is the name already being taken.
fn taken(err: &sqlx::Error) -> bool {
    err.as_database_error().and_then(|err| err.constraint()) == Some("work_item_labels_name_idx")
}

/// Adds a label to todo board `space`; `input` is already checked.
pub async fn create(db: &PgPool, board: Uuid, space: Uuid, by: Uuid, input: &LabelInput) -> sqlx::Result<Saved> {
    let mut tx = db.begin().await?;
    // Locks the space's row, so two at once can't both take the last place.
    let todo = sqlx::query_scalar!(
        "SELECT id FROM spaces WHERE id = $2 AND board_id = $1 AND kind = 'todo' AND trashed_at IS NULL FOR UPDATE",
        board,
        space,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if todo.is_none() {
        return Ok(Saved::Gone);
    }
    let n = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM work_item_labels WHERE space_id = $1"#, space)
        .fetch_one(&mut *tx)
        .await?;
    if n as usize >= LabelInput::MAX_PER_SPACE {
        return Ok(Saved::Full);
    }
    let added = sqlx::query_scalar!(
        "INSERT INTO work_item_labels (board_id, space_id, name, color, created_by)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
        board,
        space,
        input.name,
        input.color.slug(),
        by,
    )
    .fetch_one(&mut *tx)
    .await;
    let id = match added {
        Ok(id) => id,
        Err(err) if taken(&err) => return Ok(Saved::Taken),
        Err(err) => return Err(err),
    };
    tx.commit().await?;
    Ok(Saved::Saved(Label { id, space_id: space, name: input.name.clone(), color: input.color }))
}

/// Renames a label or changes its color; `input` is already checked.
pub async fn update(db: &PgPool, board: Uuid, id: Uuid, input: &LabelInput) -> sqlx::Result<Saved> {
    let row = sqlx::query!(
        "UPDATE work_item_labels SET name = $3, color = $4 WHERE board_id = $1 AND id = $2 RETURNING space_id",
        board,
        id,
        input.name,
        input.color.slug(),
    )
    .fetch_optional(db)
    .await;
    match row {
        Ok(Some(row)) => {
            Ok(Saved::Saved(Label { id, space_id: row.space_id, name: input.name.clone(), color: input.color }))
        }
        Ok(None) => Ok(Saved::Gone),
        Err(err) if taken(&err) => Ok(Saved::Taken),
        Err(err) => Err(err),
    }
}

/// Deletes a label, taking it off every item. False if there's no such
/// label on the board.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("DELETE FROM work_item_labels WHERE board_id = $1 AND id = $2", board, id).one(db).await
}

/// Gives item `item` (on todo board `space`) exactly `labels`, leaving
/// out any that aren't that todo board's. Run inside the change's own
/// transaction, which has checked the item can be changed.
pub async fn set(conn: &mut PgConnection, board: Uuid, item: Uuid, space: Uuid, labels: &[Uuid]) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM work_item_label_links WHERE work_item_id = $1 AND NOT (label_id = ANY($2))",
        item,
        labels,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO work_item_label_links (board_id, work_item_id, label_id)
         SELECT $1, $2, l.id FROM work_item_labels l WHERE l.id = ANY($4) AND l.space_id = $3
         ON CONFLICT DO NOTHING",
        board,
        item,
        space,
        labels,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
