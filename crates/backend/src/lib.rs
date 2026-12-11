//! Server-only code: never compiled into a client, and never dependent on
//! the UI. `api`'s server functions call into it; the app (src/main.rs)
//! starts it with `state` and mounts `router`, and `worker` runs only its
//! background jobs (`jobs`).
pub mod alerts;
pub mod actions;
pub mod auth;
pub mod blog;
pub mod bus;
pub mod carets;
pub mod citations;
pub mod db;
pub mod discovery;
pub mod doc_stream;
pub mod embed;
pub mod equations;
pub mod error;
pub mod features;
pub mod files;
pub mod gateway;
pub mod history;
pub mod images;
pub mod inbox_emails;
pub mod invites;
pub mod jobs;
pub mod latex;
pub mod link_icons;
pub mod locks;
pub mod mail;
pub mod mcp;
pub mod migrate;
pub mod oauth;
pub mod pdf;
pub mod presence;
pub mod presenting;
pub mod push;
pub mod routes;
pub mod seed;
#[cfg(feature = "dioxus")]
mod server_fns;
pub mod service;
pub mod signup_source;
pub mod space_order;
pub mod state;
pub mod voice;
pub mod webhooks;

use std::{env, sync::Arc, time::Duration};

use axum::{Extension, Router};
use axum_extra::extract::cookie::Key;
use sha2::{Digest, Sha512};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tower_http::trace::TraceLayer;

use crate::{
    auth::{admin_domain::AdminDomain, apple::Apple, google::Google, signup_alerts::SignupAlerts},
    bus::Bus,
    embed::Embedder,
    link_icons::IconClient,
    mail::Mailer,
    state::{AppState, Site},
};

/// A process's connections to postgres. Lazy: the server comes up even if
/// postgres is still starting, and /api/health reports the connection state
/// instead of the process dying.
#[derive(Clone)]
pub struct Pools {
    /// Every query: `DATABASE_URL`, which in production is PgBouncer
    /// (PlanetScale's, port 6432), so a transaction may run on a different
    /// server connection than the one before it. `DB_MAX_CONNECTIONS` at
    /// once (default 10).
    pub db: PgPool,
    /// What needs one server connection for as long as it lasts: the
    /// change listener (`bus`), the background jobs' lock (`jobs`), and
    /// migrations (which hold a lock while they run). `DATABASE_DIRECT_URL`,
    /// postgres itself (port 5432); without it, the same pool as `db`.
    pub direct: PgPool,
}

/// Opens the pools (`Pools`).
pub fn connect() -> anyhow::Result<Pools> {
    let database_url = env::var("DATABASE_URL").unwrap_or_else(|_| "postgres://ant:ant@localhost:5432/ant".to_string());
    let db = PgPoolOptions::new()
        .max_connections(env_number("DB_MAX_CONNECTIONS", 10))
        .acquire_timeout(Duration::from_secs(env_number("DB_ACQUIRE_TIMEOUT", 5).into()))
        // Hands idle connections back soon, so the other processes sharing
        // postgres's `max_connections` can have them.
        .idle_timeout(Duration::from_secs(env_number("DB_IDLE_TIMEOUT", 60).into()))
        .connect_lazy(&database_url)?;
    // Empty counts as unset, as compose passes a variable missing from .env.
    let direct = match env::var("DATABASE_DIRECT_URL").ok().filter(|url| !url.trim().is_empty()) {
        // The listener holds one for good and migrations borrow one at
        // startup; the jobs' lock takes its own out of the pool.
        Some(url) => PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(10))
            .idle_timeout(Duration::from_secs(60))
            .connect_lazy(url.trim())?,
        None => db.clone(),
    };
    Ok(Pools { db, direct })
}

/// A positive number from the environment, or `default` when it's unset or
/// isn't one.
fn env_number(name: &str, default: u32) -> u32 {
    env::var(name).ok().and_then(|n| n.trim().parse().ok()).filter(|&n| n > 0).unwrap_or(default)
}

