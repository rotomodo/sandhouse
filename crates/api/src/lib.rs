//! Server functions. Each is an HTTP endpoint on the server and a typed fetch
//! in the browser; during server-side rendering it's a plain function call.
//!
//! These are public endpoints like any other: anything that needs a signed-in
//! user takes `user: CurrentUser` (401 otherwise) in the macro arguments.
//! Extractors and bodies only compile in the server build, so they can use
//! `backend` freely.
//!
//! Anything that can fail returns `Result<T, HttpError>`: Dioxus sends a
//! plain `Result<T>`'s errors as 500 whatever they say, while an `HttpError`
//! keeps its status on the wire and comes back out of the call in the
//! browser. `or_not_found` and friends (`OrHttpError`) build them;
//! `backend::error::OrInternal` does it for database errors, and
//! `backend::error::Found` for a query that should have found a row (500
//! on a database error, 404 on none).

use dioxus::prelude::*;

pub mod account;
pub mod apps;
pub mod blog;
// The admin page is the web app's only (see `ui::pages`).
#[cfg(not(feature = "native"))]
pub mod admin;
pub mod boards;
pub mod channels;
pub mod chats;
pub mod contact;
pub mod conversations;
pub mod diagrams;
pub mod events;
pub mod features;
pub mod friends;
pub mod gateway;
pub mod history;
pub mod images;
pub mod inbox;
pub mod invites;
pub mod matching;
pub mod items;
pub mod latex;
pub mod meetings;
pub mod oauth;
pub mod onboarding;
pub mod pages;
pub mod people;
pub mod posts;
pub mod profiles;
pub mod push;
pub mod safety;
pub mod slides;
pub mod space_docs;
pub mod sync;
pub mod spaces;
pub mod study;
pub mod tokens;
pub mod webhooks;
pub mod work_items;

use models::{app_version::AppVersions, health::Health, user::User};

#[cfg(feature = "server")]
use backend::{auth::session::MaybeUser, routes::health, state::AppState};
#[cfg(feature = "server")]
use axum::Extension;

/// Where browsers reach the site (`backend::public_url`), for the UI's
/// server-side rendering, which can't use `backend` itself.
#[cfg(feature = "server")]
pub use backend::public_url;

/// Who's signed in, if anyone.
#[get("/api/auth/me", user: MaybeUser)]
pub async fn current_user() -> Result<Option<User>> {
    Ok(user.0)
}

/// API and database health, for the status line on the homepage.
#[get("/api/status", state: Extension<AppState>)]
pub async fn status() -> Result<Health> {
    Ok(health::check(&state.db).await)
}

/// Which app versions this server works with (`models::app_version`). The
/// native apps ask first thing, and every few hours after; nothing else
/// does. Every app ever released calls it, so never change its path or
/// what it returns. Its error is a `ServerFnError` so the app can tell a
/// server without this check (404) from one it can't reach.
#[get("/api/app/version")]
pub async fn app_version() -> Result<AppVersions, ServerFnError> {
    Ok(AppVersions {
        latest: env!("CARGO_PKG_VERSION").to_owned(),
        minimum: models::app_version::MIN_APP_VERSION.to_owned(),
    })
}
