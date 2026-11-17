//! Board history: snapshots of what's in a board's spaces (pages, work
//! items, decks, diagrams, slides, LaTeX documents, apps), kept in the file
//! store, so the board's owner can bring it back to how it was, say after
//! someone they let in wrecked it. See docs/guides/board-history.md.
//!
//! - **Taking** (`take`, from the background job in `jobs`): every board
//!   whose spaces changed gets a snapshot at most every 15 minutes, and its
//!   first of the day is kept for good. A snapshot reads every row in one
//!   transaction (`scope::export`), and writes only the rows that changed
//!   since the one it builds on (`save`; `format`).
//! - **Restoring** (`restore`): what's there now is saved first, and the
//!   restore only goes ahead once that's recorded, so it can be undone by
//!   restoring that.
//! - **Pruning** (`db::history::prune`): recent snapshots go after two
//!   weeks, then packs nothing reads.

pub mod format;
pub mod restore;
pub mod scope;

use std::{
    collections::{BTreeMap, HashMap},
    sync::LazyLock,
};

use chrono::{DateTime, Utc};
use futures_util::{StreamExt, stream};
use sqlx::PgPool;
use uuid::Uuid;

use self::format::{Entry, Manifest, PackWriter, Row, Rows};
use crate::{
    db::{self, history::NewSnapshot},
    files::{FileStore, StoreError},
};
use models::history::SnapshotKind;

pub use restore::restore;

/// How long `recent` snapshots are kept.
pub const RECENT_DAYS: i64 = 14;

#[derive(Debug)]
pub enum HistoryError {
    Db(sqlx::Error),
    Store(StoreError),
    /// A snapshot that can't be read: missing, or not what it should be.
    Broken(String),
    /// No such snapshot of the board's, or one too old to see.
    NotFound,
}

impl std::fmt::Display for HistoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HistoryError::Db(err) => write!(f, "database: {err}"),
            HistoryError::Store(err) => write!(f, "file store: {err}"),
            HistoryError::Broken(why) => write!(f, "broken snapshot: {why}"),
            HistoryError::NotFound => write!(f, "no such snapshot"),
        }
    }
}

impl From<sqlx::Error> for HistoryError {
    fn from(err: sqlx::Error) -> Self {
        HistoryError::Db(err)
    }
}

impl From<StoreError> for HistoryError {
    fn from(err: StoreError) -> Self {
        HistoryError::Store(err)
    }
}

impl From<std::io::Error> for HistoryError {
    fn from(err: std::io::Error) -> Self {
        HistoryError::Broken(err.to_string())
    }
}

/// Runs `work` (packing or unpacking rows: zstd, JSON, hashes, up to
/// `format::MAX_UNPACKED` of them) on the blocking pool, so it doesn't hold
/// up the async runtime's threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, HistoryError> {
    let done = tokio::task::spawn_blocking(work).await.map_err(|err| {
        tracing::error!("a board history task failed: {err}");
        std::io::Error::other("a board history task failed")
    })?;
    Ok(done?)
}

/// The schema the code is written for: its latest migration's version. A
/// snapshot keeps the one it was taken under (`restore::upgrade`).
pub fn schema_version() -> i64 {
    static VERSION: LazyLock<i64> =
        LazyLock::new(|| sqlx::migrate!("../../migrations").iter().map(|m| m.version).max().unwrap_or(0));
    *VERSION
}

/// Takes a snapshot of `board`'s spaces, for the background job. `None` if
/// nothing changed since the last after all.
pub async fn take(
    files: &FileStore,
    db: &PgPool,
    board: Uuid,
    kind: SnapshotKind,
) -> Result<Option<Uuid>, HistoryError> {
    // A snapshot taken while data waits to move (`crate::migrate`) would
    // keep it in neither place; the board stays due, for later.
    if !crate::migrate::pending(db).await?.is_empty() {
        return Ok(None);
    }
    db::history::start(db, board).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY").execute(&mut *tx).await?;
    let shapes = scope::shapes(&mut tx).await?;
    let rows = scope::export(&mut tx, &shapes, board).await?;
    tx.commit().await?;
    save(files, db, board, &rows, Saving { kind, by: None, restored_to: None }).await
}

/// What a snapshot is, besides its rows.
pub struct Saving {
    pub kind: SnapshotKind,
    /// For a `BeforeRestore`: who's restoring, to which snapshot (taken
    /// when).
    pub by: Option<Uuid>,
    pub restored_to: Option<(Uuid, DateTime<Utc>)>,
}

/// Where a row of a new snapshot is.
enum Place {
    New(u64, u32),
    Kept(String, u64, u32),
}

