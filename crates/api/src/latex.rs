//! LaTeX spaces: their uploaded files, compiling, trashing, and the
//! space's library of references, through `actions::latex` (which MCP uses
//! too). A document's title, main file and text files are the document's
//! (`LATEX`), changed on the device and pushed with the board's other
//! changes (`api::sync`).
//!
//! The compiled PDF and uploaded files are served by plain routes
//! (`backend::routes::latex`), since they answer files.

use dioxus::{fullstack::FileStream, prelude::*};
use uuid::Uuid;

use models::latex::{Build, FoundRef, LatexDoc, LatexDocSummary, LatexRef};

#[cfg(feature = "server")]
use crate::boards::ensure_in;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db::{self, spaces::Holder},
    error::{Found, OrInternal},
    images,
    state::AppState,
};
#[cfg(feature = "server")]
use models::{board::Permission, latex::MAX_UPLOAD};

/// The documents in a LaTeX space.
#[get("/api/boards/{board}/spaces/{space}/latex", user: BoardUser, state: Extension<AppState>)]
pub async fn list_latex_docs(board: Uuid, space: Uuid) -> Result<Vec<LatexDocSummary>, HttpError> {
    Ok(actions::latex::list(&Actor::app(&state, &user), board, space).await?)
}

/// A document: its files (not what's in them) and its last compile.
#[get("/api/boards/{board}/latex/{doc}", user: BoardUser, state: Extension<AppState>)]
pub async fn get_latex_doc(board: Uuid, doc: Uuid) -> Result<LatexDoc, HttpError> {
    Ok(actions::latex::get(&Actor::app(&state, &user), board, doc).await?)
}

#[post("/api/boards/{board}/latex/{doc}/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trash_latex_doc(board: Uuid, doc: Uuid) -> Result<(), HttpError> {
    Ok(actions::latex::trash(&Actor::app(&state, &user), board, doc).await?)
}

#[post("/api/boards/{board}/latex/{doc}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_latex_doc(board: Uuid, doc: Uuid) -> Result<(), HttpError> {
    Ok(actions::latex::restore(&Actor::app(&state, &user), board, doc).await?)
}

/// Deletes a document in the trash for good, with its files.
#[post("/api/boards/{board}/latex/{doc}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_latex_doc(board: Uuid, doc: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::LatexDoc(doc), Some(Permission::Delete)).await?;
    db::latex::delete(&state.db, board, doc).await.found_or("no such document in the trash")
}

/// Uploads a file (a figure, a font, a .bib or .cls to use) to `path`,
/// over whatever's there. Returns the path as kept.
#[post("/api/boards/{board}/latex/{doc}/upload?path", user: BoardUser, state: Extension<AppState>)]
pub async fn upload_latex_file(board: Uuid, doc: Uuid, path: String, file: FileStream) -> Result<String, HttpError> {
    let bytes = images::read_upload(file, MAX_UPLOAD).await?;
    Ok(actions::latex::write_file(&Actor::app(&state, &user), board, doc, &path, bytes).await?)
}

/// Moves (renames) a file. Returns its new path as kept.
#[post("/api/boards/{board}/latex/{doc}/files/move", user: BoardUser, state: Extension<AppState>)]
pub async fn move_latex_file(board: Uuid, doc: Uuid, from: String, to: String) -> Result<String, HttpError> {
    Ok(actions::latex::rename_file(&Actor::app(&state, &user), board, doc, &from, &to).await?)
}

#[post("/api/boards/{board}/latex/{doc}/files/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_latex_file(board: Uuid, doc: Uuid, path: String) -> Result<(), HttpError> {
    Ok(actions::latex::delete_file(&Actor::app(&state, &user), board, doc, &path).await?)
}

/// Compiles the document as it is now, and returns how it went; the PDF
/// is then at `/api/boards/{board}/latex/{doc}/pdf`.
#[post("/api/boards/{board}/latex/{doc}/compile", user: BoardUser, state: Extension<AppState>)]
pub async fn compile_latex_doc(board: Uuid, doc: Uuid) -> Result<Build, HttpError> {
    Ok(actions::latex::compile(&Actor::app(&state, &user), board, doc).await?)
}

/// A LaTeX space's library of references.
#[get("/api/boards/{board}/spaces/{space}/references", user: BoardUser, state: Extension<AppState>)]
pub async fn latex_refs(board: Uuid, space: Uuid) -> Result<Vec<LatexRef>, HttpError> {
    Ok(actions::latex::refs(&Actor::app(&state, &user), board, space).await?)
}

/// Looks up a DOI or arXiv id, or searches by title, for references to add.
#[post("/api/boards/{board}/spaces/{space}/references/find", user: BoardUser, state: Extension<AppState>)]
pub async fn find_latex_refs(board: Uuid, space: Uuid, query: String) -> Result<Vec<FoundRef>, HttpError> {
    Ok(actions::latex::find_refs(&Actor::app(&state, &user), board, space, &query).await?)
}

/// Adds BibTeX (pasted, or as a lookup found it) to the library; a key it
/// has already gets a letter after it. Returns what was added.
#[post("/api/boards/{board}/spaces/{space}/references", user: BoardUser, state: Extension<AppState>)]
pub async fn add_latex_refs(board: Uuid, space: Uuid, bibtex: String) -> Result<Vec<LatexRef>, HttpError> {
    Ok(actions::latex::add_refs(&Actor::app(&state, &user), board, space, &bibtex, false).await?)
}

#[post("/api/boards/{board}/spaces/{space}/references/{reference}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn remove_latex_ref(board: Uuid, space: Uuid, reference: Uuid) -> Result<(), HttpError> {
    Ok(actions::latex::remove_ref(&Actor::app(&state, &user), board, space, reference).await?)
}

/// The documents in the board's trash.
#[get("/api/boards/{board}/latex-trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trashed_latex_docs(board: Uuid) -> Result<Vec<models::latex::TrashedLatexDoc>, HttpError> {
    crate::boards::ensure_member(&state, board, user.0.id).await?;
    db::latex::trashed(&state.db, board, user.0.id).await.or_internal()
}
