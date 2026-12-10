//! Sign in with Apple from the apps (`auth::apple`):
//!
//! - `/api/auth/apple/native`: what the iOS app's sheet got. A plain form
//!   post like password sign-in, so the app's `PostForm` keeps the new
//!   session cookie and follows the redirect, and failures land on
//!   `/signin` with a message.
//! - `/api/auth/apple/app`, `/callback` and `/app/finish`: the Mac app's,
//!   through the system's browser, as Google's (`auth::app_sign_in`). The
//!   app opens `/app`, which sends the browser to Apple; Apple posts the
//!   result to `/callback`, which hands the app a code at 127.0.0.1; the
//!   app trades it at `/app/finish`.
//!
//! Apple posts to `/callback` from its own site, so no cookie of ours comes
//! along (they're SameSite=Lax). What the callback needs to know (the
//! app's port, state and challenge, and the nonce) rides in Apple's
//! `state` instead, sealed with the cookie key so only we can read or make
//! one. A `state` someone else got hold of is no use to them: the code it
//! leads to goes to that sign-in's app and only opens with its verifier.

use axum::{
    Form,
    extract::{Query, State},
    http::StatusCode,
    response::Redirect,
};
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};

use super::auth::{AppFinishForm, AppLoginParams, back_to_signin, finish_app_sign_in, finish_sign_in};
use crate::{
    auth::{
        app_sign_in::{self, AppFlow},
        apple::{Apple, PROVIDER},
        session, signup_alerts,
    },
    db,
    error::ApiError,
    signup_source,
    state::AppState,
};
use models::auth::AuthError;

/// Binds a sealed `state` to this use.
const STATE_NAME: &str = "ant_apple_state";
/// How long the person has on Apple's page: time enough for a password and
/// a second factor.
const FLOW_SECONDS: i64 = 10 * 60;

fn apple(state: &AppState) -> Result<&Apple, ApiError> {
    state
        .apple
        .as_deref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Sign in with Apple is not configured"))
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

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
    let apple = apple(&state)?;
    let client = apple.app_client();
    let source = signup_source::tag(&jar);
    let user = match sign_in(
        &state,
        apple,
        client,
        &form.identity_token,
        &form.nonce,
        &form.authorization_code,
        source.as_deref(),
    )
    .await?
    {
        Ok(user) => user,
        Err(err) => return Ok((jar, back_to_signin(err))),
    };
    finish_sign_in(&state, jar, &user, "signed in with Apple").await
}

/// What the Mac app's browser carries through Apple, sealed in `state`.
#[derive(Serialize, Deserialize)]
struct WebFlow {
    app: AppFlow,
    /// The raw nonce; Apple gets its hash.
    nonce: String,
    /// Unix seconds.
    expires: i64,
}

/// Where the Mac app sends the browser to sign in with Apple.
pub(super) async fn app_login(
    State(state): State<AppState>,
    Query(params): Query<AppLoginParams>,
) -> Result<Redirect, ApiError> {
    let apple = apple(&state)?;
    let app = AppFlow::new(params.port, params.state, params.challenge).ok_or_else(|| {
        ApiError::new(StatusCode::BAD_REQUEST, "this sign-in link is broken; start again from the app")
    })?;
    let (nonce, _) = session::new_token();
    let flow = WebFlow { app, nonce, expires: now() + FLOW_SECONDS };
    let sealed = app_sign_in::seal_value(&state.cookie_key, STATE_NAME, &flow);
    let url = apple.authorize_url(&sealed, &flow.nonce).ok_or_else(|| {
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Sign in with Apple in the app is not configured")
    })?;
    Ok(Redirect::to(&url))
}

/// What Apple posts back. `user` (the name, the first time) isn't kept.
#[derive(Deserialize)]
pub(super) struct CallbackForm {
    state: Option<String>,
    code: Option<String>,
    id_token: Option<String>,
    /// Set instead of the rest, e.g. `user_cancelled_authorize`.
    error: Option<String>,
}

