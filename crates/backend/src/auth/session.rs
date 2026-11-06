//! Cookie sessions backed by the `sessions` table.

use axum::{
    extract::FromRequestParts,
    http::{StatusCode, request::Parts},
};
use dioxus::prelude::HttpError;
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

use models::user::User;
use crate::{db, error::ApiError, state::AppState};

pub const SESSION_COOKIE: &str = "ant_session";
pub const SESSION_DAYS: i32 = 30;

/// A fresh session token for the cookie, and the hash to store for it.
pub fn new_token() -> (String, Vec<u8>) {
    let token = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
    let hash = hash_token(&token);
    (token, hash)
}

pub fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub fn session_cookie(token: String, secure: bool) -> Cookie<'static> {
    app_cookie(SESSION_COOKIE, token, "/", time::Duration::days(SESSION_DAYS.into()), secure)
}

/// The shape of every cookie the server sets (the session, Google's sign-in
/// flow, the OAuth return path): out of scripts' reach, `Secure` when the
/// site is https (`AppState::secure_cookies`), and `SameSite=Lax`, so it
/// still rides the top-level redirects back to us from Google or an app.
pub fn app_cookie(
    name: &'static str,
    value: String,
    path: &'static str,
    max_age: time::Duration,
    secure: bool,
) -> Cookie<'static> {
    Cookie::build((name, value))
        .path(path)
        .http_only(true)
        .secure(secure)
        .same_site(SameSite::Lax)
        .max_age(max_age)
        .build()
}

pub fn clear_session_cookie() -> Cookie<'static> {
    Cookie::build(SESSION_COOKIE).path("/").build()
}

/// Extractor for handlers and server functions that need a signed-in user;
/// answers 401 otherwise. Guests count as signed out here; board server
/// functions take `BoardUser` to let them in.
pub struct CurrentUser(pub User);

impl CurrentUser {
    /// For actions that reach other people (posting, messaging, friending,
    /// boards and what's on them): only accounts whose email is verified, so
    /// a throwaway address can't be used to spam. A 403 the browser shows
    /// as-is otherwise.
    pub fn require_verified(&self) -> Result<(), HttpError> {
        require_verified(&self.0)
    }
}

fn require_verified(user: &User) -> Result<(), HttpError> {
    if user.email_verified || user.is_guest {
        return Ok(());
    }
    Err(HttpError::new(
        StatusCode::FORBIDDEN,
        "confirm your email first: open the link we sent you, or send a new one from Settings → Account",
    ))
}

/// Who a request is from, signed in or a guest. `CurrentUser`,
/// `BoardUser` and the like, for code that takes any of them.
pub trait SignedIn {
    fn user(&self) -> &User;
}

impl SignedIn for CurrentUser {
    fn user(&self) -> &User {
        &self.0
    }
}

impl SignedIn for BoardUser {
    fn user(&self) -> &User {
        &self.0
    }
}

/// The signed-in user, if any. Never rejects for being signed out. Guests
/// count as signed out.
pub struct MaybeUser(pub Option<User>);

/// `CurrentUser` for what's inside boards, which also lets in guests:
/// someone who started a board on this device without signing in (see
/// `User::is_guest`). A guest is only ever on boards they started (joining,
/// invites and members stay `CurrentUser`), so what they do there reaches
/// nobody else.
pub struct BoardUser(pub User);

impl BoardUser {
    /// `CurrentUser::require_verified`. Guests pass: their boards are
    /// theirs alone.
    pub fn require_verified(&self) -> Result<(), HttpError> {
        require_verified(&self.0)
    }
}

/// `MaybeUser`, guests included.
pub struct MaybeBoardUser(pub Option<User>);

/// Whoever the session cookie belongs to, guests included.
async fn session_user(parts: &Parts) -> Result<Option<User>, ApiError> {
    let state = parts.extensions.get::<AppState>().ok_or_else(|| {
        tracing::error!("AppState extension missing; is the route behind backend::router?");
        ApiError::internal()
    })?;
    let jar = CookieJar::from_headers(&parts.headers);
    let Some(token) = jar.get(SESSION_COOKIE) else {
        return Ok(None);
    };

    let mut user = db::sessions::find_user(&state.db, &hash_token(token.value())).await?;
    if let (Some(user), Some(domain)) = (&mut user, &state.admin_domain)
        && domain.grants(user)
    {
        db::users::make_admin(&state.db, user.id).await?;
        user.is_superuser = true;
        tracing::info!(user_id = %user.id, "made an admin by email domain");
    }
    Ok(user)
}

// Generic over the state because server functions extract with Dioxus's own
// state type, not ours; the app state comes from the `Extension` layer that
// `backend::router` adds instead.
impl<S: Send + Sync> FromRequestParts<S> for MaybeUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(MaybeUser(session_user(parts).await?.filter(|user| !user.is_guest)))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        MaybeUser::from_request_parts(parts, state)
            .await?
            .0
            .map(CurrentUser)
            .ok_or_else(ApiError::unauthorized)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for MaybeBoardUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(MaybeBoardUser(session_user(parts).await?))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for BoardUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        session_user(parts).await?.map(BoardUser).ok_or_else(ApiError::unauthorized)
    }
}
