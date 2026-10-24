//! App spaces: the board's own app, and what it keeps (see `models::app`).
//! Any member opens the app and reads what it keeps; collaborators and up
//! (`Permission::Edit`) change what it keeps, through the app; writing the
//! app itself is a space setting (`Permission::Spaces`), since it's code
//! that runs for everyone who opens it.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::app::{App, AppDataStamp, AppEntry};

#[cfg(feature = "server")]
use crate::{
    api::boards::ensure_in,
    models::{
        app::{MAX_KEYS, MAX_TOTAL, SetOutcome, validate_key, validate_source, validate_value},
        board::Permission,
    },
    server::{
        auth::session::CurrentUser,
        db::{self, spaces::Holder},
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// 404 unless `space` is one of the board's app spaces, out of the trash.
#[cfg(feature = "server")]
async fn ensure_live(state: &AppState, board: Uuid, space: Uuid) -> Result<(), HttpError> {
    let live = db::apps::is_live(&state.db, board, space).await.or_internal()?;
    live.or_not_found("no such app space, or it's in the trash")
}

/// The space's app, or `None` if nobody has written it yet.
#[get("/api/boards/{board}/spaces/{space}/app", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_app(board: Uuid, space: Uuid) -> Result<Option<App>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    ensure_live(&state, board, space).await?;
    db::apps::get(&state.db, board, space).await.or_internal()
}

/// Saves the app's HTML (empty takes it back to unwritten), and returns
/// its new version.
#[post("/api/boards/{board}/spaces/{space}/app", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_app(board: Uuid, space: Uuid, source: String) -> Result<i32, HttpError> {
    user.require_verified()?;
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Spaces)).await?;
    validate_source(&source).map_err(bad_request)?;
    let source = if source.trim().is_empty() { "" } else { source.as_str() };
    let saved = db::apps::save(&state.db, board, space, user.0.id, source).await.or_internal()?;
    let version = saved.or_not_found("no such app space, or it's in the trash")?;
    tracing::info!(board = %board, space = %space, version, "saved an app");
    Ok(version)
}

/// The values the app keeps whose keys start with `prefix` (all, for ""),
/// by key.
#[get("/api/boards/{board}/spaces/{space}/app-data?prefix", user: CurrentUser, state: Extension<AppState>)]
pub async fn app_data_list(board: Uuid, space: Uuid, prefix: String) -> Result<Vec<AppEntry>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    ensure_live(&state, board, space).await?;
    db::apps::list(&state.db, board, space, &prefix).await.or_internal()
}

/// How much the app keeps and when it last changed, for checking often.
#[get("/api/boards/{board}/spaces/{space}/app-data-stamp", user: CurrentUser, state: Extension<AppState>)]
pub async fn app_data_stamp(board: Uuid, space: Uuid) -> Result<AppDataStamp, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    db::apps::stamp(&state.db, board, space).await.or_internal()
}

/// One value, or `None` if nothing's kept under `key`.
#[post("/api/boards/{board}/spaces/{space}/app-data/get", user: CurrentUser, state: Extension<AppState>)]
pub async fn app_data_get(board: Uuid, space: Uuid, key: String) -> Result<Option<AppEntry>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    ensure_live(&state, board, space).await?;
    validate_key(&key).map_err(bad_request)?;
    db::apps::get_value(&state.db, board, space, &key).await.or_internal()
}

/// Keeps `value` (JSON text) under `key`, in place of what was there.
#[post("/api/boards/{board}/spaces/{space}/app-data/set", user: CurrentUser, state: Extension<AppState>)]
pub async fn app_data_set(board: Uuid, space: Uuid, key: String, value: String) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Edit)).await?;
    validate_key(&key).map_err(bad_request)?;
    validate_value(&value).map_err(bad_request)?;
    let value: serde_json::Value =
        serde_json::from_str(&value).map_err(|_| bad_request("that value isn't JSON".into()))?;
    match db::apps::set(&state.db, board, space, user.0.id, &key, &value).await.or_internal()? {
        SetOutcome::Saved => Ok(()),
        SetOutcome::NoSpace => Err(HttpError::new(StatusCode::NOT_FOUND, "no such app space, or it's in the trash")),
        SetOutcome::Full => Err(bad_request(format!(
            "this app is full: it can keep {MAX_KEYS} values and {} MB in all",
            MAX_TOTAL / (1024 * 1024)
        ))),
    }
}

/// Forgets what's kept under `key`, if anything.
#[post("/api/boards/{board}/spaces/{space}/app-data/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn app_data_delete(board: Uuid, space: Uuid, key: String) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Edit)).await?;
    validate_key(&key).map_err(bad_request)?;
    let deleted = db::apps::delete(&state.db, board, space, &key).await.or_internal()?;
    deleted.or_not_found("no such app space, or it's in the trash")
}
