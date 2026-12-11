//! Plain axum routes, for the endpoints that aren't server functions: the
//! container healthcheck (needs a real 503) and `/isalive` (every
//! service's health, `isalive`), the sign-in redirects and forms (and
//! signing in from an invite, `invites`),
//! avatar uploads, serving uploaded files (`uploads`: post, board and card
//! pictures, files sent in channels; avatars are `account`'s) and link
//! icons, and the MCP endpoint (`backend::mcp`) and OAuth for its clients (`backend::oauth`), the logo mail apps show next to our
//! emails (`/bimi.svg`), pages exported to PDF (`pdf`), and LaTeX
//! documents' compiled PDFs and files (`latex`), and webhooks' addresses,
//! which other apps post chat messages to (`webhooks`), and unsubscribing
//! from emails (`email`).
//!
//! `/`, `robots.txt` and the sitemap are the app's (src/site), since they
//! need the UI's router to know its addresses.
use axum::{
    Router,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};

use crate::{actions::ActionError, error::ApiError, files, state::AppState};

pub mod account;
pub mod apple;
pub mod auth;
pub mod email;
pub mod health;
pub mod invites;
pub mod isalive;
pub mod latex;
pub mod link_icons;
pub mod pdf;
pub mod uploads;
pub mod webhooks;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/health", get(health::health))
        .merge(isalive::router())
        .route("/bimi.svg", get(bimi_logo))
        .nest("/api/auth", auth::router())
        .merge(account::router())
        .merge(email::router())
        .merge(invites::router())
        .merge(uploads::router())
        .merge(link_icons::router())
        .merge(pdf::router())
        .merge(latex::router())
        .merge(webhooks::router())
        .merge(crate::mcp::router())
        .merge(crate::oauth::router())
}

/// The logo mail apps show beside our emails, found through the
/// `default._bimi` DNS record. BIMI wants SVG Tiny PS at a fixed address,
/// which `asset!` (hashed names) can't give: square, a solid background, a
/// `<title>`, no `<style>`. So it's its own file, not `logo.svg`.
async fn bimi_logo() -> Response {
    let logo = include_str!("../../../ui/assets/icons/bimi.svg");
    file_response(logo, HeaderValue::from_static("image/svg+xml"), HeaderValue::from_static("public, max-age=86400"))
}

/// The `Content-Security-Policy` of a file people uploaded or made: opened
/// on its own, it can't run anything as the site.
pub const SANDBOXED: &str = "sandbox; default-src 'none'; img-src 'self'; style-src 'unsafe-inline'";

/// And of a picture we redrew or drew ourselves (link icons).
const SANDBOXED_PICTURE: &str = "default-src 'none'; sandbox";

/// A file answered from here, with the headers every one has: its type,
/// how long it may be kept, and never sniffed as anything else. Add the
/// rest to it (`with_header`).
pub fn file_response(body: impl IntoResponse, content_type: HeaderValue, cache_control: HeaderValue) -> Response {
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, content_type);
    headers.insert(header::CACHE_CONTROL, cache_control);
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

/// `response` with `name` set to `value`.
pub fn with_header(mut response: Response, name: header::HeaderName, value: HeaderValue) -> Response {
    response.headers_mut().insert(name, value);
    response
}

/// An image we keep in Postgres and redrew (see `images`): link icons,
/// small enough to stay there. Uploads are objects (`files`).
fn image_response_cached(content_type: &str, data: Vec<u8>, cache_control: &'static str) -> Response {
    let content_type = HeaderValue::from_static(files::picture_type(content_type));
    let response = file_response(data, content_type, HeaderValue::from_static(cache_control));
    with_header(response, header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(SANDBOXED_PICTURE))
}

/// A failed access check on a file route, as reading the thing itself
/// would answer it: `missing` for something that isn't there (or a bad
/// request for it), `forbidden` for something the asker can't see.
fn refused(err: ActionError, missing: &'static str, forbidden: &'static str) -> ApiError {
    match err {
        ActionError::NotFound(_) | ActionError::BadRequest(_) => ApiError::new(StatusCode::NOT_FOUND, missing),
        ActionError::Forbidden(_) => ApiError::new(StatusCode::FORBIDDEN, forbidden),
        ActionError::TooMany(_) => ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too many requests; try again later"),
        ActionError::Internal(err) => err.into(),
    }
}
