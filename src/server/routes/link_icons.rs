//! Serving the icons of sites linked from profiles (see
//! `server::link_icons`, which looks them up).

use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};

use crate::{
    models::user::is_link_domain,
    server::{error::ApiError, link_icons, routes::image_response_cached, state::AppState},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/link-icons/{domain}", get(serve))
}

/// The same file the page uses for links without an icon. Ours, so it's
/// served as SVG; other sites' icons never are.
const LINK_GLYPH: &[u8] = include_bytes!("../../../assets/icons/link.svg");

/// 404 for sites nobody links to. Sites without an icon get the generic
/// link glyph rather than a 404: an image that fails before the wasm has
/// loaded can't be swapped for it in the page.
async fn serve(State(state): State<AppState>, Path(domain): Path<String>) -> Result<Response, ApiError> {
    if !is_link_domain(&domain) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such site"));
    }
    match link_icons::icon(&state, &domain).await? {
        // A day: icons do change now and then, and the URL stays the same.
        Some(icon) => Ok(image_response_cached(&icon.content_type, icon.data, "public, max-age=86400")),
        // An hour, so an icon found later shows up soon after.
        None => Ok(glyph_response()),
    }
}

fn glyph_response() -> Response {
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("image/svg+xml")),
        (header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=3600")),
        (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox")),
    ];
    (headers, LINK_GLYPH).into_response()
}
