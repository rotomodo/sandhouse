//! Serving the icons of sites linked from profiles (see
//! `backend::link_icons`, which looks them up).

use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::Response,
    routing::get,
};

use crate::{
    error::ApiError,
    link_icons,
    routes::{SANDBOXED_PICTURE, file_response, image_response_cached, with_header},
    state::AppState,
};
use models::user::is_link_domain;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/link-icons/{domain}", get(serve))
}

/// The same file the page uses for links without an icon. Ours, so it's
/// served as SVG; other sites' icons never are.
const LINK_GLYPH: &[u8] = include_bytes!("../../../ui/assets/icons/link.svg");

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
    let response = file_response(
        LINK_GLYPH,
        HeaderValue::from_static("image/svg+xml"),
        HeaderValue::from_static("public, max-age=3600"),
    );
    with_header(response, header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(SANDBOXED_PICTURE))
}
