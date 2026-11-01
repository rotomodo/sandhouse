//! Server-only code: never compiled into a client, and never dependent on
//! the UI. `api`'s server functions call into it; the app (src/main.rs)
//! starts it with `state` and mounts `router`, and `worker` runs only its
//! background jobs (`jobs`).
pub mod actions;
pub mod auth;
pub mod bus;
pub mod images;
pub mod jobs;
pub mod latex;
pub mod citations;
pub mod db;
pub mod discovery;
pub mod embed;
pub mod error;
pub mod gateway;
pub mod link_icons;
pub mod mail;
pub mod match_mail;
pub mod mcp;
pub mod oauth;
pub mod pdf;
pub mod presenting;
pub mod routes;
pub mod space_order;
pub mod state;
pub mod voice;

use std::{env, sync::Arc, time::Duration};

use axum::{Extension, Router};
use axum_extra::extract::cookie::Key;
use sha2::{Digest, Sha512};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tower_http::trace::TraceLayer;

use crate::{auth::{admin_domain::AdminDomain, apple::Apple, google::Google}, bus::Bus, embed::Embedder, link_icons::IconClient, mail::Mailer, state::{AppState, Site}};

/// A pool for `DATABASE_URL`. Lazy: the server comes up even if postgres is
/// still starting, and /api/health reports the connection state instead of
/// the process dying.
pub fn connect() -> anyhow::Result<PgPool> {
    let database_url = env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://ant:ant@localhost:5432/ant".to_string());
    Ok(PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(3))
        .connect_lazy(&database_url)?)
}

/// Connects to postgres, applies migrations and assembles the app state,
/// and takes part in running the background jobs (unless `JOBS=off`).
pub async fn state(site: Site) -> anyhow::Result<AppState> {
    let db = connect()?;

    // Same SQL in every environment: extensions and schema live in the repo's
    // migrations/. Safe from several instances at once: sqlx takes a lock.
    sqlx::migrate!("../../migrations").run(&db).await?;
    tracing::info!("migrations applied");

    let public_url = public_url();

    auth::password::warm_up();

    // Searches embed their query here, so the app loads the model even when
    // `worker` does the background embedding.
    let embedder = Embedder::from_env().await;
    if jobs::enabled() {
        jobs::spawn(db.clone(), embedder.clone());
    }

    Ok(AppState {
        bus: Bus::start(db.clone()),
        db,
        site,
        google: Google::from_env(&public_url).await,
        apple: Apple::from_env(),
        admin_domain: AdminDomain::from_env(),
        mailer: Mailer::from_env(),
        cookie_key: cookie_key()?,
        secure_cookies: public_url.starts_with("https://"),
        link_icons: IconClient::new()?,
        pdf: pdf::PdfClient::from_env()?,
        latex: latex::LatexClient::from_env()?,
        citations: citations::CitationClient::new()?,
        embedder,
        voice: Default::default(),
        presenting: Default::default(),
        ice_servers: Arc::new(voice::ice_servers_from_env()),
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
            tracing::warn!("COOKIE_KEY isn't set, so this process made its own: fine for one instance, but Google sign-ins break across several");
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

#[cfg(test)]
mod tests {
    use super::key_from_secret;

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
