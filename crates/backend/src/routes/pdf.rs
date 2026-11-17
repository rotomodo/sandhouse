//! Export to PDF: a page as a file to download (the button at the top of
//! pages and wiki pages). The same checks as reading the page; the PDF
//! itself comes from the PDF service (`crate::pdf`).
//!
//! - `/api/boards/{board}/pages/{page}/pdf`: a board's page, for whoever
//!   may read it there. A wiki page's `[[links]]` go to the wiki's pages.
//! - `/api/wikis/{space}/pages/{page}/pdf`: a public wiki's page, for
//!   anyone, without who wrote it (as `api::pages::public_wiki_page`).
//!
//! Plain routes rather than server functions, since they answer a file.

use std::collections::HashMap;

use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{StreamExt, stream};
use uuid::Uuid;

use crate::{
    actions::{ActionError, Actor, Need},
    auth::session::BoardUser,
    db::{self, spaces::Holder},
    error::ApiError,
    pdf::PdfError,
    state::AppState,
};
use models::{
    item::{self, ItemKind, ItemRef},
    page::Page,
    pdf::{MAX_UPLOADS, MAX_UPLOADS_BYTES, PdfItemLink, PdfRequest, PdfUpload},
    study, wiki,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/boards/{board}/pages/{page}/pdf", get(board_page))
        .route("/api/wikis/{space}/pages/{page}/pdf", get(public_wiki_page))
}

async fn board_page(
    State(state): State<AppState>,
    user: BoardUser,
    Path((board, page)): Path<(Uuid, Uuid)>,
) -> Result<Response, ApiError> {
    Actor::checking(&state, user.0.id).within(board, Holder::Page(page), Need::Read).await.map_err(refused)?;
    let page = db::pages::find(&state.db, board, page).await?.ok_or_else(no_such_page)?;
    let wiki_links = match db::spaces::find(&state.db, board, page.space_id).await? {
        Some((space, _)) if space.kind.reads_as_wiki() => {
            let pages = db::pages::in_space(&state.db, space.id).await?;
            Some(wiki::link_table(&pages, |linked| state.url(&(state.site.wiki_page)(board, linked.id))))
        }
        _ => None,
    };
    let byline = match &page.updated_by {
        Some(user) => format!("Edited {} by {}", day(&page), user.display_name()),
        None => format!("Edited {}", day(&page)),
    };
    let items = item_links(&state, &page, false).await?;
    pdf(&state, &page, byline, wiki_links, items, Some(user.0.id)).await
}

async fn public_wiki_page(
    State(state): State<AppState>,
    Path((space, page)): Path<(Uuid, Uuid)>,
) -> Result<Response, ApiError> {
    let wiki = db::spaces::public_wiki(&state.db, space).await?.ok_or_else(no_such_page)?;
    let page = db::pages::find(&state.db, wiki.space.board_id, page)
        .await?
        // Only the wiki's pages out of the trash.
        .filter(|page| page.space_id == space && page.trashed_at.is_none())
        .filter(|page| wiki.pages.iter().any(|listed| listed.id == page.id))
        .ok_or_else(no_such_page)?;
    let links = wiki::link_table(&wiki.pages, |linked| state.url(&(state.site.public_wiki_page)(space, linked.id)));
    // As the public page says it: a date, and not who wrote it.
    let byline = format!("Last updated {}", day(&page));
    let items = item_links(&state, &page, true).await?;
    pdf(&state, &page, byline, Some(links), items, None).await
}

/// Where the page's links to other things go, as they show on screen to
/// its readers: on its board, or (`public`) for anyone.
async fn item_links(state: &AppState, page: &Page, public: bool) -> Result<Vec<PdfItemLink>, ApiError> {
    let refs = item::refs_in(&page.body);
    if refs.is_empty() {
        return Ok(Vec::new());
    }
    let Some(source) = db::items::find(&state.db, ItemRef::new(ItemKind::Page, page.id)).await? else {
        return Ok(Vec::new());
    };
    // Embeds print as links to what they show, for now.
    let linked = db::items::resolve(&state.db, &source, &refs, &[]).await?;
    Ok(linked
        .into_iter()
        .map(|linked| PdfItemLink {
            href: linked.item.href(),
            target: linked.target.map(|target| {
                // Something public on another board: its public page,
                // since the reader may not be on that board.
                let public = public || target.board_id != page.board_id;
                (target.shown_title().to_owned(), state.url(&(state.site.item)(&target, public)))
            }),
        })
        .collect())
}

