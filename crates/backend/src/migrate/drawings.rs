//! Diagrams and presentations, from their tables (`diagrams`,
//! `presentations`) to space documents
//! (20261207000001_diagram_slide_documents.sql). They keep their ids, so
//! links to them still work, and so do their shapes' and slides'.

use anyhow::ensure;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};

use super::study::{Row, create};
use crate::db::space_docs::Place;
use models::{diagram::DIAGRAM, slides::PRESENTATION};

/// Whether a diagram or presentation hasn't moved yet.
pub(super) async fn needed(db: &mut sqlx::PgConnection) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM diagrams g WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = g.id))
               OR EXISTS (SELECT 1 FROM presentations p WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = p.id))
               AS "needed!""#
    )
    .fetch_one(db)
    .await
}

pub(super) async fn run(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<String> {
    let diagrams = sqlx::query!(
        "SELECT id, board_id, space_id, title, doc, created_by, updated_by, created_at, updated_at, trashed_at, trashed_by
         FROM diagrams g WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = g.id)
         ORDER BY position, created_at, id"
    )
    .fetch_all(&mut **tx)
    .await?;
    for diagram in &diagrams {
        let row = Row {
            created_by: diagram.created_by,
            updated_by: diagram.updated_by,
            created_at: diagram.created_at,
            updated_at: diagram.updated_at,
            trashed_at: diagram.trashed_at,
            trashed_by: diagram.trashed_by,
        };
        let place = Place { board: diagram.board_id, space: diagram.space_id, parent: None };
        create(tx, place, diagram.id, &DIAGRAM, with_title(&diagram.doc, &diagram.title), &row).await?;
    }
    let presentations = sqlx::query!(
        "SELECT id, board_id, space_id, title, doc, created_by, updated_by, created_at, updated_at, trashed_at, trashed_by
         FROM presentations p WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = p.id)
         ORDER BY position, created_at, id"
    )
    .fetch_all(&mut **tx)
    .await?;
    for presentation in &presentations {
        let row = Row {
            created_by: presentation.created_by,
            updated_by: presentation.updated_by,
            created_at: presentation.created_at,
            updated_at: presentation.updated_at,
            trashed_at: presentation.trashed_at,
            trashed_by: presentation.trashed_by,
        };
        let place = Place { board: presentation.board_id, space: presentation.space_id, parent: None };
        let value = with_title(&presentation.doc, &presentation.title);
        create(tx, place, presentation.id, &PRESENTATION, value, &row).await?;
    }
    check(tx).await?;
    Ok(format!("{} diagrams, {} presentations", diagrams.len(), presentations.len()))
}

/// A row's `doc` with its title in, as the document has both.
fn with_title(doc: &Value, title: &str) -> Value {
    let mut value = match doc {
        Value::Object(doc) => Value::Object(doc.clone()),
        _ => json!({}),
    };
    value["title"] = Value::String(title.to_owned());
    value
}

/// Everything in the old tables is in the new one, whole.
async fn check(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<()> {
    let missing = sqlx::query_scalar!(
        r#"SELECT g.id AS "id!" FROM diagrams g
           LEFT JOIN space_docs s ON s.id = g.id AND s.kind = 'diagram'
           WHERE s.id IS NULL OR s.title <> g.title OR s.space_id <> g.space_id
              OR s.size <> jsonb_array_length(COALESCE(g.doc -> 'shapes', '[]'))
           UNION ALL
           SELECT p.id FROM presentations p
           LEFT JOIN space_docs s ON s.id = p.id AND s.kind = 'slides'
           WHERE s.id IS NULL OR s.title <> p.title OR s.space_id <> p.space_id
              OR s.size <> jsonb_array_length(COALESCE(p.doc -> 'slides', '[]'))"#
    )
    .fetch_all(&mut **tx)
    .await?;
    ensure!(missing.is_empty(), "not moved over whole: {missing:?}");
    Ok(())
}
