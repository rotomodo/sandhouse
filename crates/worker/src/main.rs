//! `ant-worker`: runs the background jobs (`backend::jobs`: embeddings,
//! meeting reminders, the new space menu's clusters, emails about unopened
//! notices,
//! pruning) and nothing
//! else. Several can run side by side: they all embed, from the queue, and
//! one at a time runs the rest. `EMBED_SESSIONS` copies of the model each
//! embed at once (each a few hundred MB, with `EMBED_THREADS` threads).
//!
//! The app runs them too unless it's started with `JOBS=off`; either way
//! only one process at a time does, so this is safe next to apps that
//! still take part. In production, running the app with `JOBS=off` next to
//! one of these keeps the embedding model's batches off the instances that
//! answer requests.
//!
//! Needs `DATABASE_URL` (and `DATABASE_DIRECT_URL` when that's PgBouncer:
//! the jobs' lock needs postgres itself; see `backend::Pools`), and
//! `EMBED_MODEL_DIR` for the embeddings (without
//! it, everything but those). The emails about unopened notices need the
//! app's email settings (`SMTP_*`) and `PUBLIC_URL` too; without them, they're skipped. It doesn't apply migrations: the app does,
//! and until it has, the jobs log errors and retry.
//!
//! `ant-worker migrate` instead applies the migrations, then the data moves
//! done in Rust (`backend::migrate`) that haven't run, and exits. Back up
//! first. `DATA_MIGRATIONS=auto` (dev) runs them before the jobs too.
//!
//! `ant-worker seed [dir]` fills a dev database with example data
//! (`backend::seed`, from `dir`: `DEV_SEED`, or else build/dev/seed), and
//! exits. With `DEV_SEED` set, the worker seeds before the jobs too (after
//! the data moves), and carries on if that fails.

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "ant=debug,info,loro_internal=warn".into()),
        )
        .init();

    // One thread is plenty: the jobs mostly wait on postgres, and the model
    // runs on tokio's blocking threads.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        let pools = backend::connect()?;
        let dev_seed = std::env::var("DEV_SEED").ok().filter(|dir| !dir.trim().is_empty());
        match std::env::args().nth(1).as_deref() {
            Some("migrate") => return backend::migrate::run(&pools).await,
            Some("seed") => {
                let dir = std::env::args().nth(2).or(dev_seed).unwrap_or_else(|| "build/dev/seed".to_owned());
                println!("{}", backend::seed::run(&pools.direct, dir.as_ref()).await?);
                return Ok(());
            }
            _ => {}
        }
        if std::env::var("DATA_MIGRATIONS").is_ok_and(|value| value == "auto") {
            backend::migrate::run(&pools).await?;
        }
        if let Some(dir) = dev_seed {
            backend::seed::run_logged(&pools.direct, dir.as_ref()).await;
        }
        let embedder = backend::embed::Embedder::from_env().await;
        backend::jobs::run(pools, embedder).await;
        Ok(())
    })
}
