//! Plain axum routes, for the endpoints that aren't server functions: the
//! container healthcheck (needs a real 503), the sign-in redirects and forms,
//! avatar uploads, and serving uploaded images (post and board pictures),
//! files sent in channels (`channel_files`) and link icons, and the MCP endpoint (`backend::mcp`) and OAuth for its
//! clients (`backend::oauth`), the logo mail apps show next to our
//! emails (`/bimi.svg`), pages exported to PDF (`pdf`), and LaTeX
//! documents' compiled PDFs and files (`latex`).
//!
//! `/`, `robots.txt` and the sitemap are the app's (src/site), since they
//! need the UI's router to know its addresses.
use axum::{
    Router,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::get,
};

use crate::state::AppState;

pub mod account;
pub mod apple;
pub mod auth;
pub mod board_images;
pub mod card_images;
pub mod channel_files;
pub mod health;
pub mod latex;
pub mod link_icons;
pub mod pdf;
pub mod post_images;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/health", get(health::health))
        .route("/bimi.svg", get(bimi_logo))
        .nest("/api/auth", auth::router())
        .merge(account::router())
        .merge(post_images::router())
        .merge(board_images::router())
        .merge(card_images::router())
        .merge(channel_files::router())
        .merge(link_icons::router())
        .merge(pdf::router())
        .merge(latex::router())
        .merge(crate::mcp::router())
        .merge(crate::oauth::router())
}

/// The logo mail apps show beside our emails, found through the
/// `default._bimi` DNS record. BIMI wants SVG Tiny PS at a fixed address,
/// which `asset!` (hashed names) can't give: square, a solid background, a
/// `<title>`, no `<style>`. So it's its own file, not `logo.svg`.
async fn bimi_logo() -> Response {
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("image/svg+xml")),
        (header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400")),
        (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    ];
    (headers, include_str!("../../../ui/assets/icons/bimi.svg")).into_response()
}

/// An image we stored (see `server::images`). Its URL never serves other
/// bytes, so it can be cached for good.
fn image_response(content_type: &str, data: Vec<u8>) -> Response {
    image_response_cached(content_type, data, "public, max-age=31536000, immutable")
}

/// `image_response` for an image whose URL may serve a newer one later.
fn image_response_cached(content_type: &str, data: Vec<u8>, cache_control: &'static str) -> Response {
    // Stored by us, so only ever these two.
    let content_type = if content_type == "image/png" { "image/png" } else { "image/jpeg" };
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
        (header::CACHE_CONTROL, HeaderValue::from_static(cache_control)),
        (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox")),
    ];
    (headers, data).into_response()
}
