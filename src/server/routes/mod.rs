//! Plain axum routes, for the endpoints that aren't server functions: the
//! container healthcheck (needs a real 503), the sign-in redirects and forms,
//! `/` (a redirect to your last board or Discover), avatar uploads, and
//! serving uploaded images (post and board pictures) and link icons, and
//! the MCP endpoint (`server::mcp`) and OAuth for its clients
//! (`server::oauth`), `robots.txt` and the sitemap for search engines, and
//! the logo mail apps show next to our emails (`/bimi.svg`).
use axum::{
    Router,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::get,
};

use crate::server::state::AppState;

pub mod account;
pub mod auth;
pub mod board_images;
pub mod card_images;
pub mod health;
pub mod home;
pub mod link_icons;
pub mod post_images;
pub mod seo;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(home::home))
        .route("/api/health", get(health::health))
        .route("/robots.txt", get(seo::robots))
        .route("/sitemap.xml", get(seo::sitemap))
        .route("/bimi.svg", get(bimi_logo))
        .nest("/api/auth", auth::router())
        .merge(account::router())
        .merge(post_images::router())
        .merge(board_images::router())
        .merge(card_images::router())
        .merge(link_icons::router())
        .merge(crate::server::mcp::router())
        .merge(crate::server::oauth::router())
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
    (headers, include_str!("../../../assets/icons/bimi.svg")).into_response()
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
