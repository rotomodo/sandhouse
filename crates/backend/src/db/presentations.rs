//! Slide spaces' presentations (see `models::slides`), which are space
//! documents (`db::space_docs`, `models::slides::PRESENTATION`): those in
//! the trash. Callers check the person is on the board (see
//! `actions::slides`).

use sqlx::{PgPool, types::Uuid};

use super::space_docs;
use models::slides::{PRESENTATION, TrashedPresentation};

/// The presentations in the board's trash, most recently trashed first.
/// Not those in a space that's in the trash: they're in it with their
/// space. Nor those in someone else's private space.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedPresentation>> {
    let trashed = space_docs::trashed(db, board, &PRESENTATION, viewer).await?;
    Ok(trashed
        .into_iter()
        .map(|presentation| TrashedPresentation {
            id: presentation.id,
            space_id: presentation.space,
            space_title: presentation.space_title,
            title: presentation.title,
            trashed_at: presentation.trashed_at,
            trashed_by: presentation.trashed_by,
        })
        .collect())
}
