//! Signing in, or up, from an invite (`/invite/<code>`, `ui::pages::invite`)
//! and landing back on it to join: plain links, so they work before the
//! wasm has loaded. They leave the invite's address in the cookie the
//! sign-in routes already go back to (`oauth::RETURN_COOKIE`, read by
//! `oauth::take_return`).

use axum::{
    Router,
    extract::{Path, State},
    response::Redirect,
    routing::get,
};
use axum_extra::extract::CookieJar;
use models::invite::is_code;

use crate::{auth::session, invites, oauth::RETURN_COOKIE, state::AppState};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/invites/{code}/sign-in", get(sign_in)).route("/api/invites/{code}/sign-up", get(sign_up))
}

async fn sign_in(state: State<AppState>, jar: CookieJar, Path(code): Path<String>) -> (CookieJar, Redirect) {
    come_back(&state, jar, &code, "/signin")
}

async fn sign_up(state: State<AppState>, jar: CookieJar, Path(code): Path<String>) -> (CookieJar, Redirect) {
    come_back(&state, jar, &code, "/signup")
}

/// To `to`, remembering to come back to the invite after. A code that
/// can't be one is forgotten, and it's just `to`.
fn come_back(state: &AppState, jar: CookieJar, code: &str, to: &str) -> (CookieJar, Redirect) {
    if !is_code(code) {
        return (jar, Redirect::to(to));
    }
    // Long enough to sign up and come back; not for good.
    let cookie =
        session::app_cookie(RETURN_COOKIE, invites::path(code), "/", time::Duration::hours(1), state.secure_cookies);
    (jar.add(cookie), Redirect::to(to))
}
