//! `/api/auth`: Google sign-in (in the browser, or for a desktop app through
//! the system's browser: `auth::app_sign_in`), Apple sign-in from the apps
//! (`apple`: the iOS app's sheet, the Mac app's browser), email + password sign-up and sign-in, sign-out, and email
//! verification links. Browser-redirect and plain-form flows, so plain axum
//! routes; "who's signed in" is the `current_user` server function.

use axum::{
    Form, Router,
    extract::{Query, State},
    http::StatusCode,
    response::Redirect,
    routing::{get, post},
};
use axum_extra::extract::{CookieJar, PrivateCookieJar, cookie::Cookie};
use openidconnect::{
    AuthorizationCode, CsrfToken, Nonce, PkceCodeChallenge, PkceCodeVerifier, Scope, TokenResponse,
    core::CoreAuthenticationFlow,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::{
        app_sign_in::{self, AppFlow},
        password, reset,
        session::{self, SESSION_COOKIE},
        signup_alerts, verification,
    },
    db,
    error::ApiError,
    oauth, signup_source,
    state::AppState,
};
use models::{
    account::EmailNotice,
    auth::{self, AuthError, PASSWORD_MAX_CHARS, ResetError},
    user::User,
};

/// Holds the CSRF state, nonce and PKCE verifier between the redirect to
/// Google and the callback. Encrypted, scoped to the Google routes, 10 minutes.
const FLOW_COOKIE: &str = "ant_oidc";
const FLOW_PATH: &str = "/api/auth/google";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/google/login", get(google_login))
        .route("/google/callback", get(google_callback))
        .route("/google/app", get(google_app_login))
        .route("/google/app/finish", post(google_app_finish))
        .route("/apple/native", post(super::apple::native))
        .route("/apple/app", get(super::apple::app_login))
        .route("/apple/callback", post(super::apple::callback))
        .route("/apple/app/finish", post(super::apple::app_finish))
        .route("/register", post(register))
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/verify", get(verify))
        .route("/password/forgot", post(forgot_password))
        .route("/password/reset", post(reset_password))
        .route("/guest/board", post(guest_board))
}

#[derive(Serialize, Deserialize)]
struct Flow {
    csrf: String,
    nonce: String,
    pkce_verifier: String,
    /// A desktop app started this sign-in (`google_app_login`): hand it a
    /// code instead of signing the browser in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app: Option<AppFlow>,
}

fn not_configured() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Google sign-in is not configured")
}

fn google_failed() -> ApiError {
    ApiError::new(StatusCode::BAD_GATEWAY, "Google sign-in failed, please try again")
}

async fn google_login(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
) -> Result<(PrivateCookieJar, Redirect), ApiError> {
    start_google(&state, jar, None).await
}

/// What a desktop app opens the browser with (see `auth::app_sign_in`).
#[derive(Deserialize)]
pub(super) struct AppLoginParams {
    /// None from the iOS app (`app_sign_in::APP_CALLBACK`).
    pub port: Option<u16>,
    pub state: String,
    pub challenge: String,
}

/// Where a desktop app sends the browser to sign in with Google (see
/// `auth::app_sign_in`).
async fn google_app_login(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Query(params): Query<AppLoginParams>,
) -> Result<(PrivateCookieJar, Redirect), ApiError> {
    let app = AppFlow::new(params.port, params.state, params.challenge).ok_or_else(|| {
        ApiError::new(StatusCode::BAD_REQUEST, "this sign-in link is broken; start again from the app")
    })?;
    start_google(&state, jar, Some(app)).await
}

/// Off to Google, remembering (in the flow cookie) what to check when it
/// sends the browser back, and whether an app is waiting.
async fn start_google(
    state: &AppState,
    jar: PrivateCookieJar,
    app: Option<AppFlow>,
) -> Result<(PrivateCookieJar, Redirect), ApiError> {
    let google = state.google.as_ref().ok_or_else(not_configured)?;
    let client = google.client().await;

    let (pkce_challenge, pkce_verifier) = PkceCodeChallenge::new_random_sha256();
    // The `openid` scope is added by the crate; `email` gets us the address,
    // `profile` the photo.
    let (auth_url, csrf, nonce) = client
        .authorize_url(CoreAuthenticationFlow::AuthorizationCode, CsrfToken::new_random, Nonce::new_random)
        .add_scope(Scope::new("email".to_string()))
        .add_scope(Scope::new("profile".to_string()))
        .set_pkce_challenge(pkce_challenge)
        .url();

    let flow = Flow {
        csrf: csrf.secret().clone(),
        nonce: nonce.secret().clone(),
        pkce_verifier: pkce_verifier.secret().clone(),
        app,
    };
    let flow_json = serde_json::to_string(&flow).expect("Flow serializes");
    // Lax still sends it on the top-level redirect back from Google.
    let cookie =
        session::app_cookie(FLOW_COOKIE, flow_json, FLOW_PATH, time::Duration::minutes(10), state.secure_cookies);

    Ok((jar.add(cookie), Redirect::to(auth_url.as_str())))
}