/// Apple's answer for the Mac app: checked like the sheet's, then handed
/// to the app as a code at its port. The browser itself isn't signed in.
pub(super) async fn callback(
    State(state): State<AppState>,
    Form(form): Form<CallbackForm>,
) -> Result<Redirect, ApiError> {
    let apple = apple(&state)?;
    let now = now();
    let flow: WebFlow = form
        .state
        .as_deref()
        .and_then(|sealed| app_sign_in::open_value(&state.cookie_key, STATE_NAME, sealed))
        .filter(|flow: &WebFlow| now <= flow.expires)
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "sign-in expired; start again from the app"))?;
    let back = |pairs: &[(&str, &str)]| Redirect::to(&flow.app.back(pairs));

    if let Some(error) = &form.error {
        // So the app stops waiting: quietly for a cancel, with a message
        // for anything else.
        if error == "user_cancelled_authorize" {
            return Ok(back(&[("error", "cancelled")]));
        }
        tracing::warn!("Apple's sign-in page answered {error}");
        return Ok(back(&[("error", AuthError::Apple.slug())]));
    }
    let (Some(client), Some(token), Some(code)) = (apple.web_client(), &form.id_token, &form.code) else {
        return Ok(back(&[("error", AuthError::Apple.slug())]));
    };
    // Apple's post brings no cookie of ours, so no tag either.
    match sign_in(&state, apple, client, token, &flow.nonce, code, None).await? {
        Ok(user) => Ok(back(&[("code", &app_sign_in::seal(&state.cookie_key, user.id, &flow.app.challenge, now))])),
        Err(err) => Ok(back(&[("error", err.slug())])),
    }
}

/// Posted by the Mac app with the code the browser handed it and its own
/// verifier: signs the app in like any form.
pub(super) async fn app_finish(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<AppFinishForm>,
) -> Result<(CookieJar, Redirect), ApiError> {
    finish_app_sign_in(&state, jar, form, AuthError::Apple, "signed in to an app with Apple").await
}

/// Who `token` (issued to `client`, with `nonce`) signs in, linked or made
/// as Google's are, or why not; its `code` is traded for the refresh token
/// on the way. `source` is the browser's `?src=` tag, for a new account's
/// alert.
async fn sign_in(
    state: &AppState,
    apple: &Apple,
    client: &str,
    token: &str,
    nonce: &str,
    code: &str,
    source: Option<&str>,
) -> Result<Result<models::user::User, AuthError>, ApiError> {
    let identity = match apple.verify(token, nonce, client).await {
        Ok(identity) => identity,
        Err(err) => {
            tracing::warn!("Apple identity token rejected: {err}");
            return Ok(Err(AuthError::Apple));
        }
    };
    // Linking goes by email, so it must be one Apple vouches for. Apple
    // sends it on every sign-in once the person has shared one.
    let Some(email) = identity.email else {
        return Ok(Err(AuthError::AppleNoEmail));
    };

    let db::users::Identified { user, created } =
        db::users::find_or_create_from_identity(&state.db, PROVIDER, &identity.subject, &email, None).await?;
    if created {
        signup_alerts::send(state, &user, signup_alerts::Method::Apple, source);
    }
    if user.suspended_at.is_some() {
        return Ok(Err(AuthError::Suspended));
    }
    keep_refresh_token(state, apple, &identity.subject, code, client).await;
    Ok(Ok(user))
}

/// Trades the sign-in's code for the refresh token deleting the account
/// revokes. A failure is logged and sign-in goes on: the person is who Apple
/// says, and the next sign-in tries again.
async fn keep_refresh_token(state: &AppState, apple: &Apple, subject: &str, code: &str, client: &str) {
    let token = match apple.refresh_token(code, client).await {
        Ok(token) => token,
        Err(err) => {
            tracing::error!("trading Apple's authorization code for a refresh token: {err}");
            return;
        }
    };
    if let Err(err) = db::identities::set_refresh_token(&state.db, PROVIDER, subject, &token, client).await {
        tracing::error!("storing Apple's refresh token: {err}");
    }
}
