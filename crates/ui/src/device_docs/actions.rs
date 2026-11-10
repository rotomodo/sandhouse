//! What only the server does to a document (`api::space_docs`): deleting
//! it for good and copying it, online only, with this device's copy
//! following straight after (moves and the trash are the device's own:
//! `DeviceDocs::place`, `trash`).

use dioxus::prelude::*;
use uuid::Uuid;

use models::space_doc::DocAction;

use super::DeviceDocs;

impl DeviceDocs {
    /// Deletes document `id`, in the trash, for good.
    pub async fn delete(self, board: Uuid, id: Uuid) -> Result<(), HttpError> {
        api::space_docs::doc_action(board, id, DocAction::Delete).await?;
        self.refresh(board);
        Ok(())
    }

    /// Copies document `id` beside itself, or `into` another parent (a
    /// quiz into another deck): the copy's id.
    pub async fn duplicate(self, board: Uuid, id: Uuid, into: Option<Uuid>) -> Result<Uuid, HttpError> {
        let copy = api::space_docs::doc_action(board, id, DocAction::Duplicate { into }).await?;
        self.refresh(board);
        copy.ok_or_else(|| HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "no copy came back"))
    }
}