#[derive(Deserialize)]
struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    /// Set instead of `code` when the user cancels on Google's page.
    error: Option<String>,
}

async fn google_callback(
    State(state): State<AppState>,
    flow_jar: PrivateCookieJar,
    session_jar: CookieJar,
    Query(params): Query<CallbackParams>,
) -> Result<(PrivateCookieJar, CookieJar, Redirect), ApiError> {
    let google = state.google.as_ref().ok_or_else(not_configured)?;

    let expired = || ApiError::new(StatusCode::BAD_REQUEST, "sign-in expired, please try again");
    let flow: Flow =
        flow_jar.get(FLOW_COOKIE).and_then(|c| serde_json::from_str(c.value()).ok()).ok_or_else(expired)?;
    // Single use, whatever happens next.
    let flow_jar = flow_jar.remove(Cookie::build(FLOW_COOKIE).path(FLOW_PATH));

    if params.error.is_some() {
        let to = match &flow.app {
            // So it stops waiting.
            Some(app) => app.back(&[("error", "cancelled")]),
            None => "/".to_owned(),
        };
        return Ok((flow_jar, session_jar, Redirect::to(&to)));
    }
    // CSRF: the callback must answer the sign-in this browser started.
    if params.state.as_deref() != Some(flow.csrf.as_str()) {
        return Err(expired());
    }
    let code = params.code.ok_or_else(expired)?;

    let client = google.client().await;
    let token = client
        .exchange_code(AuthorizationCode::new(code))
        .map_err(|err| {
            tracing::error!("Google discovery has no token endpoint: {err}");
            google_failed()
        })?
        .set_pkce_verifier(PkceCodeVerifier::new(flow.pkce_verifier))
        .request_async(&google.http)
        .await
        .map_err(|err| {
            tracing::warn!("Google code exchange failed: {err}");
            google_failed()
        })?;

    let id_token = token.id_token().ok_or_else(|| {
        tracing::warn!("Google returned no ID token");
        google_failed()
    })?;
    // Checks signature, issuer, audience, expiry and our nonce.
    let claims = id_token.claims(&client.id_token_verifier(), &Nonce::new(flow.nonce)).map_err(|err| {
        tracing::warn!("Google ID token rejected: {err}");
        google_failed()
    })?;

    let email = match (claims.email(), claims.email_verified()) {
        (Some(email), Some(true)) => email.as_str().to_owned(),
        _ => {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "your Google account needs a verified email"));
        }
    };
    let subject = claims.subject().as_str().to_owned();
    // Hotlinked from Google; only ever an https URL in an <img>.
    let picture = claims
        .picture()
        .and_then(|picture| picture.get(None))
        .map(|url| url.as_str())
        .filter(|url| url.starts_with("https://"));

    let db::users::Identified { user, created } =
        db::users::find_or_create_from_identity(&state.db, "google", &subject, &email, picture).await?;
    if created {
        let source = signup_source::tag(&session_jar);
        signup_alerts::send(&state, &user, signup_alerts::Method::Google, source.as_deref());
    }
    // A desktop app's: the browser stays signed out, and the app gets a code.
    if let Some(app) = &flow.app {
        let to = if user.suspended_at.is_some() {
            app.back(&[("error", AuthError::Suspended.slug())])
        } else {
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            app.back(&[("code", &app_sign_in::seal(&state.cookie_key, user.id, &app.challenge, now))])
        };
        return Ok((flow_jar, session_jar, Redirect::to(&to)));
    }
    if user.suspended_at.is_some() {
        return Ok((flow_jar, session_jar, back_to_signin(AuthError::Suspended)));
    }
    let (session_jar, to) = finish_sign_in(&state, session_jar, &user, "signed in with Google").await?;
    Ok((flow_jar, session_jar, to))
}

