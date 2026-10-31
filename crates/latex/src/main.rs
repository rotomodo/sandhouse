//! `ant-latex`: the LaTeX service. Compiles a LaTeX space's documents to
//! PDF with Tectonic, for the app (which checks who may read a document
//! first). Its own binary and container, because people write the TeX it
//! runs; see docs/guides/latex.md.
//!
//! - `POST /compile`: a `models::latex::CompileRequest` as JSON; answers a
//!   `CompileResult` (the PDF, diagnostics, the log). A document that
//!   doesn't compile is still a 200, with its errors.
//! - `GET /health`: for the container's healthcheck.
//!
//! `ant-latex compile request.json` compiles one request without the
//! server and prints the `CompileResult`, for trying things out (and for
//! the tests that run Tectonic, `tests/sandbox.rs`).
//!
//! Each compile runs Tectonic as a separate process in a sandbox (`sandbox`;
//! `ant-latex sandbox …` is that helper). At startup the service checks the
//! sandbox works and compiles a small document, so a broken setup fails
//! there and not on someone's paper.
//!
//! Environment:
//! - `LATEX_ADDR` (default `0.0.0.0:8091`): for the app only, on the
//!   servers' private network.
//! - `LATEX_JOBS` (2): compiles at a time; the rest wait their turn.
//! - `LATEX_TECTONIC` (`/usr/local/bin/tectonic`), `LATEX_BUNDLE`
//!   (`/opt/tex/bundle`), `LATEX_CACHE` (`/var/cache/ant-latex`),
//!   `LATEX_WORK` (a folder in the system's temp folder).
//! - `LATEX_TIMEOUT` (60 seconds), `LATEX_MEMORY_MB` (2048),
//!   `LATEX_FILE_MB` (128): per compile.
//! - `LATEX_SANDBOX_READ`: more paths, `:`-separated, Tectonic may read
//!   (should it need something this doesn't know of).

mod compile;
mod log;
mod project;
mod sandbox;

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, bail};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use models::latex::{CompileRequest, MAX_PROJECT_BYTES};
use tokio::sync::Semaphore;

use crate::{compile::Config, sandbox::Limits};

struct Service {
    config: Config,
    /// One permit per compile running.
    jobs: Semaphore,
}

fn main() -> anyhow::Result<()> {
    let mut args = env::args_os().skip(1);
    let mode = args.next();
    if mode.as_deref() == Some("sandbox".as_ref()) {
        let rest: Vec<OsString> = args.collect();
        if rest.first().is_some_and(|arg| arg == "--check") {
            sandbox::check();
        }
        sandbox::main(rest);
    }
    if mode.as_deref() == Some("compile".as_ref()) {
        let path = args.next().context("usage: ant-latex compile request.json")?;
        return compile_once(Path::new(&path));
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "ant_latex=debug,info".into()),
        )
        .init();

    let addr = env::var("LATEX_ADDR").unwrap_or_else(|_| "0.0.0.0:8091".into());
    let jobs = number("LATEX_JOBS", 2)?;
    let config = config()?;

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(async move {
        check_sandbox(&config.helper).await?;
        let started = std::time::Instant::now();
        compile::warm_up(&config).await.context("warming up (is the bundle unpacked, and Tectonic there?)")?;
        tracing::info!(took = ?started.elapsed(), "Tectonic works");

        let service = Arc::new(Service { config, jobs: Semaphore::new(jobs as usize) });
        let app = Router::new()
            .route("/compile", post(compile))
            .route("/health", get(|| async { "ok" }))
            // The files as JSON: base64 adds a third, and escaping a TeX
            // file's backslashes up to as much again.
            .layer(DefaultBodyLimit::max(2 * MAX_PROJECT_BYTES + 1024 * 1024))
            .with_state(service);
        let listener = tokio::net::TcpListener::bind(&addr).await?;
        tracing::info!(%addr, jobs, "LaTeX service listening");
        axum::serve(listener, app).await?;
        Ok(())
    })
}

