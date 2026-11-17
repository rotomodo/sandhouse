//! A board's webhooks (`models::webhook`), for its settings' Integrations
//! tab: those whose role has `Permission::Integrations` list, make, change
//! and delete them. Posting through one is `backend::routes::webhooks`.
//! Signing in is needed: a guest's board has nobody else to post for.

use dioxus::prelude::*;
use uuid::Uuid;

use models::webhook::{MadeWebhook, Webhook, WebhookInput};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::CurrentUser,
    state::AppState,
};

/// The board's webhooks, oldest first (never their addresses).
#[get("/api/boards/{board}/webhooks", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_webhooks(board: Uuid) -> Result<Vec<Webhook>, HttpError> {
    Ok(actions::webhooks::list(&Actor::app(&state, &user), board).await?)
}

/// Makes a webhook, and returns it with its address: the only time that's
/// shown.
#[post("/api/boards/{board}/webhooks", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_webhook(board: Uuid, input: WebhookInput) -> Result<MadeWebhook, HttpError> {
    Ok(actions::webhooks::create(&Actor::app(&state, &user), board, input).await?)
}

/// Renames a webhook and moves it to another channel.
#[post("/api/boards/{board}/webhooks/{id}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_webhook(board: Uuid, id: Uuid, input: WebhookInput) -> Result<Webhook, HttpError> {
    Ok(actions::webhooks::update(&Actor::app(&state, &user), board, id, input).await?)
}

/// Gives a webhook a new address, returned this once; the old one stops
/// working.
#[post("/api/boards/{board}/webhooks/{id}/reset", user: CurrentUser, state: Extension<AppState>)]
pub async fn reset_webhook(board: Uuid, id: Uuid) -> Result<MadeWebhook, HttpError> {
    Ok(actions::webhooks::reset(&Actor::app(&state, &user), board, id).await?)
}

/// Deletes a webhook. What it posted stays.
#[delete("/api/boards/{board}/webhooks/{id}", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_webhook(board: Uuid, id: Uuid) -> Result<(), HttpError> {
    Ok(actions::webhooks::delete(&Actor::app(&state, &user), board, id).await?)
}