/// Connects to postgres, applies migrations and assembles the app state,
/// and takes part in running the background jobs (unless `JOBS=off`).
pub async fn state(site: Site) -> anyhow::Result<AppState> {
    let Pools { db, direct } = connect()?;

    // Same SQL in every environment: extensions and schema live in the repo's
    // migrations/. Safe from several instances at once: sqlx takes a lock,
    // which is why it runs on the direct connection.
    sqlx::migrate!("../../migrations").run(&direct).await?;
    tracing::info!("migrations applied");
    // Those in Rust run by hand (`ant-worker migrate`), after a backup.
    migrate::warn_pending(&db).await;

    let public_url = public_url();

    auth::password::warm_up();

    // Searches embed their query here, so the app loads the model even when
    // `worker` does the background embedding.
    let embedder = Embedder::from_env().await;
    if jobs::enabled() {
        jobs::spawn(Pools { db: db.clone(), direct: direct.clone() }, embedder.clone());
    }

    let files = Arc::new(files::FileStore::from_env(db.clone())?);
    if files.is_r2() {
        files.watch_waiting();
    } else {
        tracing::warn!("R2 isn't set up (R2_BUCKET and the rest), so uploaded files are kept in Postgres");
    }

    Ok(AppState {
        files,
        bus: Bus::start(direct),
        db,
        site,
        google: Google::from_env(&public_url).await,
        apple: Apple::from_env(&public_url),
        admin_domain: AdminDomain::from_env(),
        mailer: Mailer::from_env(),
        signup_alerts: SignupAlerts::from_env(),
        cookie_key: cookie_key()?,
        secure_cookies: public_url.starts_with("https://"),
        link_icons: IconClient::new()?,
        pdf: pdf::PdfClient::from_env()?,
        latex: latex::LatexClient::from_env()?,
        citations: citations::CitationClient::new()?,
        embedder,
        voice: Arc::new(voice::Livekit::from_env(&public_url)?),
        presenting: Default::default(),
        presence: Default::default(),
        public_url,
    })
}

/// The key private cookies are encrypted with (`COOKIE_KEY`, at least 32
/// bytes, say `openssl rand -base64 48`). Every instance needs the same one,
/// so a Google sign-in that starts on one can finish on another, and it
/// survives restarts. Without it each process makes its own, which only
/// works with a single instance.
fn cookie_key() -> anyhow::Result<Key> {
    match key_from_secret(&env::var("COOKIE_KEY").unwrap_or_default())? {
        Some(key) => Ok(key),
        None => {
            tracing::warn!(
                "COOKIE_KEY isn't set, so this process made its own: fine for one instance, but Google sign-ins break across several"
            );
            Ok(Key::generate())
        }
    }
}

/// `COOKIE_KEY`'s key: the same for the same secret, `None` for none.
fn key_from_secret(secret: &str) -> anyhow::Result<Option<Key>> {
    let secret = secret.trim();
    if secret.is_empty() {
        return Ok(None);
    }
    anyhow::ensure!(secret.len() >= 32, "COOKIE_KEY must be at least 32 bytes (try `openssl rand -base64 48`)");
    // Stretched to the 64 bytes Key wants. A plain hash is enough for a
    // secret that's random to begin with.
    Ok(Some(Key::from(Sha512::digest(secret.as_bytes()).as_slice())))
}

/// Where browsers reach us (`PUBLIC_URL`; nginx in dev). Google redirects
/// back here, email links point here, and pages give it to search engines
/// as their address (`ui::components::seo`). Without a trailing `/`, so
/// `format!("{public_url}/path")` (or `AppState::url`) is always one slash.
pub fn public_url() -> String {
    let url = env::var("PUBLIC_URL").unwrap_or_else(|_| "http://localhost:8035".to_string());
    url.trim_end_matches('/').to_owned()
}

/// Wraps the Dioxus router (SSR, assets, server functions) with our own
/// axum routes, and hands every handler and server function the state as an
/// `Extension`.
pub fn router(app: Router, state: AppState) -> Router {
    app.merge(routes::router().with_state(state.clone()))
        .layer(axum::middleware::from_fn(security_headers))
        .layer(axum::middleware::from_fn(asset_caching))
        .layer(axum::middleware::from_fn_with_state(state.secure_cookies, signup_source::remember))
        .layer(Extension(state))
        .layer(TraceLayer::new_for_http())
}

