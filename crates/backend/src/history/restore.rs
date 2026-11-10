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

/// Brings rows kept under an older schema (`from`, the migration they were
/// taken after) up to today's. Columns added since need nothing (they take
/// their default), nor do columns dropped (they're left out); but a
/// migration that renames or splits a column or table in `scope::TABLES`,
/// or changes what a column holds, adds a step here for snapshots taken
/// before it, like:
///
/// ```ignore
/// if from < 20270101000001 {
///     for (_, row) in rows.get_mut("work_items").into_iter().flatten() {
///         if let Some(body) = row.remove("description") { row.insert("body".into(), body); }
///     }
/// }
/// ```
fn upgrade(rows: &mut Parsed, from: i64) {
    if from < 20261204000001 {
        into_checklists(rows);
    }
    // Study rows from before decks and quizzes were documents, whenever
    // the snapshot was taken: none is taken while that move is waiting.
    into_documents(rows);
}

/// Rows of kinds that became documents, from their old tables, as the
/// documents `migrate` made of them: decks (their cards' ids and all) and
/// quizzes, diagrams and presentations, pages and LaTeX, and work items'
/// bodies.
fn into_documents(rows: &mut Parsed) {
    let mut docs = Vec::new();
    // A diagram's or presentation's row holds its title, and its content
    // whole in `doc`.
    for (table, kind) in [("diagrams", "diagram"), ("presentations", "slides")] {
        for (_, row) in rows.remove(table).unwrap_or_default() {
            let mut value = match row.get("doc") {
                Some(Value::Object(doc)) => doc.clone(),
                _ => Map::new(),
            };
            value.insert("title".into(), row.get("title").cloned().unwrap_or(Value::Null));
            let space = row.get("space_id").cloned().unwrap_or(Value::Null);
            docs.push(doc_row(&row, kind, space, Value::Null, Value::Object(value)));
        }
    }
    rows.entry(scope::DOCS.to_owned()).or_default().extend(docs);
    pages_into_documents(rows);
    latex_into_documents(rows);
    study_into_documents(rows);
    work_items_into_documents(rows);
}

/// Work items' bodies, from their rows' title and description and from
/// `work_item_checklists` and `work_item_subitems` (ids kept), as
/// `migrate` made them, for each work item the snapshot has no document
/// for. Its row stays, with what's queried.
fn work_items_into_documents(rows: &mut Parsed) {
    let mut lists = rows.remove("work_item_checklists").unwrap_or_default();
    let mut subitems = rows.remove("work_item_subitems").unwrap_or_default();
    let text = |row: &Map<String, Value>, column: &str| row.get(column).cloned().unwrap_or(Value::Null);
    let id_of = |row: &Map<String, Value>| row.get("id").and_then(Value::as_str).map(str::to_owned);
    let have: HashSet<String> = rows.get(scope::DOCS).into_iter().flatten().filter_map(|(_, row)| id_of(row)).collect();
    // In their order.
    let order = |row: &Map<String, Value>| {
        (
            row.get("position").and_then(Value::as_i64).unwrap_or(0),
            text(row, "created_at").to_string(),
            text(row, "id").to_string(),
        )
    };
    lists.sort_by_key(|(_, row)| order(row));
    subitems.sort_by_key(|(_, row)| order(row));
    let mut docs = Vec::new();
    for (_, item) in rows.get("work_items").into_iter().flatten() {
        let Some(id) = id_of(item).filter(|id| !have.contains(id)) else { continue };
        let checklists: Vec<Value> = lists
            .iter()
            .filter(|(_, list)| list.get("work_item_id").and_then(Value::as_str) == Some(&id))
            .map(|(_, list)| {
                let items: Vec<Value> = subitems
                    .iter()
                    .filter(|(_, sub)| sub.get("checklist_id").is_some_and(|of| Some(of) == list.get("id")))
                    .map(|(_, sub)| {
                        let done = sub.get("done").and_then(Value::as_bool).unwrap_or(false);
                        serde_json::json!({ "id": text(sub, "id"), "title": text(sub, "title"), "done": done })
                    })
                    .collect();
                serde_json::json!({ "id": text(list, "id"), "title": text(list, "title"), "items": items })
            })
            .collect();
        let description = item.get("description").filter(|text| text.is_string()).cloned();
        let value = serde_json::json!({
            "title": text(item, "title"),
            "description": description.unwrap_or_else(|| Value::String(String::new())),
            "checklists": checklists,
        });
        let mut doc = doc_row(item, "work-item", text(item, "space_id"), Value::Null, value);
        doc.1.insert("position".into(), text(item, "position"));
        docs.push(doc);
    }
    rows.entry(scope::DOCS.to_owned()).or_default().extend(docs);
}

