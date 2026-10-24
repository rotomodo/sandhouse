//! Apps connected through OAuth (`models::oauth`, `server::oauth`): what
//! the consent page shows, and the account page's list of connected apps.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::oauth::{ConnectedApp, ConsentRequest};

#[cfg(feature = "server")]
use crate::server::{auth::session::CurrentUser, db, error::OrInternal, state::AppState};
#[cfg(feature = "server")]
use axum::Extension;

/// A sign-in of yours waiting on the consent page. Not found once it's
/// answered, expired, or if it's someone else's.
#[get("/api/oauth/requests/{id}", user: CurrentUser, state: Extension<AppState>)]
pub async fn consent_request(id: Uuid) -> Result<ConsentRequest, HttpError> {
    let pending = db::oauth::pending_request(&state.db, id, user.0.id).await.or_internal()?;
    let pending = pending.or_not_found("this sign-in has expired or was already answered; start again from the app")?;
    let url = url::Url::parse(&pending.redirect_uri).ok();
    let is_local = url.as_ref().is_some_and(|url| matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")));
    let redirect_host = match &url {
        Some(url) if matches!(url.scheme(), "http" | "https") => url.host_str().unwrap_or_default().to_owned(),
        Some(url) => format!("{}:", url.scheme()),
        None => pending.redirect_uri.clone(),
    };
    Ok(ConsentRequest {
        id: pending.id,
        client_name: pending.client_name,
        redirect_host,
        redirect_is_local: is_local,
        wants_write: pending.wants_write,
    })
}

/// The apps you've connected, newest first.
#[get("/api/account/apps", user: CurrentUser, state: Extension<AppState>)]
pub async fn connected_apps() -> Result<Vec<ConnectedApp>, HttpError> {
    db::oauth::connected_apps(&state.db, user.0.id).await.or_internal()
}

/// Disconnects one of your apps: its tokens stop working at once, and it
/// has to ask again.
#[post("/api/account/apps/{id}/disconnect", user: CurrentUser, state: Extension<AppState>)]
pub async fn disconnect_app(id: Uuid) -> Result<(), HttpError> {
    let gone = db::oauth::disconnect(&state.db, user.0.id, id).await.or_internal()?;
    gone.or_not_found("no such app, or it's disconnected already")
}
