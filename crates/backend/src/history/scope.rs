//! What a snapshot holds: the rows of a board's spaces, table by table,
//! and what the database says about those tables today (their columns,
//! keys and foreign keys), which a restore needs to write old rows into
//! them.

use std::collections::HashMap;

use serde_json::{Map, Value};
use sqlx::{PgConnection, Row as _};
use uuid::Uuid;

use super::format::{Row, Rows};
use crate::db;

/// A table whose rows belong to a board's spaces, and how to find a
/// board's (`t` is the table, `$1` the board).
pub struct Table {
    pub name: &'static str,
    pub scope: &'static str,
}

/// Every table in a snapshot, each after those it points at. A new kind
/// of space (or a new table under one) goes here, with a trigger calling
/// `note_board_content_changed` (see `migrations/*_study_documents.sql`). Members, roles,
/// settings, channels, meetings and everything worked out from the
/// content (search vectors, links, activity) aren't snapshots' to keep.
pub const TABLES: &[Table] = &[
    Table { name: "spaces", scope: "t.board_id = $1" },
    Table { name: "space_members", scope: "t.space_id IN (SELECT id FROM spaces WHERE board_id = $1)" },
    Table { name: "space_apps", scope: "t.board_id = $1" },
    Table { name: "space_app_data", scope: "t.space_id IN (SELECT id FROM spaces WHERE board_id = $1)" },
    Table { name: "board_pages", scope: "t.board_id = $1" },
    Table { name: "page_members", scope: "t.page_id IN (SELECT id FROM board_pages WHERE board_id = $1)" },
    Table { name: "work_item_cycles", scope: "t.board_id = $1" },
    Table { name: "work_item_labels", scope: "t.board_id = $1" },
    Table { name: "work_items", scope: "t.board_id = $1" },
    Table { name: "work_item_label_links", scope: "t.board_id = $1" },
    Table { name: "work_item_checklists", scope: "t.board_id = $1" },
    Table { name: "work_item_subitems", scope: "t.work_item_id IN (SELECT id FROM work_items WHERE board_id = $1)" },
    Table { name: DOCS, scope: "t.board_id = $1" },
    Table { name: "diagrams", scope: "t.board_id = $1" },
    Table { name: "presentations", scope: "t.board_id = $1" },
    Table { name: "latex_docs", scope: "t.board_id = $1" },
    Table { name: "latex_files", scope: "t.doc_id IN (SELECT id FROM latex_docs WHERE board_id = $1)" },
    Table { name: "latex_refs", scope: "t.board_id = $1" },
];

/// Space documents (`db::space_docs`), which a snapshot keeps as what they
/// read as (`value`) beside their row's own columns, not as Loro's bytes:
/// a restore writes that back as a new edit (`restore`), which apps
/// holding a later version take in rather than undo.
pub const DOCS: &str = "space_docs";

/// What `export` leaves out of a document's row: Loro's bytes, and what's
/// taken from the content.
const DOC_DERIVED: &[&str] = &["snapshot", "folded", "head", "title", "plain_text", "item_ids", "size"];

pub fn table(name: &str) -> Option<&'static Table> {
    TABLES.iter().find(|table| table.name == name)
}

/// A table as the database has it now.
#[derive(Debug, Default)]
pub struct Shape {
    /// Its columns, in order, but those it fills itself (generated, or
    /// identity `ALWAYS`), which can't be written.
    pub columns: Vec<String>,
    /// Its primary key's columns.
    pub key: Vec<String>,
    pub foreign_keys: Vec<ForeignKey>,
}

#[derive(Debug)]
pub struct ForeignKey {
    pub columns: Vec<String>,
    pub parent: String,
    pub parent_columns: Vec<String>,
    /// What deleting the parent does: `c` cascade, `n` set null, …
    pub on_delete: char,
}