async fn compile(State(service): State<Arc<Service>>, Json(request): Json<CompileRequest>) -> Response {
    let Ok(_permit) = service.jobs.acquire().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    match compile::compile(&service.config, &request).await {
        Ok(result) => {
            tracing::info!(
                status = ?result.status,
                files = request.files.len(),
                diagnostics = result.diagnostics.len(),
                took_ms = result.took_ms,
                "compiled"
            );
            Json(result).into_response()
        }
        Err(err) => {
            tracing::error!(err = format!("{err:#}"), "couldn't compile");
            (StatusCode::INTERNAL_SERVER_ERROR, "couldn't compile the document").into_response()
        }
    }
}

/// `ant-latex compile request.json`: one compile, its result on stdout.
fn compile_once(path: &Path) -> anyhow::Result<()> {
    let request: CompileRequest = serde_json::from_slice(&std::fs::read(path)?).context("reading the request")?;
    let config = config()?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let result = runtime.block_on(async {
        // Makes the LaTeX format if the cache hasn't got it yet.
        compile::warm_up(&config).await?;
        compile::compile(&config, &request).await
    })?;
    println!("{}", serde_json::to_string(&result)?);
    Ok(())
}

fn config() -> anyhow::Result<Config> {
    if !cfg!(target_os = "linux") {
        bail!("the LaTeX service only runs on Linux: its sandbox is Landlock");
    }
    let path = |name: &str, default: PathBuf| env::var_os(name).map(PathBuf::from).unwrap_or(default);
    let tectonic = absolute(&path("LATEX_TECTONIC", "/usr/local/bin/tectonic".into()), "LATEX_TECTONIC")?;
    let bundle = absolute(&path("LATEX_BUNDLE", "/opt/tex/bundle".into()), "LATEX_BUNDLE")?;
    if !bundle.join("SHA256SUM").is_file() {
        bail!("{} isn't an unpacked TeX bundle (no SHA256SUM); see docs/guides/latex.md", bundle.display());
    }
    let cache = path("LATEX_CACHE", "/var/cache/ant-latex".into());
    let work = path("LATEX_WORK", env::temp_dir().join("ant-latex"));
    for dir in [&cache, &work] {
        std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    }
    let extra_read = env::var_os("LATEX_SANDBOX_READ")
        .map(|paths| env::split_paths(&paths).filter(|p| !p.as_os_str().is_empty()).collect())
        .unwrap_or_default();
    Ok(Config {
        tectonic,
        bundle,
        cache: cache.canonicalize()?,
        work: work.canonicalize()?,
        timeout: Duration::from_secs(number("LATEX_TIMEOUT", 60)?),
        limits: Limits {
            // The same as the wall clock's, as a backstop should the
            // service's timer not get to it.
            cpu_secs: number("LATEX_TIMEOUT", 60)?,
            memory_mb: number("LATEX_MEMORY_MB", 2048)?,
            file_mb: number("LATEX_FILE_MB", 128)?,
        },
        extra_read,
        helper: env::current_exe().context("finding this binary")?,
    })
}

fn absolute(path: &Path, name: &str) -> anyhow::Result<PathBuf> {
    path.canonicalize().with_context(|| format!("{name}: {} not found", path.display()))
}

fn number(name: &str, default: u64) -> anyhow::Result<u64> {
    match env::var(name) {
        Ok(value) => {
            value.parse().ok().filter(|&n| n > 0).with_context(|| format!("{name} should be a positive number"))
        }
        Err(_) => Ok(default),
    }
}

/// Runs `ant-latex sandbox --check` and logs how much of the sandbox this
/// kernel enforces; fails if it can't enforce the filesystem rules.
async fn check_sandbox(helper: &Path) -> anyhow::Result<()> {
    let output = tokio::process::Command::new(helper).args(["sandbox", "--check"]).output().await?;
    let said = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() {
        bail!("the sandbox doesn't work here: {said}");
    }
    if said == "fully enforced" {
        tracing::info!("sandbox: {said}");
    } else {
        tracing::warn!("sandbox: {said}");
    }
    Ok(())
}
