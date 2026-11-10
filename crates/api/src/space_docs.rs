//! Space documents (`models::space_doc`): what the server does to one
//! that an app can't do on its own copy, the way MCP's file tools do it
//! (`actions::space_docs`). Edits, new documents, moves and the trash go
//! with the board's sync (`api::sync`), so they work offline.

use dioxus::prelude::*;
use uuid::Uuid;

use models::space_doc::{DocAction, Version, VersionView};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    state::AppState,
};

/// Does `action` to a document: deleting it for good, copying it (the
/// copy's id), or putting an old version back.
#[post("/api/boards/{board}/space-docs/{doc}/action", user: BoardUser, state: Extension<AppState>)]
pub async fn doc_action(board: Uuid, doc: Uuid, action: DocAction) -> Result<Option<Uuid>, HttpError> {
    let actor = Actor::app(&state, &user);
    Ok(match action {
        DocAction::Delete => {
            actions::space_docs::delete(&actor, board, doc).await?;
            None
        }
        DocAction::Duplicate { into } => Some(actions::space_docs::duplicate(&actor, board, doc, into).await?),
        DocAction::RestoreVersion(version) => {
            actions::space_docs::restore_version(&actor, board, doc, version).await?;
            None
        }
    })
}

/// A document's history, newest first.
#[get("/api/boards/{board}/space-docs/{doc}/versions", user: BoardUser, state: Extension<AppState>)]
pub async fn doc_versions(board: Uuid, doc: Uuid) -> Result<Vec<Version>, HttpError> {
    Ok(actions::space_docs::versions(&Actor::app(&state, &user), board, doc).await?)
}

/// A document as it read at one version of its history, and at the one
/// before.
#[get("/api/boards/{board}/space-docs/{doc}/versions/{version}", user: BoardUser, state: Extension<AppState>)]
pub async fn doc_version(board: Uuid, doc: Uuid, version: Uuid) -> Result<VersionView, HttpError> {
    let (version, value, before) =
        actions::space_docs::at_version(&Actor::app(&state, &user), board, doc, version).await?;
    Ok(VersionView { version, value, before })
}