/// Headers on every response: HTTPS only from now on (browsers ignore it
/// over plain HTTP, so dev is unaffected), no guessing content types, and
/// only our origin in the referrer other sites see. The OAuth pages
/// (`/oauth/authorize`, the consent page) also can't be shown in another
/// site's frame, where a click could be tricked into "Allow".
async fn security_headers(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::http::{HeaderValue, header};
    let oauth = request.uri().path().starts_with("/oauth/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.entry(header::STRICT_TRANSPORT_SECURITY).or_insert(HeaderValue::from_static("max-age=31536000"));
    headers.entry(header::X_CONTENT_TYPE_OPTIONS).or_insert(HeaderValue::from_static("nosniff"));
    headers.entry(header::REFERRER_POLICY).or_insert(HeaderValue::from_static("strict-origin-when-cross-origin"));
    if oauth {
        headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        headers.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static("frame-ancestors 'none'"));
    }
    response
}

/// How long the app's own scripts that dx serves without a hash in their
/// names may be kept (dx marks the hashed ones itself). The entry scripts
/// of `crates/ui/assets`' folders, and the editor's Rust, are asked about
/// again every time (a 304 when they haven't changed): kept, an old
/// `markdown/editor.js` would import chunks a deploy has since replaced.
/// The chunks are named by their content, so kept for good.
async fn asset_caching(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::http::{HeaderValue, header};
    let policy = asset_cache_policy(request.uri().path());
    let mut response = next.run(request).await;
    if let Some(policy) = policy
        && response.status().is_success()
    {
        response.headers_mut().entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static(policy));
    }
    response
}

fn asset_cache_policy(path: &str) -> Option<&'static str> {
    let folder = ["/assets/markdown/", "/assets/latex/", "/assets/voice/"]
        .into_iter()
        .find(|folder| path.starts_with(*folder))?;
    let file = &path[folder.len()..];
    if file.starts_with("chunks/") {
        Some("public, max-age=31536000, immutable")
    } else if file.ends_with(".js") || file.ends_with(".wasm") {
        Some("no-cache")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{asset_cache_policy, key_from_secret};

    #[test]
    fn unhashed_scripts_are_revalidated_and_chunks_kept() {
        assert_eq!(asset_cache_policy("/assets/markdown/editor.js"), Some("no-cache"));
        assert_eq!(asset_cache_policy("/assets/markdown/core/ant_editor_core_bg.wasm"), Some("no-cache"));
        assert_eq!(asset_cache_policy("/assets/voice/engine.js"), Some("no-cache"));
        assert_eq!(
            asset_cache_policy("/assets/markdown/chunks/mermaid-N7KOEAB2.js"),
            Some("public, max-age=31536000, immutable")
        );
        assert_eq!(asset_cache_policy("/assets/markdown/katex/KaTeX_Main-Regular.woff2"), None);
        assert_eq!(asset_cache_policy("/assets/sandhouse_bg-dxhfd2e5cecd74e455.wasm"), None);
        assert_eq!(asset_cache_policy("/api/markdown/editor.js"), None);
    }

    #[test]
    fn every_instance_gets_the_same_key_from_the_same_secret() {
        let secret = "0123456789abcdef0123456789abcdef";
        let a = key_from_secret(secret).unwrap().unwrap();
        let b = key_from_secret(&format!("  {secret}\n")).unwrap().unwrap();
        assert_eq!(a.master(), b.master());
        let other = key_from_secret("fedcba9876543210fedcba9876543210").unwrap().unwrap();
        assert_ne!(a.master(), other.master());
    }

    #[test]
    fn no_secret_is_none_and_a_short_one_is_refused() {
        assert!(key_from_secret("  ").unwrap().is_none());
        assert!(key_from_secret("too short").is_err());
    }
}
