//! A board's space documents for an app keeping them on the device
//! (`models::sync`, `db::sync`).
//!
//! Pulling takes reading the board, and lists only documents in spaces
//! the reader sees. Each pushed document takes what writing it does
//! (making one, what `space_docs::create` takes); one refused leaves the
//! others be.

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Need, invalid};
use crate::db::{self, spaces::Holder};
use models::{
    board::Permission,
    space_doc,
    sync::{BoardDocs, Known, MAX_PUSH, PushDoc, Pushed},
};

/// Every document on `board` the actor sees, and the contents of those
/// `known` is behind on: of every one out of the trash if `all` (an app
/// keeping the board), and of those in `wanted` (the ones open, which may
/// be in the trash).
pub async fn pull(
    actor: &Actor<'_>,
    board: Uuid,
    known: &[Known],
    all: bool,
    wanted: &[Uuid],
) -> ActionResult<BoardDocs> {
    actor.board(board, Need::Read).await?;
    let db = &actor.state.db;
    let spaces: Vec<Uuid> = db::spaces::list(db, board, actor.user).await?.into_iter().map(|space| space.id).collect();
    let docs = db::sync::metas(db, board, &spaces).await?;
    let (states, more) =
        db::sync::states(db, board, &docs, known, |doc| (all && doc.trashed_at.is_none()) || wanted.contains(&doc.id))
            .await?;
    Ok(BoardDocs { docs, states, more })
}

/// Takes in an app's edits to `board`'s documents, new ones too: what
/// became of each, in order.
pub async fn push(actor: &Actor<'_>, board: Uuid, docs: &[PushDoc]) -> ActionResult<Vec<Pushed>> {
    if docs.len() > MAX_PUSH {
        return Err(invalid(format!("at most {MAX_PUSH} documents at once")));
    }
    let mut refused: Vec<Option<Pushed>> = Vec::with_capacity(docs.len());
    let mut incoming = Vec::with_capacity(docs.len());
    for doc in docs {
        let checked = match &doc.new {
            Some(new) => match space_doc::kind(&new.kind) {
                Some(kind) => super::space_docs::check_new(actor, board, new.space, new.parent, kind)
                    .await
                    .map(|place| Some((place, kind))),
                None => Err(invalid(format!("no kind {}", new.kind))),
            },
            None => actor.within(board, Holder::SpaceDoc(doc.id), Need::Write(Permission::Edit)).await.map(|_| None),
        };
        match checked {
            Ok(new) => {
                let may_remove = new.is_some()
                    || actor.within(board, Holder::SpaceDoc(doc.id), Need::Write(Permission::Delete)).await.is_ok();
                incoming.push(db::sync::Incoming { id: doc.id, new, edit: &doc.edit.0, may_remove });
                refused.push(None);
            }
            Err(ActionError::NotFound(_)) => refused.push(Some(Pushed::Gone)),
            Err(ActionError::Internal(err)) => return Err(ActionError::Internal(err)),
            Err(err) => refused.push(Some(Pushed::Refused(err.message().into_owned()))),
        }
    }
    let mut kept = db::sync::push(&actor.state.db, board, &incoming, actor.user).await?.into_iter();
    Ok(refused.into_iter().map(|refused| refused.unwrap_or_else(|| kept.next().unwrap_or(Pushed::Gone))).collect())
}
