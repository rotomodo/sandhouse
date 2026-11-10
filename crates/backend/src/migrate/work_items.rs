//! Work items' bodies, from their row and tables (`work_items.title` and
//! `description`, `work_item_checklists`, `work_item_subitems`) to space
//! documents with the item's id (20261210000001_work_item_documents.sql).
//! Checklists and sub-items keep their ids, so promoting or moving one
//! still finds it. The row stays, with what's queried.

use anyhow::ensure;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};

use super::study::{Row, create};
use crate::db::space_docs::Place;
use models::work_item::WORK_ITEM;

/// Whether a work item has no body yet.
pub(super) async fn needed(db: &mut sqlx::PgConnection) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM work_items w WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = w.id))
           AS "needed!""#
    )
    .fetch_one(db)
    .await
}

pub(super) async fn run(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<String> {
    let items = sqlx::query!(
        "SELECT id, board_id, space_id, title, description, position, created_by, created_at, updated_at,
                trashed_at, trashed_by
         FROM work_items w WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = w.id)
         ORDER BY space_id, position, created_at, id"
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut subitems = 0;
    for item in &items {
        let lists = sqlx::query!(
            "SELECT id, title FROM work_item_checklists WHERE work_item_id = $1 ORDER BY position, created_at, id",
            item.id,
        )
        .fetch_all(&mut **tx)
        .await?;
        let mut checklists = Vec::new();
        for list in &lists {
            let rows = sqlx::query!(
                "SELECT id, title, done FROM work_item_subitems WHERE checklist_id = $1 ORDER BY position, created_at, id",
                list.id,
            )
            .fetch_all(&mut **tx)
            .await?;
            subitems += rows.len();
            let items: Vec<Value> = rows
                .iter()
                .map(|row| json!({ "id": row.id.to_string(), "title": row.title, "done": row.done }))
                .collect();
            checklists.push(json!({ "id": list.id.to_string(), "title": list.title, "items": items }));
        }
        let value = json!({ "title": item.title, "description": item.description, "checklists": checklists });
        let row = Row {
            created_by: item.created_by,
            updated_by: item.created_by,
            created_at: item.created_at,
            updated_at: item.updated_at,
            trashed_at: item.trashed_at,
            trashed_by: item.trashed_by,
        };
        let place = Place { board: item.board_id, space: item.space_id, parent: None };
        create(tx, place, item.id, &WORK_ITEM, value, &row).await?;
        sqlx::query!("UPDATE space_docs SET position = $2 WHERE id = $1", item.id, item.position)
            .execute(&mut **tx)
            .await?;
    }
    check(tx).await?;
    Ok(format!("{} work items ({subitems} sub-items)", items.len()))
}

/// Every work item has its body, whole.
async fn check(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<()> {
    let missing = sqlx::query_scalar!(
        r#"SELECT w.id AS "id!" FROM work_items w
           LEFT JOIN space_docs s ON s.id = w.id AND s.kind = 'work-item'
           WHERE s.id IS NULL OR s.title <> trim(w.title) OR s.space_id <> w.space_id
              OR s.size <> (SELECT count(*) FROM work_item_subitems i WHERE i.work_item_id = w.id)"#
    )
    .fetch_all(&mut **tx)
    .await?;
    ensure!(missing.is_empty(), "not moved over whole: {missing:?}");
    Ok(())
}