/// Keeps `rows` as a snapshot of `board`: the rows that changed since the
/// one it builds on (the latest, or for one kept for good the latest kept
/// for good, so those never read packs that go) in a new pack, then the
/// manifest, then the record of it. Returns its id; `None` for a `Recent`
/// one with nothing new, which isn't kept.
pub async fn save(
    files: &FileStore,
    db: &PgPool,
    board: Uuid,
    rows: &Rows,
    saving: Saving,
) -> Result<Option<Uuid>, HistoryError> {
    let base = match db::history::base(db, board, saving.kind.kept_for_good()).await? {
        Some(key) => match load_manifest(files, &key).await {
            Ok(manifest) => Some(manifest),
            // Start afresh rather than not at all.
            Err(err) => {
                tracing::warn!(board = %board, "reading the last snapshot to build on: {err}");
                None
            }
        },
        None => None,
    };
    let mut earlier: HashMap<(&str, &str), (&str, &str, u64, u32)> = HashMap::new();
    if let Some(base) = &base {
        for (table, entries) in &base.tables {
            for Entry(key, hash, pack, offset, len) in entries {
                if let Some(pack) = base.packs.get(*pack as usize) {
                    earlier.insert((table, key), (hash, pack, *offset, *len));
                }
            }
        }
    }

    let mut pack = PackWriter::default();
    let mut placed: Vec<(&str, &Row, String, Place)> = Vec::new();
    for (table, table_rows) in rows {
        for row in table_rows {
            let hash = format::hash(&row.json);
            let place = match earlier.get(&(table.as_str(), row.key.as_str())) {
                Some((was, pack_key, offset, len)) if *was == hash => {
                    Place::Kept((*pack_key).to_owned(), *offset, *len)
                }
                _ => {
                    let (offset, len) = pack.add(&row.json);
                    Place::New(offset, len)
                }
            };
            placed.push((table, row, hash, place));
        }
    }
    let row_count = placed.len();
    if saving.kind == SnapshotKind::Recent
        && pack.is_empty()
        && base.as_ref().is_some_and(|base| base.tables.values().map(Vec::len).sum::<usize>() == row_count)
    {
        db::history::unchanged(db, board).await?;
        return Ok(None);
    }

    // The new pack first (index 0), then the earlier ones still read.
    let new_pack = (!pack.is_empty()).then(|| format!("boards/{board}/snapshots/packs/{}", Uuid::new_v4()));
    let mut packs: Vec<String> = new_pack.iter().cloned().collect();
    let mut pack_index: HashMap<String, u32> = HashMap::new();
    let mut tables: BTreeMap<String, Vec<Entry>> = rows.keys().map(|table| (table.clone(), Vec::new())).collect();
    for (table, row, hash, place) in placed {
        let entry = match place {
            Place::New(offset, len) => Entry(row.key.clone(), hash, 0, offset, len),
            Place::Kept(pack_key, offset, len) => {
                let index = *pack_index.entry(pack_key.clone()).or_insert_with(|| {
                    packs.push(pack_key);
                    (packs.len() - 1) as u32
                });
                Entry(row.key.clone(), hash, index, offset, len)
            }
        };
        tables.entry(table.to_owned()).or_default().push(entry);
    }
    let taken_at = Utc::now();
    let objects = scope::objects(rows);
    let manifest = Manifest {
        format: format::FORMAT,
        board,
        taken_at,
        schema_version: schema_version(),
        packs: packs.clone(),
        tables,
        objects: objects.clone(),
    };

    let mut written = Vec::new();
    let pack_bytes = match &new_pack {
        Some(key) => {
            let bytes = blocking(move || pack.finish()).await?;
            let size = bytes.len() as i64;
            files.put(key, "application/zstd", bytes).await?;
            written.push(key.clone());
            Some((key.as_str(), size))
        }
        None => None,
    };
    let manifest_key = format!("boards/{board}/snapshots/manifests/{}", Uuid::new_v4());
    let recorded = async {
        let bytes = blocking(move || format::encode_manifest(&manifest)).await?;
        files.put(&manifest_key, "application/zstd", bytes).await?;
        written.push(manifest_key.clone());
        let new = NewSnapshot {
            board,
            kind: saving.kind,
            taken_at,
            manifest_key: &manifest_key,
            row_count: row_count as i32,
            new_pack: pack_bytes,
            packs: &packs,
            objects: &objects,
            schema_version: schema_version(),
            by: saving.by,
            restored_to: saving.restored_to,
        };
        Ok::<_, HistoryError>(db::history::record(db, &new).await?)
    }
    .await;
    match recorded {
        Ok(id) => Ok(Some(id)),
        Err(err) => {
            for key in &written {
                files.discard(key).await;
            }
            Err(err)
        }
    }
}

/// A snapshot's manifest.
pub async fn load_manifest(files: &FileStore, key: &str) -> Result<Manifest, HistoryError> {
    let bytes = files.get(key).await?.ok_or_else(|| HistoryError::Broken(format!("{key} is missing")))?;
    blocking(move || format::decode_manifest(&bytes)).await
}

/// A snapshot's rows, read out of its packs (a few at a time).
pub async fn load(files: &FileStore, manifest: &Manifest) -> Result<Rows, HistoryError> {
    let packs: Vec<Vec<u8>> = stream::iter(&manifest.packs)
        .map(|key| async move {
            let bytes = files.get(key).await?.ok_or_else(|| HistoryError::Broken(format!("{key} is missing")))?;
            Ok::<_, HistoryError>(blocking(move || format::decompress(&bytes)).await?)
        })
        .buffered(8)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<_, _>>()?;
    // Each row's text checked against its hash: as much work as unpacking.
    let tables = manifest.tables.clone();
    blocking(move || {
        let mut rows = Rows::new();
        for (table, entries) in tables {
            let mut table_rows = Vec::with_capacity(entries.len());
            for entry in &entries {
                let pack =
                    packs.get(entry.2 as usize).ok_or_else(|| std::io::Error::other("a row's pack isn't listed"))?;
                table_rows.push(Row { key: entry.key().to_owned(), json: format::read_row(pack, entry)?.to_owned() });
            }
            rows.insert(table, table_rows);
        }
        Ok(rows)
    })
    .await
}