/// What a desktop app posts to finish: the code the browser handed it and
/// its own verifier (see `auth::app_sign_in`).
#[derive(Deserialize)]
pub(super) struct AppFinishForm {
    code: String,
    verifier: String,
}

async fn google_app_finish(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<AppFinishForm>,
) -> Result<(CookieJar, Redirect), ApiError> {
    finish_app_sign_in(&state, jar, form, AuthError::GoogleFailed, "signed in to an app with Google").await
}

/// Signs a desktop app in with the code its browser sign-in handed it, like
/// any form; a code that doesn't open goes back to `/signin` with `failed`.
pub(super) async fn finish_app_sign_in(
    state: &AppState,
    jar: CookieJar,
    form: AppFinishForm,
    failed: AuthError,
    event: &str,
) -> Result<(CookieJar, Redirect), ApiError> {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let Some(user_id) = app_sign_in::open(&state.cookie_key, &form.code, &form.verifier, now) else {
        return Ok((jar, back_to_signin(failed)));
    };
    // Deleted in the two minutes since.
    let Some(user) = db::users::find_by_id(&state.db, user_id).await? else {
        return Ok((jar, back_to_signin(failed)));
    };
    if user.suspended_at.is_some() {
        return Ok((jar, back_to_signin(AuthError::Suspended)));
    }
    finish_sign_in(state, jar, &user, event).await
}

/// How every successful sign-in ends (Google, sign-up, password, reset),
/// once its own checks, the suspended one included, have passed. Starts a
/// fresh session, replacing whatever cookie the browser had, so a session
/// planted before sign-in never becomes a signed-in one; logs `event` ("signed
/// in with Google"); then goes back to the app being connected if sign-in
/// started at `/oauth/authorize` (`oauth::take_return`), else to `landing`.
pub(super) async fn finish_sign_in(
    state: &AppState,
    jar: CookieJar,
    user: &User,
    event: &str,
) -> Result<(CookieJar, Redirect), ApiError> {
    adopt_guest(state, &jar, user).await;
    let jar = signup_source::note(state, jar, user).await;
    let (token, token_hash) = session::new_token();
    db::sessions::create(&state.db, &token_hash, user.id, session::SESSION_DAYS).await?;
    let jar = jar.add(session::session_cookie(token, state.secure_cookies));
    tracing::info!(user_id = %user.id, "{event}");

    let (jar, back) = oauth::take_return(jar);
    let to = match back {
        Some(back) => back,
        None => landing(state, user).await?.to_owned(),
    };
    Ok((jar, Redirect::to(&to)))
}

/// If this browser was a guest's (it started boards signed out), moves
/// what the guest made to `user`, so their boards come along. A failure
/// is logged and sign-in goes on: the boards stay the guest's, and the
/// daily sweep deletes them in time.
async fn adopt_guest(state: &AppState, jar: &CookieJar, user: &User) {
    let Some(cookie) = jar.get(SESSION_COOKIE) else {
        return;
    };
    let guest = match db::sessions::find_user(&state.db, &session::hash_token(cookie.value())).await {
        Ok(Some(guest)) if guest.is_guest => guest,
        Ok(_) => return,
        Err(err) => {
            tracing::error!("looking up the session before sign-in: {err}");
            return;
        }
    };
    match db::guests::merge(&state.db, guest.id, user.id).await {
        Ok(()) => tracing::info!(user_id = %user.id, guest_id = %guest.id, "took over a guest's boards"),
        Err(err) => tracing::error!(user_id = %user.id, guest_id = %guest.id, "taking over a guest's boards: {err}"),
    }
}

/// New guests a hour, across the site: what signed-out board-starting can
/// add to `users` at most, against scripts.
const GUESTS_PER_HOUR: i64 = 500;

/// How many boards a guest may start before signing in.
const GUEST_BOARDS: i64 = 10;

#[derive(Deserialize)]
struct GuestBoardForm {
    name: String,
}

