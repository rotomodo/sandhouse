//! Slide spaces' presentations (see `models::slides`), which are space
//! documents (`db::space_docs`, `models::slides::PRESENTATION`). Callers
//! check the person is on the board and may do what they ask (see
//! `actions::slides`); presentations are found by board and id, so one
//! board's can't be reached through another's.
//!
//! The editor saves a presentation whole, from the version it started from
//! (`save`), and the server merges it with what others changed since. One
//! in the trash (or in a space that is) can't be changed; it can still be
//! opened, put back or deleted for good.

use sqlx::{PgPool, types::Uuid};

use super::space_docs::{self, Saved as Kept};
use models::{
    slides::{PRESENTATION, Presentation, PresentationFile, PresentationSummary, Saved, SlideDoc, TrashedPresentation},
    space_doc::Kind,
};

fn file(value: serde_json::Value) -> sqlx::Result<PresentationFile> {
    serde_json::from_value(value).map_err(|err| sqlx::Error::Decode(err.into()))
}

/// The presentations in a slide space, but those in the trash, oldest
/// first. Empty if the space isn't one of the board's.
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<PresentationSummary>> {
    space_docs::of_kind(db, board, space, &PRESENTATION)
        .await?
        .into_iter()
        .map(|listed| {
            let file = file(listed.value)?;
            Ok(PresentationSummary::of(
                listed.id,
                listed.space,
                file.title,
                file.doc,
                listed.updated_at,
                listed.updated_by,
            ))
        })
        .collect()
}

/// A presentation, in the trash or not (`trashed_at` says).
pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Presentation>> {
    let Some(read) = space_docs::read(db, board, id).await? else {
        return Ok(None);
    };
    if read.kind.name() != PRESENTATION.name() {
        return Ok(None);
    }
    let file = file(read.value)?;
    Ok(Some(Presentation {
        id,
        space_id: read.space,
        title: file.title,
        doc: file.doc,
        version: read.version,
        updated_at: read.updated_at,
        updated_by: read.updated_by,
        trashed_at: read.trashed_at,
    }))
}

/// A presentation's version, for the editor to check whether someone else
/// has saved. `None` if there's no such presentation.
pub async fn version(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<String>> {
    Ok(find(db, board, id).await?.map(|presentation| presentation.version))
}

/// Saves the slides, made from version `base`, merged with what others
/// changed since. `None` if there's no such presentation, or it (or its
/// space) is in the trash; `Err` with why if it won't do. Already
/// validated.
pub async fn save(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    base: &str,
    doc: &SlideDoc,
    by: Uuid,
) -> sqlx::Result<Option<Result<Saved, String>>> {
    let Some(current) = find(db, board, id).await? else {
        return Ok(None);
    };
    let value = serde_json::to_value(PresentationFile { title: current.title, doc: doc.clone() })
        .map_err(|err| sqlx::Error::Decode(err.into()))?;
    Ok(match space_docs::write(db, board, id, Some(base), value, by).await? {
        Kept::Kept { version, value, .. } => {
            let merged = file(value)?.doc;
            Some(Ok(if merged == *doc { Saved::Saved { version } } else { Saved::Merged { version, doc: merged } }))
        }
        Kept::Gone => None,
        Kept::Refused(why) => Some(Err(why)),
        Kept::Removes => Some(Err("removing slides needs the right to delete".into())),
    })
}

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
