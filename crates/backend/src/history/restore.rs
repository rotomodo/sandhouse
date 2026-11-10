//! Bringing a board's spaces back to a snapshot.
//!
//! In one transaction (`REPEATABLE READ`, its keys between tables checked
//! at commit):
//!
//! 1. What's there now is read and saved as a `BeforeRestore` snapshot,
//!    and nothing changes until that's recorded, so the restore can be
//!    undone by restoring that.
//! 2. The snapshot's rows are made to fit today (`upgrade` for schema
//!    changes since, `fit` for people and parents that are gone).
//! 3. Rows that aren't in it are deleted, and its rows are written back
//!    over what's there (`apply`), only where they differ, so what's the
//!    same isn't touched (nor its study progress, comments, …).
//!
//! Someone changing a row meanwhile makes the commit fail rather than be
//! lost: the restore starts over, saving again. Rows added meanwhile, which
//! it can't see, stay. Everything worked out from the rows (links, search,
//! activity) follows from the tables' triggers, as for any other write.
//! Space documents (`scope::DOCS`) are written back as new edits
//! (`db::space_docs::bring_back`), which apps merge in like anyone's,
//! after the rows: a work item's document, saved, writes its row's copy
//! of its title and description again.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use sqlx::{PgConnection, PgPool, types::Json};
use uuid::Uuid;

use super::{
    HistoryError, Saving,
    format::{Manifest, Rows},
    load, load_manifest, save,
    scope::{self, Shape, TABLES, quoted},
};
use crate::{db, files::FileStore};
use models::history::{HISTORY_DAYS, SnapshotKind};

/// Tries before giving up when people keep changing what's restored.
const ATTEMPTS: usize = 3;

/// Brings `board`'s spaces back to `snapshot` (one from the last
/// `HISTORY_DAYS`), for `by`. Returns the snapshot of what was there
/// before, which undoes it.
pub async fn restore(
    files: &FileStore,
    db: &PgPool,
    board: Uuid,
    snapshot: Uuid,
    by: Uuid,
) -> Result<Uuid, HistoryError> {
    // As `take`: what's there now can't be kept while data waits to move.
    if !crate::migrate::pending(db).await?.is_empty() {
        return Err(HistoryError::Broken("the board's content is being moved; try again later".into()));
    }
    let (manifest_key, taken_at) =
        db::history::find(db, board, snapshot, HISTORY_DAYS).await?.ok_or(HistoryError::NotFound)?;
    let manifest = load_manifest(files, &manifest_key).await?;
    if manifest.board != board {
        return Err(HistoryError::Broken("the snapshot is another board's".into()));
    }
    if manifest.schema_version < DOCUMENTS_SINCE {
        return Err(HistoryError::Broken("this snapshot is from before spaces were documents".into()));
    }
    let target = load(files, &manifest).await?;
    let mut attempt = 0;
    loop {
        attempt += 1;
        match try_restore(files, db, board, &manifest, &target, (snapshot, taken_at), by).await {
            Err(HistoryError::Db(err)) if attempt < ATTEMPTS && conflicted(&err) => {
                tracing::info!(board = %board, attempt, "a restore met a change; starting over");
            }
            done => return done,
        }
    }
}

/// Whether `err` is two transactions meeting, which trying again resolves.
fn conflicted(err: &sqlx::Error) -> bool {
    err.as_database_error().and_then(|err| err.code()).is_some_and(|code| code == "40001" || code == "40P01")
}

async fn try_restore(
    files: &FileStore,
    db: &PgPool,
    board: Uuid,
    manifest: &Manifest,
    target: &Rows,
    restoring: (Uuid, DateTime<Utc>),
    by: Uuid,
) -> Result<Uuid, HistoryError> {
    let mut tx = db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ").execute(&mut *tx).await?;
    sqlx::query("SET CONSTRAINTS ALL DEFERRED").execute(&mut *tx).await?;
    let shapes = scope::shapes(&mut tx).await?;
    let now = scope::export(&mut tx, &shapes, board).await?;
    // Kept and recorded (on its own connection) before anything changes.
    let saving = Saving { kind: SnapshotKind::BeforeRestore, by: Some(by), restored_to: Some(restoring) };
    let before = save(files, db, board, &now, saving).await?.ok_or_else(|| HistoryError::Broken("not saved".into()))?;

    let mut rows = parse(target)?;
    upgrade(&mut rows, manifest.schema_version);
    fit(&mut tx, &shapes, &mut rows).await?;
    apply(&mut tx, &shapes, board, &rows).await?;
    bring_back_docs(&mut tx, rows.get(scope::DOCS).map(Vec::as_slice).unwrap_or_default(), by).await?;
    tx.commit().await?;
    tracing::info!(board = %board, snapshot = %restoring.0, before = %before, by = %by, "restored a board's spaces");
    Ok(before)
}

