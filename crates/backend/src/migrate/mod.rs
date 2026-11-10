//! Data moves done in Rust, for what SQL can't write (Loro documents:
//! docs/plans/document-store.md). `ant-worker migrate` runs them, by hand,
//! after a backup, each in its own transaction, logged in
//! `data_migrations`. The app only warns at startup while one is waiting
//! (`warn_pending`).
//!
//! Each reads tables an SQL migration has left in place for it, and is
//! waiting while those hold something it hasn't moved (`needed`): never,
//! on a new database. It skips what it has moved already, so it's safe to
//! run again, and checks what it wrote before committing. The migration
//! that drops its tables removes it from `ALL`.

use anyhow::Context;
use sqlx::{PgPool, Postgres, Transaction};

use crate::Pools;

mod drawings;
mod pages;
mod study;
mod work_items;

pub use study::card_id;

/// A data move, by the version of the SQL migration that made room for it.
pub struct DataMigration {
    pub version: i64,
    pub description: &'static str,
}

/// Every data move, oldest first.
pub const ALL: &[DataMigration] = &[
    DataMigration { version: 20261206000001, description: "study decks and quizzes to documents" },
    DataMigration { version: 20261207000001, description: "diagrams and presentations to documents" },
    DataMigration { version: 20261209000001, description: "pages and LaTeX documents to documents" },
    DataMigration { version: 20261210000001, description: "work items' bodies to documents" },
];

/// Whether a move has anything to do.
async fn needed(migration: &DataMigration, db: &mut sqlx::PgConnection) -> sqlx::Result<bool> {
    match migration.version {
        20261206000001 => study::needed(db).await,
        20261207000001 => drawings::needed(db).await,
        20261209000001 => pages::needed(db).await,
        20261210000001 => work_items::needed(db).await,
        _ => Ok(false),
    }
}

/// What a move did, in a line, for the log.
async fn apply(migration: &DataMigration, tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<String> {
    match migration.version {
        20261206000001 => study::run(tx).await,
        20261207000001 => drawings::run(tx).await,
        20261209000001 => pages::run(tx).await,
        20261210000001 => work_items::run(tx).await,
        version => anyhow::bail!("no data migration {version}"),
    }
}

/// Postgres's advisory lock key for running them, so two at once wait.
const LOCK: i64 = 0x5348_4d49_4752_4154;

/// The data moves waiting to run, oldest first.
pub async fn pending(db: &PgPool) -> sqlx::Result<Vec<&'static DataMigration>> {
    let mut conn = db.acquire().await?;
    let mut waiting = Vec::new();
    for migration in ALL {
        if needed(migration, &mut conn).await? {
            waiting.push(migration);
        }
    }
    Ok(waiting)
}

/// Applies the SQL migrations, then every data move that's waiting.
pub async fn run(pools: &Pools) -> anyhow::Result<()> {
    sqlx::migrate!("../../migrations").run(&pools.direct).await?;
    tracing::info!("migrations applied");
    for migration in ALL {
        let mut tx = pools.direct.begin().await?;
        sqlx::query!("SELECT pg_advisory_xact_lock($1)", LOCK).execute(&mut *tx).await?;
        if !needed(migration, &mut tx).await? {
            continue;
        }
        tracing::info!(version = migration.version, "running data migration: {}", migration.description);
        let report = apply(migration, &mut tx)
            .await
            .with_context(|| format!("data migration {} ({})", migration.version, migration.description))?;
        sqlx::query!(
            "INSERT INTO data_migrations (version, description) VALUES ($1, $2)
             ON CONFLICT (version) DO UPDATE SET ran_at = now()",
            migration.version,
            migration.description,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        tracing::info!(version = migration.version, "done: {report}");
    }
    Ok(())
}

/// Logs the data moves still to run, at startup: until they have, what
/// they move isn't in the app.
pub async fn warn_pending(db: &PgPool) {
    match pending(db).await {
        Ok(waiting) if waiting.is_empty() => {}
        Ok(waiting) => {
            for migration in waiting {
                tracing::error!(
                    version = migration.version,
                    "data migration waiting ({}): back up, then run `ant-worker migrate`",
                    migration.description,
                );
            }
        }
        Err(err) => tracing::error!("couldn't list the data migrations: {err}"),
    }
}