/// LaTeX documents, from `latex_docs` and `latex_files`, as `migrate` made
/// them: text files into the document (their ids kept), uploaded ones into
/// `latex_uploads`.
fn latex_into_documents(rows: &mut Parsed) {
    let docs = rows.remove("latex_docs").unwrap_or_default();
    let files = rows.remove("latex_files").unwrap_or_default();
    let mut made = Vec::new();
    let mut uploads = Vec::new();
    for (_, doc) in &docs {
        let Some(id) = doc.get("id").cloned() else { continue };
        let mut texts = Vec::new();
        for (key, file) in files.iter().filter(|(_, file)| file.get("doc_id") == Some(&id)) {
            let path = file.get("path").cloned().unwrap_or(Value::Null);
            match (
                file.get("body").filter(|body| body.is_string()),
                file.get("object_key").filter(|key| key.is_string()),
            ) {
                (Some(body), _) => {
                    texts.push(serde_json::json!({ "id": file.get("id"), "path": path, "body": body }));
                }
                (None, Some(object_key)) => {
                    let mut row = Map::new();
                    for column in ["id", "doc_id", "path", "updated_by", "created_at", "updated_at"] {
                        row.insert(column.into(), file.get(column).cloned().unwrap_or(Value::Null));
                    }
                    row.insert("object_key".into(), object_key.clone());
                    row.insert("data_size".into(), file.get("data_size").cloned().unwrap_or(Value::from(0)));
                    uploads.push((key.clone(), row));
                }
                (None, None) => {}
            }
        }
        // The file it compiles, or (if that's gone) its first .tex.
        let main = doc.get("main_file").and_then(Value::as_str).unwrap_or("main.tex").to_owned();
        let has = |path: &str| texts.iter().any(|file| file["path"] == path);
        let main = if texts.is_empty() || has(&main) {
            main
        } else {
            texts
                .iter()
                .filter_map(|file| file["path"].as_str())
                .find(|path| path.ends_with(".tex"))
                .or_else(|| texts[0]["path"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let value = serde_json::json!({ "title": doc.get("title"), "main": main, "files": texts });
        let space = doc.get("space_id").cloned().unwrap_or(Value::Null);
        let mut row = doc_row(doc, "latex", space, Value::Null, value);
        row.1.insert("position".into(), doc.get("position").cloned().unwrap_or(Value::Null));
        made.push(row);
    }
    rows.entry(scope::DOCS.to_owned()).or_default().extend(made);
    rows.entry("latex_uploads".to_owned()).or_default().extend(uploads);
}

/// Pages, from `board_pages`, as `into_documents`: where they sat (space,
/// parent, order) stays their row's. Permissions are per space now, so
/// `page_members` goes, and a page limited to fewer people than its space
/// is left out, with the pages under it (`fit` drops those, their parent
/// not coming back): the data move gave such pages spaces of their own,
/// which an old snapshot doesn't have, and back in their old space more
/// people would see them than did.
fn pages_into_documents(rows: &mut Parsed) {
    rows.remove("page_members");
    let mut docs = Vec::new();
    for (_, page) in rows.remove("board_pages").unwrap_or_default() {
        if page.get("limit_level").is_some_and(|limit| !limit.is_null()) {
            tracing::warn!(page = ?page.get("id"), "a snapshot's page had a limit of its own; left out");
            continue;
        }
        let text = |column: &str| page.get(column).filter(|text| text.is_string()).cloned();
        let mut value = Map::new();
        value.insert("title".into(), text("title").unwrap_or_else(|| Value::String(String::new())));
        if let Some(emoji) = text("emoji") {
            value.insert("emoji".into(), emoji);
        }
        if page.get("is_template") == Some(&Value::Bool(true)) {
            value.insert("template".into(), Value::Bool(true));
        }
        value.insert("body".into(), text("body").unwrap_or_else(|| Value::String(String::new())));
        let space = page.get("space_id").cloned().unwrap_or(Value::Null);
        let parent = page.get("parent_id").cloned().unwrap_or(Value::Null);
        let mut doc = doc_row(&page, "page", space, parent, Value::Object(value));
        doc.1.insert("position".into(), page.get("position").cloned().unwrap_or(Value::Null));
        docs.push(doc);
    }
    rows.entry(scope::DOCS.to_owned()).or_default().extend(docs);
}

/// Decks, their cards and saved quizzes, as `into_documents`.
fn study_into_documents(rows: &mut Parsed) {
    let decks = rows.remove("study_decks").unwrap_or_default();
    let mut cards = rows.remove("study_cards").unwrap_or_default();
    let quizzes = rows.remove("study_quizzes").unwrap_or_default();
    if decks.is_empty() {
        return;
    }
    let text = |row: &Map<String, Value>, column: &str| row.get(column).cloned().unwrap_or(Value::Null);
    // In each deck's order.
    cards.sort_by(|(_, a), (_, b)| {
        let order = |row: &Map<String, Value>| {
            (
                row.get("position").and_then(Value::as_i64).unwrap_or(0),
                text(row, "created_at").to_string(),
                text(row, "id").to_string(),
            )
        };
        order(a).cmp(&order(b))
    });
    let mut docs = Vec::new();
    let mut spaces: HashMap<String, Value> = HashMap::new();
    for (_, deck) in &decks {
        let Some(id) = deck.get("id").and_then(Value::as_str) else { continue };
        spaces.insert(id.to_owned(), text(deck, "space_id"));
        let deck_cards: Vec<Value> = cards
            .iter()
            .filter(|(_, card)| card.get("deck_id").and_then(Value::as_str) == Some(id))
            .filter_map(|(_, card)| {
                let old = card.get("id")?.as_str()?.parse().ok()?;
                let mut file = Map::new();
                file.insert("id".into(), Value::String(crate::migrate::card_id(old)));
                for side in ["front", "back"] {
                    file.insert(side.into(), card.get(side).cloned().unwrap_or_else(|| Value::String(String::new())));
                }
                for drawing in ["front_diagram", "back_diagram"] {
                    if let Some(doc) = card.get(drawing).filter(|doc| !doc.is_null()) {
                        file.insert(drawing.into(), doc.clone());
                    }
                }
                Some(Value::Object(file))
            })
            .collect();
        let value = serde_json::json!({
            "title": text(deck, "title"),
            "description": text(deck, "description"),
            "cards": deck_cards,
        });
        docs.push(doc_row(deck, "deck", text(deck, "space_id"), Value::Null, value));
    }
    for (_, quiz) in &quizzes {
        let Some(deck) = quiz.get("deck_id").and_then(Value::as_str) else { continue };
        let Some(space) = spaces.get(deck) else { continue };
        let value = serde_json::json!({ "title": text(quiz, "title"), "questions": text(quiz, "questions") });
        docs.push(doc_row(quiz, "quiz", space.clone(), Value::String(deck.to_owned()), value));
    }
    rows.entry(scope::DOCS.to_owned()).or_default().extend(docs);
}

/// A document's row as a snapshot keeps it (`scope::export`), from an old
/// table's row.
fn doc_row(old: &Map<String, Value>, kind: &str, space: Value, parent: Value, value: Value) -> ParsedRow {
    let id = old.get("id").cloned().unwrap_or(Value::Null);
    let mut row = Map::new();
    for column in ["id", "board_id", "created_by", "created_at", "updated_at", "trashed_at", "trashed_by"] {
        row.insert(column.into(), old.get(column).cloned().unwrap_or(Value::Null));
    }
    let updated_by = old.get("updated_by").filter(|by| !by.is_null()).or_else(|| old.get("created_by"));
    row.insert("updated_by".into(), updated_by.cloned().unwrap_or(Value::Null));
    row.insert("space_id".into(), space);
    row.insert("parent_id".into(), parent);
    row.insert("kind".into(), Value::String(kind.into()));
    row.insert("value".into(), value);
    (serde_json::to_string(&[id]).unwrap_or_default(), row)
}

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
    kept.sort_by_key(|doc| doc.place.parent.is_some());
    for doc in &kept {
        db::space_docs::bring_back(tx, doc, by).await?;
    }
    Ok(())
}

/// Sub-items from before checklists: each item's go in one checklist
/// named "Checklist" with the item's own id, as the migration that brought
/// checklists in did (`migrations/20261204000001_work_item_checklists.sql`).
fn into_checklists(rows: &mut Parsed) {
    let boards: HashMap<String, Value> = rows
        .get("work_items")
        .into_iter()
        .flatten()
        .filter_map(|(_, row)| Some((row.get("id")?.as_str()?.to_owned(), row.get("board_id")?.clone())))
        .collect();
    let mut items: Vec<String> = Vec::new();
    for (_, row) in rows.get_mut("work_item_subitems").into_iter().flatten() {
        let Some(item) = row.get("work_item_id").and_then(Value::as_str).map(str::to_owned) else { continue };
        row.insert("checklist_id".into(), Value::String(item.clone()));
        if !items.contains(&item) {
            items.push(item);
        }
    }
    let checklists = items
        .into_iter()
        .filter_map(|item| {
            let board = boards.get(&item)?.clone();
            let mut row = Map::new();
            row.insert("id".into(), Value::String(item.clone()));
            row.insert("board_id".into(), board);
            row.insert("work_item_id".into(), Value::String(item.clone()));
            row.insert("title".into(), Value::String(models::work_item::Checklist::DEFAULT_TITLE.into()));
            row.insert("position".into(), Value::from(1));
            Some((serde_json::to_string(&[Value::String(item)]).unwrap_or_default(), row))
        })
        .collect();
    rows.insert("work_item_checklists".into(), checklists);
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

    fn row(json: Value) -> ParsedRow {
        let Value::Object(map) = json else { unreachable!() };
        (String::new(), map)
    }

    #[test]
    fn sub_items_from_before_checklists_go_in_one_per_item() {
        let item = "00000000-0000-0000-0000-000000000001";
        let board = "00000000-0000-0000-0000-0000000000b0";
        let mut rows: Parsed = HashMap::new();
        rows.insert("work_items".into(), vec![row(serde_json::json!({ "id": item, "board_id": board }))]);
        rows.insert(
            "work_item_subitems".into(),
            vec![
                row(serde_json::json!({ "id": "a", "work_item_id": item })),
                row(serde_json::json!({ "id": "b", "work_item_id": item })),
            ],
        );
        upgrade(&mut rows, 20261203000001);
        // Then into the item's document, as everything since.
        let docs = &rows[scope::DOCS];
        assert_eq!(docs.len(), 1);
        let lists = docs[0].1["value"]["checklists"].as_array().unwrap();
        assert_eq!(lists.len(), 1);
        assert_eq!((lists[0]["id"].as_str(), lists[0]["title"].as_str()), (Some(item), Some("Checklist")));
        let ids: Vec<&str> =
            lists[0]["items"].as_array().unwrap().iter().filter_map(|sub| sub["id"].as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(docs[0].1["board_id"], board);

        // Snapshots from since are left alone.
        let mut since: Parsed = HashMap::new();
        upgrade(&mut since, 20261204000001);
        assert!(!since.contains_key("work_item_checklists"));
    }

    #[test]
    fn work_items_from_before_documents_get_their_bodies() {
        use serde_json::json;
        let (board, space) = ("00000000-0000-0000-0000-0000000000b0", "00000000-0000-0000-0000-0000000000c0");
        let (item, kept) = ("00000000-0000-4000-8000-000000000001", "00000000-0000-4000-8000-000000000002");
        let (list, first, second) = (
            "00000000-0000-4000-8000-0000000000a1",
            "00000000-0000-4000-8000-0000000000a2",
            "00000000-0000-4000-8000-0000000000a3",
        );
        let mut rows = Parsed::new();
        rows.insert(
            "work_items".into(),
            vec![
                row(json!({ "id": item, "board_id": board, "space_id": space, "number": 1, "title": "Title screen",
                             "description": "Pixel art", "position": -2, "trashed_at": null })),
                row(json!({ "id": kept, "board_id": board, "space_id": space, "number": 2, "title": "Level 1",
                             "description": "", "position": -1 })),
            ],
        );
        rows.insert(
            "work_item_checklists".into(),
            vec![row(json!({ "id": list, "board_id": board, "work_item_id": item, "title": "Art", "position": 1 }))],
        );
        rows.insert(
            "work_item_subitems".into(),
            vec![
                row(json!({ "id": second, "work_item_id": item, "checklist_id": list, "title": "Ink", "done": false,
                             "position": 2 })),
                row(json!({ "id": first, "work_item_id": item, "checklist_id": list, "title": "Sketch", "done": true,
                             "position": 1 })),
            ],
        );
        // One with its document already (a snapshot since) keeps it.
        rows.insert(
            scope::DOCS.into(),
            vec![row(json!({ "id": kept, "kind": "work-item", "value": { "title": "Level 1 (kept)" } }))],
        );
        upgrade(&mut rows, 20261209000001);
        assert!(!rows.contains_key("work_item_checklists") && !rows.contains_key("work_item_subitems"));
        assert_eq!(rows["work_items"].len(), 2, "the rows stay");
        let docs = &rows[scope::DOCS];
        assert_eq!(docs.len(), 2);
        assert_eq!(docs[0].1["value"]["title"], "Level 1 (kept)");
        let (key, made) = &docs[1];
        assert_eq!(key, &format!("[\"{item}\"]"));
        assert_eq!(
            (made["kind"].as_str(), made["space_id"].as_str(), made["position"].as_i64()),
            (Some("work-item"), Some(space), Some(-2))
        );
        assert_eq!(
            made["value"],
            json!({ "title": "Title screen", "description": "Pixel art", "checklists": [{ "id": list, "title": "Art", "items": [
                { "id": first, "title": "Sketch", "done": true },
                { "id": second, "title": "Ink", "done": false },
            ] }] })
        );
        use models::space_doc::Kind;
        assert_eq!(models::work_item::WORK_ITEM.parse(made["value"].clone()).unwrap(), made["value"], "ids kept");
    }

    #[test]
    fn study_rows_from_before_documents_become_decks_and_quizzes() {
        let (board, space) = ("00000000-0000-0000-0000-0000000000b0", "00000000-0000-0000-0000-0000000000c0");
        let deck = "00000000-0000-0000-0000-0000000000d0";
        let (first, second) = ("00000000-0000-0000-0000-000000000001", "00000000-0000-0000-0000-000000000002");
        let mut rows: Parsed = HashMap::new();
        rows.insert(
            "study_decks".into(),
            vec![row(serde_json::json!({
                "id": deck, "board_id": board, "space_id": space, "title": "Cells", "description": "",
                "created_at": "2026-11-01T00:00:00Z", "trashed_at": null,
            }))],
        );
        rows.insert(
            "study_cards".into(),
            vec![
                row(serde_json::json!({ "id": second, "deck_id": deck, "front": "b", "back": "2", "position": 2 })),
                row(serde_json::json!({ "id": first, "deck_id": deck, "front": "a", "back": "1", "position": 1 })),
            ],
        );
        rows.insert(
            "study_quizzes".into(),
            vec![row(serde_json::json!({ "id": "00000000-0000-0000-0000-0000000000e0", "deck_id": deck,
                                         "board_id": board, "title": "Quiz", "questions": [] }))],
        );
        upgrade(&mut rows, 20261205000001);
        assert!(!rows.contains_key("study_decks") && !rows.contains_key("study_cards"));
        let docs = &rows[scope::DOCS];
        assert_eq!(docs.len(), 2);
        let (key, deck_row) = &docs[0];
        assert_eq!(key, &format!("[\"{deck}\"]"));
        assert_eq!(deck_row["kind"], "deck");
        let cards = deck_row["value"]["cards"].as_array().unwrap();
        // In their order, with the ids the data move gave them.
        assert_eq!(cards[0]["front"], "a");
        assert_eq!(cards[0]["id"], crate::migrate::card_id(first.parse().unwrap()));
        assert_eq!(docs[1].1["kind"], "quiz");
        assert_eq!(docs[1].1["parent_id"], deck);
        assert_eq!(docs[1].1["space_id"], space);
    }

    #[test]
    fn diagrams_and_presentations_from_before_documents_become_documents() {
        let board = "00000000-0000-0000-0000-0000000000b0";
        let mut rows: Parsed = HashMap::new();
        rows.insert(
            "diagrams".into(),
            vec![row(serde_json::json!({
                "id": "00000000-0000-0000-0000-0000000000d1", "board_id": board, "space_id": board, "title": "Flow",
                "doc": { "shapes": [], "edges": [] }, "updated_by": board,
            }))],
        );
        rows.insert(
            "presentations".into(),
            vec![row(serde_json::json!({
                "id": "00000000-0000-0000-0000-0000000000d2", "board_id": board, "space_id": board, "title": "Talk",
                "doc": { "theme": "night", "slides": [] },
            }))],
        );
        upgrade(&mut rows, 20261206000001);
        assert!(!rows.contains_key("diagrams") && !rows.contains_key("presentations"));
        let docs = &rows[scope::DOCS];
        assert_eq!((docs[0].1["kind"].as_str(), docs[0].1["value"]["title"].as_str()), (Some("diagram"), Some("Flow")));
        assert_eq!(docs[0].1["updated_by"], board);
        assert_eq!((docs[1].1["kind"].as_str(), docs[1].1["value"]["theme"].as_str()), (Some("slides"), Some("night")));
        // And they read as their kinds have them.
        use models::space_doc::Kind;
        models::diagram::DIAGRAM.parse(docs[0].1["value"].clone()).unwrap();
        models::slides::PRESENTATION.parse(docs[1].1["value"].clone()).unwrap();
    }

    #[test]
    fn latex_from_before_documents_becomes_a_document_and_its_uploads() {
        use serde_json::json;
        let doc = "00000000-0000-4000-8000-0000000000d1";
        let mut rows = Parsed::new();
        rows.insert(
            "latex_docs".into(),
            vec![row(json!({ "id": doc, "board_id": "b", "space_id": "s", "title": "Thesis", "main_file": "gone.tex",
                             "position": 2, "created_by": "u", "created_at": "t", "updated_at": "t" }))],
        );
        rows.insert(
            "latex_files".into(),
            vec![
                row(json!({ "id": "f1", "doc_id": doc, "path": "main.tex", "body": "\\begin", "object_key": null })),
                row(json!({ "id": "f2", "doc_id": doc, "path": "fig.png", "body": null, "object_key": "k", "data_size": 9 })),
            ],
        );
        into_documents(&mut rows);
        assert!(!rows.contains_key("latex_docs") && !rows.contains_key("latex_files"));
        let docs = &rows[scope::DOCS];
        assert_eq!(docs.len(), 1);
        let made = &docs[0].1;
        assert_eq!((made["kind"].as_str(), made["position"].as_i64()), (Some("latex"), Some(2)));
        assert_eq!(made["value"]["main"], "main.tex", "the first .tex, as the main file was gone");
        assert_eq!(made["value"]["files"][0]["id"], "f1");
        let uploads = &rows["latex_uploads"];
        assert_eq!((uploads.len(), uploads[0].1["object_key"].as_str()), (1, Some("k")));
    }

    #[test]
    fn pages_from_before_documents_become_documents_but_not_limited_ones() {
        let (board, space) = ("00000000-0000-0000-0000-0000000000b0", "00000000-0000-0000-0000-0000000000c0");
        let (top, under, mine) = (
            "00000000-0000-0000-0000-0000000000a1",
            "00000000-0000-0000-0000-0000000000a2",
            "00000000-0000-0000-0000-0000000000a3",
        );
        let mut rows: Parsed = HashMap::new();
        rows.insert(
            "board_pages".into(),
            vec![
                row(serde_json::json!({
                    "id": top, "board_id": board, "space_id": space, "parent_id": null, "title": "Plan",
                    "body": "# Plan", "emoji": "🧪", "is_template": true, "position": 3, "limit_level": null,
                })),
                row(serde_json::json!({
                    "id": under, "board_id": board, "space_id": space, "parent_id": top, "title": "Details",
                    "body": "", "emoji": null, "is_template": false, "position": 0, "limit_level": null,
                })),
                row(serde_json::json!({
                    "id": mine, "board_id": board, "space_id": space, "parent_id": null, "title": "Diary",
                    "body": "", "position": 4, "limit_level": "private", "private_to": board,
                })),
            ],
        );
        rows.insert("page_members".into(), vec![row(serde_json::json!({ "page_id": mine, "user_id": board }))]);
        upgrade(&mut rows, 20261208000001);
        assert!(!rows.contains_key("board_pages") && !rows.contains_key("page_members"));
        let docs = &rows[scope::DOCS];
        assert_eq!(docs.len(), 2, "the limited page is left out");
        let (key, plan) = &docs[0];
        assert_eq!(key, &format!("[\"{top}\"]"));
        assert_eq!(
            (plan["kind"].as_str(), plan["position"].as_i64(), plan["space_id"].as_str()),
            (Some("page"), Some(3), Some(space))
        );
        assert_eq!(
            plan["value"],
            serde_json::json!({ "title": "Plan", "emoji": "🧪", "template": true, "body": "# Plan" })
        );
        assert_eq!(docs[1].1["parent_id"], top);
        use models::space_doc::Kind;
        models::page::PAGE.parse(plan["value"].clone()).unwrap();
        models::page::PAGE.parse(docs[1].1["value"].clone()).unwrap();
    }
}