/// A row, read: its key (as the snapshot has it) and columns.
type ParsedRow = (String, Map<String, Value>);

/// Every table's rows, read.
type Parsed = HashMap<String, Vec<ParsedRow>>;

fn parse(rows: &Rows) -> Result<Parsed, HistoryError> {
    rows.iter()
        .map(|(table, rows)| {
            let parsed = rows
                .iter()
                .map(|row| match serde_json::from_str(&row.json) {
                    Ok(Value::Object(columns)) => Ok((row.key.clone(), columns)),
                    _ => Err(HistoryError::Broken(format!("a row of {table} isn't an object"))),
                })
                .collect::<Result<_, _>>()?;
            Ok((table.clone(), parsed))
        })
        .collect()
}

/// The first schema whose snapshots have spaces' content as documents:
/// older ones held it in tables since dropped, and can't be restored.
const DOCUMENTS_SINCE: i64 = 20261210000001;

/// Brings rows kept under an older schema (`from`, the migration they were
/// taken after, `DOCUMENTS_SINCE` or later) up to today's. Columns added since need nothing (they take their
/// default), nor do columns dropped (they're left out); but a migration
/// that renames or splits a column or table in `scope::TABLES`, or changes
/// what a column holds, adds a step here for snapshots taken before it,
/// like:
///
/// ```ignore
/// if from < 20270101000001 {
///     for (_, row) in rows.get_mut("work_items").into_iter().flatten() {
///         if let Some(body) = row.remove("description") { row.insert("body".into(), body); }
///     }
/// }
/// ```
fn upgrade(_rows: &mut Parsed, _from: i64) {}

/// Writes the snapshot's documents back (`db::space_docs::bring_back`),
/// those that others belong to first. `apply` has deleted those it hasn't.
async fn bring_back_docs(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    rows: &[ParsedRow],
    by: Uuid,
) -> Result<(), HistoryError> {
    let mut kept: Vec<db::space_docs::Kept> = rows
        .iter()
        .map(|(_, row)| {
            let uuid = |column: &str| row.get(column).and_then(Value::as_str).and_then(|id| id.parse::<Uuid>().ok());
            let time = |column: &str| {
                row.get(column).cloned().and_then(|value| serde_json::from_value::<DateTime<Utc>>(value).ok())
            };
            let broken = || HistoryError::Broken("a snapshot's document lacks its id, board or space".into());
            Ok(db::space_docs::Kept {
                id: uuid("id").ok_or_else(broken)?,
                place: db::space_docs::Place {
                    board: uuid("board_id").ok_or_else(broken)?,
                    space: uuid("space_id").ok_or_else(broken)?,
                    parent: uuid("parent_id"),
                },
                kind: row.get("kind").and_then(Value::as_str).unwrap_or_default().to_owned(),
                value: row.get("value").cloned().unwrap_or(Value::Null),
                created_by: uuid("created_by"),
                created_at: time("created_at").unwrap_or_else(Utc::now),
                trashed_at: time("trashed_at"),
                trashed_by: uuid("trashed_by"),
                position: row.get("position").and_then(Value::as_i64).and_then(|at| i32::try_from(at).ok()),
            })
        })
        .collect::<Result<_, HistoryError>>()?;
    parents_first(&mut kept);
    for doc in &kept {
        db::space_docs::bring_back(tx, doc, by).await?;
    }
    Ok(())
}

