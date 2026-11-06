//! LaTeX documents' files, for whoever may read the document
//! (`actions::latex`):
//!
//! - `/api/boards/{board}/latex/{doc}/pdf`: the last compile's PDF, shown
//!   in the page's PDF pane; `?download` names it after the document for
//!   saving. pdf.js fetches it, so it comes through the app, not as a
//!   redirect to R2 (which would need CORS on the bucket).
//! - `/api/boards/{board}/latex/{doc}/raw?path=…`: one of its files as it
//!   is, for previews of figures and for downloads: text from here, the
//!   rest from the file store (`files::FileStore::serve`). Only raster
//!   pictures and PDFs are shown in the page; anything else downloads, so
//!   nothing uploaded runs as the site.
//!
//! Plain routes rather than server functions, since they answer files.

use std::collections::HashMap;

use axum::{
    Router,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use uuid::Uuid;

use crate::{
    actions::{self, ActionError, Actor},
    auth::session::BoardUser,
    db::latex::Stored,
    error::ApiError,
    files::{Access, Serve},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/boards/{board}/latex/{doc}/pdf", get(pdf))
        .route("/api/boards/{board}/latex/{doc}/raw", get(raw))
}

async fn pdf(
    State(state): State<AppState>,
    user: BoardUser,
    Path((board, doc)): Path<(Uuid, Uuid)>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let actor = Actor::checking(&state, user.0.id);
    let found = actions::latex::get(&actor, board, doc).await.map_err(refused)?;
    let pdf = actions::latex::pdf(&actor, board, doc).await.map_err(refused)?;
    let disposition =
        if query.contains_key("download") { super::pdf::attachment(&found.title) } else { "inline".to_owned() };
    Ok(file(pdf, "application/pdf", &disposition))
}

async fn raw(
    State(state): State<AppState>,
    user: BoardUser,
    Path((board, doc)): Path<(Uuid, Uuid)>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let path = query.get("path").ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "which file?"))?;
    let actor = Actor::checking(&state, user.0.id);
    let stored = actions::latex::read_stored(&actor, board, doc, path).await.map_err(refused)?;
    let name = path.rsplit('/').next().unwrap_or(path);
    match stored {
        Stored::Text(text) => Ok(file(text.into_bytes(), "text/plain; charset=utf-8", &download_name(name))),
        Stored::Object { key, .. } => {
            let (kind, inline) = shown_as(name);
            let disposition = if inline { "inline".to_owned() } else { download_name(name) };
            // The same path can be written over, so it's checked each time.
            let how = Serve {
                content_type: kind,
                disposition: Some(&disposition),
                access: Access::Private,
                same_object: false,
            };
            state.files.serve(&key, &how).await
        }
    }
}

/// The content type a file is served as, and whether the page may show it.
fn shown_as(name: &str) -> (&'static str, bool) {
    let ext = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => ("image/png", true),
        "jpg" | "jpeg" => ("image/jpeg", true),
        "gif" => ("image/gif", true),
        "webp" => ("image/webp", true),
        "pdf" => ("application/pdf", true),
        _ => ("application/octet-stream", false),
    }
}

/// `Content-Disposition` for saving a file as `name`.
fn download_name(name: &str) -> String {
    let ascii: String =
        name.chars().map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' { c } else { '_' }).collect();
    format!("attachment; filename=\"{ascii}\"")
}

fn file(bytes: Vec<u8>, kind: &'static str, disposition: &str) -> Response {
    let disposition = HeaderValue::from_str(disposition).unwrap_or_else(|_| HeaderValue::from_static("attachment"));
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static(kind)),
        (header::CONTENT_DISPOSITION, disposition),
        (header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache")),
        (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        // Opened on its own, it can't run anything as the site.
        (
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("sandbox; default-src 'none'; img-src 'self'; style-src 'unsafe-inline'"),
        ),
    ];
    (headers, bytes).into_response()
}

fn refused(err: ActionError) -> ApiError {
    match err {
        ActionError::NotFound(_) | ActionError::BadRequest(_) => ApiError::new(StatusCode::NOT_FOUND, "no such file"),
        ActionError::Forbidden(_) => ApiError::new(StatusCode::FORBIDDEN, "you can't see this document"),
        ActionError::TooMany(_) => ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too many requests; try again later"),
        ActionError::Internal(err) => err.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_and_pdfs_show_in_the_page() {
        assert_eq!(shown_as("fig.PNG"), ("image/png", true));
        assert_eq!(shown_as("plot.pdf"), ("application/pdf", true));
        assert_eq!(shown_as("logo.svg"), ("application/octet-stream", false));
        assert_eq!(shown_as("x.html"), ("application/octet-stream", false));
        assert_eq!(download_name("a \"b\".svg"), "attachment; filename=\"a__b_.svg\"");
    }
}
