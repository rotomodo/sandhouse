//! The dev seed (build/dev/seed/): example data for a dev database. The dev
//! worker runs it on every start (`DEV_SEED`), and `ant-worker seed <dir>`
//! by hand. Never in production.
//!
//! Three parts, in one transaction:
//!
//! - `seed.sql`: rows (users, boards, spaces, work items, ...).
//! - `files/`: documents (`models::space_doc`), as their kind writes them
//!   out (`Kind::render`), at `files/<board>/<space kind>/<id>.<ext>`, in
//!   the board's first space of that kind (as seed.sql's `space_of` picks
//!   it). Beside a file, a folder named after its id holds what's under it
//!   (pages under a page, a deck's quizzes); a folder of the space
//!   (`models::folder`) is a `<id>.folder` file holding its name, with
//!   what's in it beside it the same way. `<id>.1.<ext>`, `<id>.2.<ext>`,
//!   ... are its earlier versions, each saved as a version of its own
//!   before `<id>.<ext>`. What's in a `.trash` folder is made, then put in
//!   the trash. Files are made in name order, which sets their order in
//!   the space, all by the space's creator.
//! - `after.sql`: rows that point into the documents (study progress, quiz
//!   scores, wikis' home pages).
//!
//! Each part skips what's there, so it runs again without changing
//! anything: a document that exists is left as it is.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail, ensure};
use models::{
    space::SpaceKind,
    space_doc::{self, Kind},
};
use serde_json::Value;
use sqlx::{PgPool, Postgres, Row, Transaction, types::Uuid};

use crate::db::space_docs::{self, Place};

/// `run`, logged, for the dev worker: it carries on without the seed if
/// that fails (a seed fallen behind the schema), as the app would.
pub async fn run_logged(db: &PgPool, dir: &Path) {
    match run(db, dir).await {
        Ok(report) => tracing::info!("{report}"),
        Err(err) => tracing::error!("the dev seed failed, so it's left out: {err:#}"),
    }
}

/// Seeds the database from `dir` (see the module docs); what it did, in a
/// line.
pub async fn run(db: &PgPool, dir: &Path) -> anyhow::Result<String> {
    let read = |name: &str| {
        let path = dir.join(name);
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
    };
    let (seed, after) = (read("seed.sql")?, read("after.sql")?);
    let mut tx = db.begin().await?;
    // Work items' rows come before their documents.
    sqlx::query("SET CONSTRAINTS ALL DEFERRED").execute(&mut *tx).await?;
    sqlx::raw_sql(&seed).execute(&mut *tx).await.context("seed.sql")?;
    let mut made = Made::default();
    for board in folders(&dir.join("files"))? {
        let board_id = uuid_of(&board)?;
        for space in folders(&board)? {
            let name = file_name(&space);
            let kind =
                SpaceKind::from_slug(name).ok_or_else(|| anyhow!("{}: no kind of space {name}", space.display()))?;
            let row = sqlx::query(
                "SELECT s.id, COALESCE(s.created_by, b.owner_id) AS by FROM spaces s JOIN boards b ON b.id = s.board_id
                 WHERE s.board_id = $1 AND s.kind = $2::text::space_kind
                 ORDER BY s.trashed_at IS NOT NULL, s.position, s.created_at LIMIT 1",
            )
            .bind(board_id)
            .bind(name)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| anyhow!("{}: the board has no {name} space", space.display()))?;
            let place = Place { board: board_id, space: row.get("id"), parent: None };
            let mut files = Vec::new();
            walk(&space, None, false, &mut files)?;
            for file in &files {
                make(&mut tx, place, kind, file, row.get("by"), &mut made).await?;
            }
        }
    }
    sqlx::raw_sql(&after).execute(&mut *tx).await.context("after.sql")?;
    tx.commit().await?;
    Ok(format!(
        "seeded from {}: {} documents made ({} earlier versions, {} in the trash)",
        dir.display(),
        made.docs,
        made.versions,
        made.trashed
    ))
}

#[derive(Default)]
struct Made {
    docs: usize,
    versions: usize,
    trashed: usize,
}

/// A document's files.
struct File {
    id: Uuid,
    kind: &'static dyn Kind,
    parent: Option<Uuid>,
    trashed: bool,
    /// Its versions, oldest first: the last is how it is now.
    versions: Vec<PathBuf>,
}