/// Puts each document after those above it (its folder, the folder that's
/// in, ...), however deep: by how many of its parents are among `kept`.
fn parents_first(kept: &mut [db::space_docs::Kept]) {
    let parents: HashMap<Uuid, Option<Uuid>> = kept.iter().map(|doc| (doc.id, doc.place.parent)).collect();
    let depth = |mut at: Option<Uuid>| {
        let mut depth = 0;
        // Bounded, in case of a loop.
        while let Some(up) = at.and_then(|id| parents.get(&id)).filter(|_| depth < parents.len()) {
            depth += 1;
            at = *up;
        }
        depth
    };
    kept.sort_by_cached_key(|doc| depth(doc.place.parent));
}

/// Makes the rows fit the database as it is now: a column pointing at
/// someone whose account is gone is cleared, or the row dropped if it
/// can't be without them (a private space, a member list); and a row whose
/// parent isn't coming back either (a page of a dropped private space) is
/// dropped, or its pointer cleared, as deleting the parent would.
async fn fit(conn: &mut PgConnection, shapes: &HashMap<String, Shape>, rows: &mut Parsed) -> sqlx::Result<()> {
    // People.
    let mut mentioned: HashSet<Uuid> = HashSet::new();
    for (table, table_rows) in rows.iter() {
        let Some(shape) = shapes.get(table) else { continue };
        for fk in shape.foreign_keys.iter().filter(|fk| fk.parent == "users" && fk.columns.len() == 1) {
            for (_, row) in table_rows {
                if let Some(id) = row.get(&fk.columns[0]).and_then(Value::as_str).and_then(|id| id.parse().ok()) {
                    mentioned.insert(id);
                }
            }
        }
    }
    let mentioned: Vec<Uuid> = mentioned.into_iter().collect();
    let here: HashSet<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE id = ANY($1)")
        .bind(&mentioned)
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .collect();
    for (table, table_rows) in rows.iter_mut() {
        let Some(shape) = shapes.get(table) else { continue };
        for fk in shape.foreign_keys.iter().filter(|fk| fk.parent == "users" && fk.columns.len() == 1) {
            let column = &fk.columns[0];
            table_rows.retain_mut(|(_, row)| {
                let gone = row
                    .get(column)
                    .and_then(Value::as_str)
                    .and_then(|id| id.parse::<Uuid>().ok())
                    .is_some_and(|id| !here.contains(&id));
                if !gone {
                    true
                } else if fk.on_delete == 'n' {
                    row.insert(column.clone(), Value::Null);
                    true
                } else {
                    false
                }
            });
        }
    }

    // Parents within the snapshot, until nothing more goes (a page's
    // parent page can go because its own did).
    loop {
        let mut changed = false;
        for table in TABLES {
            let Some(shape) = shapes.get(table.name) else { continue };
            for fk in &shape.foreign_keys {
                if scope::table(&fk.parent).is_none() || !rows.contains_key(&fk.parent) {
                    continue;
                }
                let parents: HashSet<String> =
                    rows[&fk.parent].iter().map(|(_, row)| tuple(row, &fk.parent_columns)).collect();
                let Some(table_rows) = rows.get_mut(table.name) else { continue };
                table_rows.retain_mut(|(_, row)| {
                    if fk.columns.iter().any(|column| row.get(column).is_none_or(Value::is_null))
                        || parents.contains(&tuple(row, &fk.columns))
                    {
                        return true;
                    }
                    changed = true;
                    if fk.on_delete == 'n' {
                        for column in &fk.columns {
                            row.insert(column.clone(), Value::Null);
                        }
                        true
                    } else {
                        false
                    }
                });
            }
        }
        if !changed {
            return Ok(());
        }
    }
}

/// `columns` of `row`, as one comparable string.
fn tuple(row: &Map<String, Value>, columns: &[String]) -> String {
    let values: Vec<&Value> = columns.iter().map(|column| row.get(column).unwrap_or(&Value::Null)).collect();
    serde_json::to_string(&values).unwrap_or_default()
}

