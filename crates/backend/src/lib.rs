//! Server-only code: never compiled into a client, and never dependent on
//! the UI. `api`'s server functions call into it; the app (src/main.rs)
//! starts it with `state` and mounts `router`.
pub mod actions;
pub mod auth;
pub mod images;
pub mod db;
pub mod discovery;
pub mod embed;
pub mod error;
pub mod hourly_limit;
pub mod link_icons;
pub mod mail;
pub mod mcp;
pub mod oauth;
pub mod presenting;
pub mod routes;
pub mod state;
pub mod voice;

use std::{env, sync::Arc, time::Duration};

use axum::{Extension, Router};
use axum_extra::extract::cookie::Key;
use sqlx::postgres::PgPoolOptions;
use tower_http::trace::TraceLayer;

use crate::{auth::{admin_domain::AdminDomain, google::Google}, embed::Embedder, link_icons::IconClient, mail::Mailer, state::{AppState, Site}};

/// Connects to postgres, applies migrations and assembles the app state.
pub async fn state(site: Site) -> anyhow::Result<AppState> {
    let database_url = env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://ant:ant@localhost:5432/ant".to_string());

    // Lazy: the server comes up even if postgres is still starting, and
    // /api/health reports the connection state instead of the process dying.
    let db = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(3))
        .connect_lazy(&database_url)?;

    // Same SQL in every environment: extensions and schema live in the repo's
    // migrations/
    sqlx::migrate!("../../migrations").run(&db).await?;
    tracing::info!("migrations applied");

    let public_url = public_url();

    auth::password::warm_up();

    let embedder = Embedder::from_env().await;
    if let Some(embedder) = &embedder {
        embed::worker::spawn(db.clone(), embedder.clone());
    }
    spawn_event_pruning(db.clone());
    spawn_meeting_reminders(db.clone());

    Ok(AppState {
        db,
        site,
        google: Google::from_env(&public_url).await,
        admin_domain: AdminDomain::from_env(),
        mailer: Mailer::from_env(),
        cookie_key: Key::generate(),
        secure_cookies: public_url.starts_with("https://"),
        link_icons: IconClient::new()?,
        embedder,
        contact_limit: Default::default(),
        oauth_register_limit: Default::default(),
        voice: Default::default(),
        presenting: Default::default(),
        ice_servers: Arc::new(voice::ice_servers_from_env()),
        public_url,
    })
}

/// Where browsers reach us (`PUBLIC_URL`; nginx in dev). Google redirects
/// back here, email links point here, and pages give it to search engines
/// as their address (`ui::components::seo`). Without a trailing `/`, so
/// `format!("{public_url}/path")` (or `AppState::url`) is always one slash.
pub fn public_url() -> String {
    let url = env::var("PUBLIC_URL").unwrap_or_else(|_| "http://localhost:8035".to_string());
    url.trim_end_matches('/').to_owned()
}

/// Deletes events past their retention, and OAuth leftovers (abandoned
/// sign-ins, expired tokens, apps nobody approved), once a day.
fn spawn_event_pruning(db: sqlx::PgPool) {
    tokio::spawn(async move {
        loop {
            match db::events::prune(&db).await {
                Ok(0) => {}
                Ok(count) => tracing::info!(count, "pruned old events"),
                Err(err) => tracing::warn!("pruning events: {err}"),
            }
            match db::oauth::prune(&db).await {
                Ok(0) => {}
                Ok(count) => tracing::info!(count, "pruned old OAuth rows"),
                Err(err) => tracing::warn!("pruning OAuth rows: {err}"),
            }
            tokio::time::sleep(Duration::from_secs(24 * 60 * 60)).await;
        }
    });
}

/// Sends meetings' "starting soon" notices, checking every minute, and
/// clears out what's past once an hour. Each reminder goes once however
/// many servers run this (see `db::meetings::send_reminders`).
fn spawn_meeting_reminders(db: sqlx::PgPool) {
    tokio::spawn(async move {
        for minute in 0u64.. {
            match db::meetings::send_reminders(&db).await {
                Ok(0) => {}
                Ok(count) => tracing::info!(count, "sent meeting reminders"),
                Err(err) => tracing::warn!("sending meeting reminders: {err}"),
            }
            if minute % 60 == 0
                && let Err(err) = db::meetings::prune(&db).await
            {
                tracing::warn!("pruning meetings: {err}");
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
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