/// The documents in `dir` and the folders in it, parents before what's
/// under them.
fn walk(dir: &Path, parent: Option<Uuid>, trashed: bool, out: &mut Vec<File>) -> anyhow::Result<()> {
    let mut docs: BTreeMap<Uuid, (&'static dyn Kind, BTreeMap<u32, PathBuf>)> = BTreeMap::new();
    let mut folders = Vec::new();
    for entry in entries(dir)? {
        if entry.is_dir() {
            folders.push(entry);
            continue;
        }
        let name = file_name(&entry);
        let bad = || anyhow!("{}: not <uuid>.<extension> or <uuid>.<n>.<extension>", entry.display());
        let (stem, extension) = name.rsplit_once('.').ok_or_else(bad)?;
        let kind = space_doc::kinds()
            .iter()
            .copied()
            .find(|kind| kind.extension() == extension)
            .ok_or_else(|| anyhow!("{}: no kind of document is .{extension}", entry.display()))?;
        let (id, n) = match stem.split_once('.') {
            Some((id, n)) => (id, n.parse::<u32>().ok().filter(|n| *n > 0).ok_or_else(bad)?),
            // After every numbered one.
            None => (stem, u32::MAX),
        };
        let id = Uuid::parse_str(id).map_err(|_| bad())?;
        let (had, versions) = docs.entry(id).or_insert((kind, BTreeMap::new()));
        ensure!(had.name() == kind.name(), "{}: another of its files is a {}", entry.display(), had.name());
        versions.insert(n, entry);
    }
    for (id, (kind, versions)) in docs {
        ensure!(
            versions.contains_key(&u32::MAX),
            "{}: earlier versions of {id}, but no {id}.{}",
            dir.display(),
            kind.extension()
        );
        out.push(File { id, kind, parent, trashed, versions: versions.into_values().collect() });
    }
    for folder in folders {
        if file_name(&folder) == ".trash" {
            walk(&folder, parent, true, out)?;
        } else {
            walk(&folder, Some(uuid_of(&folder)?), trashed, out)?;
        }
    }
    Ok(())
}

/// Makes `file`'s document in `space` (of kind `space_kind`) by `by`, unless
/// it's there.
async fn make(
    tx: &mut Transaction<'_, Postgres>,
    space: Place,
    space_kind: SpaceKind,
    file: &File,
    by: Uuid,
    made: &mut Made,
) -> anyhow::Result<()> {
    let at = &file.versions[file.versions.len() - 1];
    let exists = sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM space_docs WHERE id = $1)")
        .bind(file.id)
        .fetch_one(&mut **tx)
        .await?;
    if exists {
        return Ok(());
    }
    let kind = file.kind;
    ensure!(
        kind.spaces().contains(&space_kind),
        "{}: a {} isn't made in a {space_kind} space",
        at.display(),
        kind.name()
    );
    if let Some(parent) = file.parent {
        let row = sqlx::query("SELECT kind, space_id FROM space_docs WHERE id = $1")
            .bind(parent)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| anyhow!("{}: no document {parent} to be under", at.display()))?;
        let (parent_kind, parent_space): (String, Uuid) = (row.get("kind"), row.get("space_id"));
        let fits = kind.parent() == Some(parent_kind.as_str())
            || space_doc::kind(&parent_kind).is_some_and(|parent| space_doc::goes_under(kind, parent));
        ensure!(fits && parent_space == space.space, "{}: a {} can't be under {parent}", at.display(), kind.name());
    } else {
        ensure!(
            kind.parent().is_none(),
            "{}: a {} goes in a folder named after its {}",
            at.display(),
            kind.name(),
            kind.parent().unwrap_or_default()
        );
    }
    let place = Place { parent: file.parent, ..space };
    let mut versions = file.versions.iter();
    let first = versions.next().expect("a document has a file");
    space_docs::create(tx, place, file.id, kind, &value(kind, first)?, by).await?;
    for path in versions {
        let value = value(kind, path)?;
        let mut open = space_docs::open(tx, place.board, file.id).await?.context("the document just made is gone")?;
        space_doc::write(&open.doc, kind.shape(), &value).map_err(|err| anyhow!("{}: {err}", path.display()))?;
        space_docs::save_as(tx, &mut open, by, true).await?;
    }
    if file.trashed {
        sqlx::query("UPDATE space_docs SET trashed_at = now(), trashed_by = $2 WHERE id = $1")
            .bind(file.id)
            .bind(by)
            .execute(&mut **tx)
            .await?;
        made.trashed += 1;
    }
    made.docs += 1;
    made.versions += file.versions.len() - 1;
    Ok(())
}

/// A file's document, as `Kind::parse` gives it.
fn value(kind: &dyn Kind, path: &Path) -> anyhow::Result<Value> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut value = kind.unrender(&text).map_err(|err| anyhow!("{}: {err}", path.display()))?;
    space_doc::fill_ids(kind.shape(), &mut value);
    let value = kind.parse(value).map_err(|err| anyhow!("{}: {err}", path.display()))?;
    space_doc::check_value(kind.shape(), &value).map_err(|err| anyhow!("{}: {err}", path.display()))?;
    Ok(value)
}

/// What's in `dir`, by name.
fn entries(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut entries = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();
    Ok(entries)
}

/// The folders in `dir`, by name; nothing else may be there.
fn folders(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let entries = entries(dir)?;
    if let Some(file) = entries.iter().find(|entry| !entry.is_dir()) {
        bail!("{}: only folders go here", file.display());
    }
    Ok(entries)
}

fn file_name(path: &Path) -> &str {
    path.file_name().and_then(|name| name.to_str()).unwrap_or_default()
}

fn uuid_of(path: &Path) -> anyhow::Result<Uuid> {
    Uuid::parse_str(file_name(path)).map_err(|_| anyhow!("{}: not named after an id", path.display()))
}