/// Deletes what isn't in `rows` (children first), then writes `rows` over
/// what's there (parents first; their keys are checked at commit anyway).
/// Tables the snapshot doesn't have (made since) are left as they are.
async fn apply(
    conn: &mut PgConnection,
    shapes: &HashMap<String, Shape>,
    board: Uuid,
    rows: &Parsed,
) -> sqlx::Result<()> {
    let tables: Vec<(&scope::Table, &Shape, &Vec<ParsedRow>)> =
        TABLES.iter().filter_map(|table| Some((table, shapes.get(table.name)?, rows.get(table.name)?))).collect();

    for (table, shape, table_rows) in tables.iter().rev() {
        let keys: Vec<&str> = table_rows.iter().map(|(key, _)| key.as_str()).collect();
        let sql = format!(
            "DELETE FROM {name} t WHERE {scope} AND NOT ({key} = ANY($2))",
            name = quoted(table.name),
            scope = table.scope,
            key = scope::key_expr(shape, "t"),
        );
        sqlx::query(&sql).bind(board).bind(&keys).execute(&mut *conn).await?;
    }

    for (table, shape, table_rows) in &tables {
        // Written back as edits (`bring_back_docs`).
        if table_rows.is_empty() || table.name == scope::DOCS {
            continue;
        }
        let present: HashSet<&str> = table_rows.iter().flat_map(|(_, row)| row.keys().map(String::as_str)).collect();
        let columns: Vec<&str> =
            shape.columns.iter().map(String::as_str).filter(|column| present.contains(column)).collect();
        if !shape.key.iter().all(|column| columns.contains(&column.as_str())) {
            tracing::warn!(table = table.name, "a snapshot's rows lack the table's key; left as it is");
            continue;
        }
        let list = |prefix: &str, of: &[&str]| -> String {
            of.iter().map(|column| format!("{prefix}{}", quoted(column))).collect::<Vec<_>>().join(", ")
        };
        let written: Vec<&str> = columns
            .iter()
            .copied()
            .filter(|column| !shape.key.iter().any(|key| key == column) && *column != "version")
            .collect();
        let compared: Vec<&str> = written.iter().copied().filter(|column| *column != "updated_at").collect();
        let on_conflict = if written.is_empty() {
            "DO NOTHING".to_owned()
        } else {
            let mut set: Vec<String> =
                written.iter().map(|column| format!("{c} = EXCLUDED.{c}", c = quoted(column))).collect();
            if shape.columns.iter().any(|column| column == "version") {
                set.push("\"version\" = cur.\"version\" + 1".to_owned());
            }
            let differs = if compared.is_empty() {
                "true".to_owned()
            } else {
                format!("({}) IS DISTINCT FROM ({})", list("cur.", &compared), list("EXCLUDED.", &compared))
            };
            format!("DO UPDATE SET {} WHERE {differs}", set.join(", "))
        };
        let sql = format!(
            "INSERT INTO {name} AS cur ({cols}) SELECT {cols} FROM jsonb_populate_recordset(NULL::{name}, $1::jsonb)
             ON CONFLICT ({key}) {on_conflict}",
            name = quoted(table.name),
            cols = list("", &columns),
            key = list("", &shape.key.iter().map(String::as_str).collect::<Vec<_>>()),
        );
        let values: Vec<&Map<String, Value>> = table_rows.iter().map(|(_, row)| row).collect();
        sqlx::query(&sql).bind(Json(values)).execute(&mut *conn).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: u128, parent: Option<u128>) -> db::space_docs::Kept {
        db::space_docs::Kept {
            id: Uuid::from_u128(id),
            place: db::space_docs::Place {
                board: Uuid::nil(),
                space: Uuid::nil(),
                parent: parent.map(Uuid::from_u128),
            },
            kind: "folder".into(),
            value: Value::Null,
            created_by: None,
            created_at: Utc::now(),
            trashed_at: None,
            trashed_by: None,
            position: None,
        }
    }

    #[test]
    fn parents_come_back_before_what_is_in_them() {
        let mut kept = vec![doc(4, Some(3)), doc(3, Some(2)), doc(2, Some(1)), doc(1, None), doc(5, Some(9))];
        parents_first(&mut kept);
        let order: Vec<u128> = kept.iter().map(|doc| doc.id.as_u128()).collect();
        assert_eq!(order, [1, 5, 2, 3, 4]);
        // A loop doesn't hang.
        parents_first(&mut [doc(6, Some(7)), doc(7, Some(6))]);
    }
}
