//! `/api/auth/apple/native`: Sign in with Apple from the iOS and macOS apps
//! (`auth::apple`). A plain form post like password sign-in, so the app's
//! `PostForm` keeps the new session cookie and follows the redirect, and
//! failures land on `/signin` with a message.

use axum::{Form, extract::State, http::StatusCode, response::Redirect};
use axum_extra::extract::CookieJar;
use serde::Deserialize;

use models::auth::AuthError;
use super::auth::{back_to_signin, finish_sign_in};
use crate::{
    auth::apple::{Apple, PROVIDER},
    db,
    error::ApiError,
    state::AppState,
};

/// What the app got from Apple's sheet.
#[derive(Deserialize)]
pub(super) struct NativeForm {
    /// The JWT saying who signed in.
    identity_token: String,
    /// The one-time code that came with it, traded for a refresh token.
    authorization_code: String,
    /// The random string whose SHA-256 the app put in its request to Apple.
    nonce: String,
}

pub(super) async fn native(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<NativeForm>,
) -> Result<(CookieJar, Redirect), ApiError> {
    let apple = state
        .apple
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Sign in with Apple is not configured"))?;

    let identity = match apple.verify(&form.identity_token, &form.nonce).await {
        Ok(identity) => identity,
        Err(err) => {
            tracing::warn!("Apple identity token rejected: {err}");
            return Ok((jar, back_to_signin(AuthError::Apple)));
        }
    };
    // Linking goes by email, so it must be one Apple vouches for. Apple
    // sends it on every sign-in once the person has shared one.
    let Some(email) = identity.email else {
        return Ok((jar, back_to_signin(AuthError::AppleNoEmail)));
    };

    let user = db::users::find_or_create_from_identity(&state.db, PROVIDER, &identity.subject, &email, None).await?;
    if user.suspended_at.is_some() {
        return Ok((jar, back_to_signin(AuthError::Suspended)));
    }
    keep_refresh_token(&state, apple, &identity.subject, &form.authorization_code).await;
    finish_sign_in(&state, jar, &user, "signed in with Apple").await
}

/// Trades the sign-in's code for the refresh token deleting the account
/// revokes. A failure is logged and sign-in goes on: the person is who Apple
/// says, and the next sign-in tries again.
async fn keep_refresh_token(state: &AppState, apple: &Apple, subject: &str, code: &str) {
    let token = match apple.refresh_token(code).await {
        Ok(token) => token,
        Err(err) => {
            tracing::error!("trading Apple's authorization code for a refresh token: {err}");
            return;
        }
    };
    if let Err(err) = db::identities::set_refresh_token(&state.db, PROVIDER, subject, &token).await {
        tracing::error!("storing Apple's refresh token: {err}");
    }
}