/// `/boards/new`'s form for people who aren't signed in: starts a board
/// as this browser's guest, making the guest (and its session) first if
/// there isn't one yet, then opens the board. Signed-in people use the
/// `create_board` server function instead; if one posts here anyway, it's
/// back to the form, which then shows them that.
async fn guest_board(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<GuestBoardForm>,
) -> Result<(CookieJar, Redirect), ApiError> {
    let back = Redirect::to("/boards/new");
    let name = form.name.trim();
    if models::board::validate_name(name).is_err() {
        return Ok((jar, back));
    }

    let current = match jar.get(SESSION_COOKIE) {
        Some(cookie) => db::sessions::find_user(&state.db, &session::hash_token(cookie.value())).await?,
        None => None,
    };
    // One transaction: a new guest, their session and their board, or none
    // of them.
    let mut tx = state.db.begin().await?;
    let (jar, guest) = match current {
        Some(user) if user.is_guest => (jar, user),
        Some(_) => return Ok((jar, back)),
        None => {
            if !db::rate_limits::allow(&state.db, "guests", "", GUESTS_PER_HOUR).await? {
                return Err(ApiError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "too many new boards right now; sign in to start one, or try again later",
                ));
            }
            let guest = db::guests::create(&mut *tx).await?;
            let (token, token_hash) = session::new_token();
            db::sessions::create(&mut *tx, &token_hash, guest.id, db::guests::SESSION_DAYS).await?;
            let cookie = session::app_cookie(
                SESSION_COOKIE,
                token,
                "/",
                time::Duration::days(db::guests::SESSION_DAYS.into()),
                state.secure_cookies,
            );
            tracing::info!(guest_id = %guest.id, "new guest");
            (jar.add(cookie), guest)
        }
    };

    if db::boards::owned_count(&state.db, guest.id).await? >= GUEST_BOARDS {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "sign in to start more boards: the ones you have come along"));
    }
    let id = db::guests::create_board(&mut *tx, guest.id, name).await?;
    tx.commit().await?;
    Ok((jar, Redirect::to(&format!("/boards/{id}"))))
}

/// Where a sign-in ends up when it isn't going back to an app: `/welcome`
/// for accounts that haven't been through onboarding (someone who signed up
/// and left before finishing gets it now), then home, or the account page
/// for users who haven't picked a username yet.
async fn landing(state: &AppState, user: &User) -> Result<&'static str, ApiError> {
    if !db::interests::onboarded(&state.db, user.id).await? {
        return Ok("/welcome");
    }
    Ok(if user.username.is_some() { "/" } else { "/account" })
}

/// Posted by the plain forms on `/signin`, so both work before the wasm has
/// loaded.
#[derive(Deserialize)]
struct PasswordForm {
    email: String,
    password: String,
}

/// Back to the sign-in page with one of the fixed error messages.
pub(super) fn back_to_signin(err: AuthError) -> Redirect {
    Redirect::to(&format!("/signin?error={}", err.slug()))
}

/// Back to the sign-up page, likewise.
fn back_to_signup(err: AuthError) -> Redirect {
    Redirect::to(&format!("/signup?error={}", err.slug()))
}

async fn register(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<PasswordForm>,
) -> Result<(CookieJar, Redirect), ApiError> {
    let email = form.email.trim();
    if let Err(err) = auth::check_email(email).and(auth::check_password(&form.password)) {
        return Ok((jar, back_to_signup(err)));
    }

    let hash = password::hash(form.password).await?;
    let Some(user) = db::passwords::create_user(&state.db, email, &hash).await? else {
        return Ok((jar, back_to_signup(AuthError::EmailTaken)));
    };
    // The account exists either way; a link that failed can be resent from
    // the account page.
    if let Err(err) = verification::send_link(&state, &user).await {
        tracing::error!(user_id = %user.id, "storing a verification link failed: {err}");
    }
    let source = signup_source::tag(&jar);
    signup_alerts::send(&state, &user, signup_alerts::Method::Password, source.as_deref());

    // Signed up to connect an app: back to that, and onboarding next time.
    finish_sign_in(&state, jar, &user, "signed up with a password").await
}

#[derive(Deserialize)]
struct VerifyParams {
    token: Option<String>,
}

/// The link in a verification email. Works signed in or out (it may be
/// opened on another device). When it worked, it lands on `/welcome`, which
/// says so and carries on with onboarding (or signs them in first);
/// a dead link lands on the account page, where a new one can be sent.
async fn verify(State(state): State<AppState>, Query(params): Query<VerifyParams>) -> Result<Redirect, ApiError> {
    let token = params.token.unwrap_or_default();
    let notice = match db::email_verifications::consume(&state.db, &session::hash_token(&token)).await? {
        Some(user) => {
            tracing::info!(user_id = %user.id, "verified email");
            EmailNotice::Verified
        }
        None => EmailNotice::LinkDead,
    };
    Ok(Redirect::to(&match notice {
        EmailNotice::Verified => format!("/welcome?notice={}", notice.slug()),
        _ => format!("/account/info?notice={}", notice.slug()),
    }))
}