/// The pictures uploaded to boards that the page shows, as `viewer` sees
/// them on screen (`None`: anyone, on a public page), to send along: the
/// PDF service can't fetch them itself. One that can't be read, or past
/// the limits, shows as its name.
async fn uploads(state: &AppState, body: &str, viewer: Option<Uuid>) -> Vec<PdfUpload> {
    let ids: Vec<Uuid> = study::card_images_in(body).into_iter().take(MAX_UPLOADS).collect();
    // Which they may see, and where each is, in one query.
    let mut objects: HashMap<Uuid, String> = match db::study::card_image_objects(&state.db, &ids, viewer).await {
        Ok(objects) => objects.into_iter().collect(),
        Err(err) => {
            tracing::warn!(%err, "couldn't look up the pictures for a PDF");
            HashMap::new()
        }
    };
    // In the order the page shows them.
    let shown: Vec<(Uuid, String)> = ids.into_iter().filter_map(|id| Some((id, objects.remove(&id)?))).collect();
    let found: Vec<(Uuid, Vec<u8>)> = stream::iter(shown)
        .map(|(id, key)| async move {
            match state.files.get(&key).await {
                Ok(data) => data.map(|data| (id, data)),
                Err(err) => {
                    tracing::warn!(%id, %err, "couldn't read a picture for a PDF");
                    None
                }
            }
        })
        .buffered(6)
        .filter_map(|found| async move { found })
        .collect()
        .await;
    let mut total = 0;
    found
        .into_iter()
        .filter(|(_, data)| {
            let fits = total + data.len() <= MAX_UPLOADS_BYTES;
            if fits {
                total += data.len();
            }
            fits
        })
        .map(|(id, data)| PdfUpload { url: study::card_image_url(id), data: STANDARD.encode(data) })
        .collect()
}

async fn pdf(
    state: &AppState,
    page: &Page,
    byline: String,
    wiki_links: Option<Vec<(String, String)>>,
    item_links: Vec<PdfItemLink>,
    viewer: Option<Uuid>,
) -> Result<Response, ApiError> {
    let title = page.display_title().to_owned();
    // Set by LaTeX where it can; the service sets the rest.
    let equations = crate::equations::set(state, page.id, &page.body).await;
    let request = PdfRequest {
        title: title.clone(),
        byline,
        body: page.body.clone(),
        wiki_links,
        site: state.url(""),
        item_links,
        equations,
        uploads: uploads(state, &page.body, viewer).await,
    };
    let pdf = state.pdf.render(&request).await.map_err(|err| match err {
        PdfError::NotSetUp => ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "PDF export isn't set up on this server"),
        PdfError::Failed(err) => {
            tracing::error!(page = %page.id, %err, "PDF export failed");
            ApiError::new(StatusCode::BAD_GATEWAY, "couldn't make the PDF; try again in a moment")
        }
    })?;
    let disposition = HeaderValue::from_str(&attachment(&title)).map_err(|_| ApiError::internal())?;
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("application/pdf")),
        (header::CONTENT_DISPOSITION, disposition),
        // It's someone's page, as of now.
        (header::CACHE_CONTROL, HeaderValue::from_static("private, no-store")),
        (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    ];
    Ok((headers, pdf).into_response())
}

/// When it was last edited, as a date: the same wherever it's opened.
fn day(page: &Page) -> String {
    page.updated_at.format("%B %-d, %Y").to_string()
}

fn no_such_page() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no such page")
}

/// A failed access check, as the page itself would answer it.
fn refused(err: ActionError) -> ApiError {
    match err {
        ActionError::NotFound(_) | ActionError::BadRequest(_) => no_such_page(),
        ActionError::Forbidden(_) => ApiError::new(StatusCode::FORBIDDEN, "you can't see this page"),
        ActionError::TooMany(_) => ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too many requests; try again later"),
        ActionError::Internal(err) => err.into(),
    }
}

/// `Content-Disposition` for a download named after the page: plain ASCII
/// for old clients, the title itself (`filename*`, RFC 6266) for the rest.
pub(super) fn attachment(title: &str) -> String {
    let name: String =
        title
            .chars()
            .map(|c| {
                if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                    ' '
                } else {
                    c
                }
            })
            .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().take(Page::MAX_TITLE).collect();
    let name = if name.is_empty() { "Untitled".to_owned() } else { name };
    let ascii: String = name.chars().map(|c| if c.is_ascii() { c } else { '_' }).collect();
    let mut encoded = String::new();
    for byte in format!("{name}.pdf").bytes() {
        if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("attachment; filename=\"{ascii}.pdf\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use super::attachment;

    #[test]
    fn downloads_are_named_after_the_page() {
        assert_eq!(attachment("Notes"), r#"attachment; filename="Notes.pdf"; filename*=UTF-8''Notes.pdf"#);
        assert_eq!(
            attachment("Café: a/b \"q\""),
            r#"attachment; filename="Caf_ a b q.pdf"; filename*=UTF-8''Caf%C3%A9%20a%20b%20q.pdf"#
        );
        assert_eq!(attachment("  "), r#"attachment; filename="Untitled.pdf"; filename*=UTF-8''Untitled.pdf"#);
    }
}