/// The shape of every table in `TABLES` that exists.
pub async fn shapes(conn: &mut PgConnection) -> sqlx::Result<HashMap<String, Shape>> {
    let names: Vec<&str> = TABLES.iter().map(|table| table.name).collect();
    let mut shapes: HashMap<String, Shape> = HashMap::new();
    let columns = sqlx::query(
        "SELECT c.relname::text, a.attname::text
         FROM pg_attribute a
         JOIN pg_class c ON c.oid = a.attrelid
         JOIN pg_namespace n ON n.oid = c.relnamespace
         WHERE n.nspname = current_schema() AND c.relname = ANY($1) AND a.attnum > 0 AND NOT a.attisdropped
           AND a.attgenerated = '' AND a.attidentity <> 'a'
         ORDER BY c.relname, a.attnum",
    )
    .bind(&names)
    .fetch_all(&mut *conn)
    .await?;
    for row in columns {
        shapes.entry(row.get(0)).or_default().columns.push(row.get(1));
    }
    let keys = sqlx::query(
        "SELECT c.relname::text,
                array(SELECT a.attname::text FROM unnest(i.indkey) WITH ORDINALITY k (num, ord)
                      JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = k.num ORDER BY k.ord)
         FROM pg_index i
         JOIN pg_class c ON c.oid = i.indrelid
         JOIN pg_namespace n ON n.oid = c.relnamespace
         WHERE n.nspname = current_schema() AND i.indisprimary AND c.relname = ANY($1)",
    )
    .bind(&names)
    .fetch_all(&mut *conn)
    .await?;
    for row in keys {
        if let Some(shape) = shapes.get_mut(&row.get::<String, _>(0)) {
            shape.key = row.get(1);
        }
    }
    let foreign_keys = sqlx::query(
        "SELECT child.relname::text,
                array(SELECT a.attname::text FROM unnest(con.conkey) WITH ORDINALITY k (num, ord)
                      JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.num ORDER BY k.ord),
                parent.relname::text,
                array(SELECT a.attname::text FROM unnest(con.confkey) WITH ORDINALITY k (num, ord)
                      JOIN pg_attribute a ON a.attrelid = con.confrelid AND a.attnum = k.num ORDER BY k.ord),
                con.confdeltype::text
         FROM pg_constraint con
         JOIN pg_class child ON child.oid = con.conrelid
         JOIN pg_class parent ON parent.oid = con.confrelid
         JOIN pg_namespace n ON n.oid = child.relnamespace
         WHERE n.nspname = current_schema() AND con.contype = 'f' AND child.relname = ANY($1)",
    )
    .bind(&names)
    .fetch_all(&mut *conn)
    .await?;
    for row in foreign_keys {
        if let Some(shape) = shapes.get_mut(&row.get::<String, _>(0)) {
            let on_delete: String = row.get(4);
            shape.foreign_keys.push(ForeignKey {
                columns: row.get(1),
                parent: row.get(2),
                parent_columns: row.get(3),
                on_delete: on_delete.chars().next().unwrap_or('a'),
            });
        }
    }
    Ok(shapes)
}

/// `name` quoted as an SQL identifier.
pub fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The expression that makes a row's key: its primary key's columns as a
/// JSON array, as text. The same expression reads keys back, so they
/// compare as text.
pub fn key_expr(shape: &Shape, alias: &str) -> String {
    let columns: Vec<String> = shape.key.iter().map(|column| format!("{alias}.{}", quoted(column))).collect();
    format!("jsonb_build_array({})::text", columns.join(", "))
}

/// Every row of `board`'s spaces, read on `conn` (in one transaction, for
/// a view of them all at one moment).
pub async fn export(conn: &mut PgConnection, shapes: &HashMap<String, Shape>, board: Uuid) -> sqlx::Result<Rows> {
    let mut rows = Rows::new();
    for table in TABLES {
        let Some(shape) = shapes.get(table.name) else { continue };
        if table.name == DOCS {
            rows.insert(DOCS.to_owned(), export_docs(conn, shape, board).await?);
            continue;
        }
        let sql = format!(
            "SELECT {key} AS key, to_jsonb(t)::text AS json FROM {name} t WHERE {scope} ORDER BY 1",
            key = key_expr(shape, "t"),
            name = quoted(table.name),
            scope = table.scope,
        );
        let found = sqlx::query(&sql).bind(board).fetch_all(&mut *conn).await?;
        rows.insert(
            table.name.to_owned(),
            found.into_iter().map(|row| Row { key: row.get("key"), json: row.get("json") }).collect(),
        );
    }
    Ok(rows)
}

/// The board's documents (`DOCS`), each its row but what's derived, with
/// what it reads as (`value`).
async fn export_docs(conn: &mut PgConnection, shape: &Shape, board: Uuid) -> sqlx::Result<Vec<Row>> {
    let derived = DOC_DERIVED.iter().map(|column| format!(" - '{column}'")).collect::<String>();
    let sql = format!(
        "SELECT {key} AS key, (to_jsonb(t){derived})::text AS json, t.id, t.snapshot, t.folded
         FROM space_docs t WHERE t.board_id = $1 ORDER BY 1",
        key = key_expr(shape, "t"),
    );
    let found = sqlx::query(&sql).bind(board).fetch_all(&mut *conn).await?;
    let mut rows = Vec::with_capacity(found.len());
    for row in found {
        let snapshot: Vec<u8> = row.get("snapshot");
        let doc = db::space_docs::load(conn, row.get("id"), &snapshot, row.get("folded")).await?;
        let json: String = row.get("json");
        let mut columns: Map<String, Value> =
            serde_json::from_str(&json).map_err(|err| sqlx::Error::Decode(err.into()))?;
        columns.insert("value".into(), models::space_doc::read(&doc));
        let json = serde_json::to_string(&columns).map_err(|err| sqlx::Error::Decode(err.into()))?;
        rows.push(Row { key: row.get("key"), json });
    }
    Ok(rows)
}

/// The uploaded files `rows` point at: every `object_key` there is.
pub fn objects(rows: &Rows) -> Vec<String> {
    let mut keys: Vec<String> = rows
        .values()
        .flatten()
        .filter(|row| row.json.contains("\"object_key\""))
        .filter_map(|row| {
            let value: serde_json::Value = serde_json::from_str(&row.json).ok()?;
            value.get("object_key")?.as_str().map(str::to_owned)
        })
        .collect();
    keys.sort();
    keys.dedup();
    keys
}