#[derive(Deserialize)]
struct ForgotForm {
    email: String,
}

/// The "Forgot password?" form. Always lands on the same "check your inbox"
/// page, so it can't be used to find out who has an account.
async fn forgot_password(State(state): State<AppState>, Form(form): Form<ForgotForm>) -> Result<Redirect, ApiError> {
    let sent = Redirect::to("/forgot?sent=1");
    let email = form.email.trim();
    if auth::check_email(email).is_err() {
        return Ok(sent);
    }
    // Suspended accounts get nothing; a reset can't sign them back in.
    let user = db::password_resets::find_user_by_email(&state.db, email).await?;
    if let Some(user) = user.filter(|user| user.suspended_at.is_none()) {
        reset::send_link(&state, &user).await?;
    }
    Ok(sent)
}

#[derive(Deserialize)]
struct ResetForm {
    token: String,
    password: String,
    confirm: String,
}

/// The form on the page a reset link opens. Sets the new password, signs out
/// every session (see `db::password_resets::consume`), and signs this browser
/// in.
async fn reset_password(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<ResetForm>,
) -> Result<(CookieJar, Redirect), ApiError> {
    let token = form.token.trim();
    // Ours are 43 characters of URL-safe base64; anything else can't be live,
    // and must not be echoed into the redirect below.
    let well_formed = token.len() <= 64 && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !well_formed {
        return Ok((jar, Redirect::to(&format!("/reset?error={}", ResetError::LinkDead.slug()))));
    }
    let problem = if auth::check_password(&form.password).is_err() {
        Some(ResetError::BadPassword)
    } else if form.password != form.confirm {
        Some(ResetError::Mismatch)
    } else {
        None
    };
    if let Some(problem) = problem {
        // Back to the form with the token, which is still unused.
        let back = format!("/reset?token={token}&error={}", problem.slug());
        return Ok((jar, Redirect::to(&back)));
    }

    let hash = password::hash(form.password).await?;
    let token_hash = session::hash_token(token);
    let Some(user) = db::password_resets::consume(&state.db, &token_hash, &hash).await? else {
        return Ok((jar, Redirect::to(&format!("/reset?error={}", ResetError::LinkDead.slug()))));
    };
    // Like any sign-in, goes back to an app being connected: someone who
    // forgot their password partway through connecting one carries on.
    finish_sign_in(&state, jar, &user, "reset password").await
}

async fn login(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<PasswordForm>,
) -> Result<(CookieJar, Redirect), ApiError> {
    // No minimum here: that's a sign-up rule, and it may change. The maximum
    // caps the hashing work an attempt can ask for.
    if form.password.chars().count() > PASSWORD_MAX_CHARS {
        return Ok((jar, back_to_signin(AuthError::Invalid)));
    }

    // Unknown emails and Google-only accounts still pay for a hash check (see
    // `password::verify`), and all failures look alike.
    let credentials = db::passwords::find_by_email(&state.db, form.email.trim()).await?;
    let (user_id, hash) = credentials.map(|c| (c.user_id, c.hash)).unzip();
    let matches = password::verify(form.password, hash).await?;
    let (true, Some(user_id)) = (matches, user_id) else {
        return Ok((jar, back_to_signin(AuthError::Invalid)));
    };
    // Deleted since the password check: as if it never existed.
    let Some(user) = db::users::find_by_id(&state.db, user_id).await? else {
        return Ok((jar, back_to_signin(AuthError::Invalid)));
    };
    // Only said after the right password, so it doesn't reveal accounts.
    if user.suspended_at.is_some() {
        return Ok((jar, back_to_signin(AuthError::Suspended)));
    }

    finish_sign_in(&state, jar, &user, "signed in with a password").await
}

/// Posted by a plain form, so sign-out works before the wasm has loaded;
/// lands back on the homepage.
async fn logout(State(state): State<AppState>, jar: CookieJar) -> Result<(CookieJar, Redirect), ApiError> {
    if let Some(cookie) = jar.get(SESSION_COOKIE) {
        db::sessions::delete(&state.db, &session::hash_token(cookie.value())).await?;
    }
    Ok((jar.remove(session::clear_session_cookie()), Redirect::to("/")))
}
