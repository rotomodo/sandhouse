//! A board's space documents for an app keeping them on the device
//! (`models::sync`, `db::sync`).
//!
//! Pulling takes reading the board, and lists only documents in spaces
//! the reader sees. Each pushed document takes what writing it does
//! (making one, what `space_docs::create` takes; moving it, what
//! `space_docs::place` does; the trash, what `space_docs::trash` does);
//! one refused leaves the others be.

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Need, invalid};
use crate::db::{self, spaces::Holder};
use models::{
    board::Permission,
    space_doc,
    sync::{BoardDocs, BoardMark, DocMeta, Known, MAX_MARKS, MAX_OPEN, MAX_PUSH, OpenedDocs, PushDoc, Pushed},
};

/// Every document on `board` the actor sees, and the contents of those
/// `known` is behind on: of those in `wanted` (the ones open, which may be
/// in the trash, and come first), of those `known` has, and with `all`, of
/// every one out of the trash (the apps' copy for offline). A few queries
/// however many documents there are.
pub async fn pull(
    actor: &Actor<'_>,
    board: Uuid,
    known: &[Known],
    wanted: &[Uuid],
    all: bool,
) -> ActionResult<BoardDocs> {
    actor.board(board, Need::Read).await?;
    let db = &actor.state.db;
    let spaces = db::spaces::visible_ids(db, board, actor.user).await?;
    let docs = db::sync::metas(db, board, &spaces, None).await?;
    let kept = |doc: &DocMeta| all || known.iter().any(|known| known.id == doc.id);
    let (states, more) = db::sync::states(
        db,
        board,
        &docs,
        known,
        |doc| (doc.trashed_at.is_none() && kept(doc)) || wanted.contains(&doc.id),
        wanted,
    )
    .await?;
    Ok(BoardDocs { docs, states, more })
}

/// Where each of `boards` the actor is on stands (`BoardMark`), for an app
/// to tell which changed since it last pulled them: one query, a few bytes
/// a board. Boards they aren't on are left out.
pub async fn marks(actor: &Actor<'_>, boards: &[Uuid]) -> ActionResult<Vec<(Uuid, BoardMark)>> {
    if boards.len() > MAX_MARKS {
        return Err(invalid(format!("at most {MAX_MARKS} boards at once")));
    }
    Ok(db::sync::marks(&actor.state.db, actor.user, boards).await?)
}

/// Documents `ids` on `board`, as a device opening them gets them when it
/// has none of them yet: those the actor sees, with their contents, and
/// nothing else of the board. A few queries however many.
pub async fn open(actor: &Actor<'_>, board: Uuid, ids: &[Uuid]) -> ActionResult<OpenedDocs> {
    if ids.len() > MAX_OPEN {
        return Err(invalid(format!("at most {MAX_OPEN} documents at once")));
    }
    actor.board(board, Need::Read).await?;
    let db = &actor.state.db;
    let spaces = db::spaces::visible_ids(db, board, actor.user).await?;
    let docs = db::sync::metas(db, board, &spaces, Some(ids)).await?;
    let asked: Vec<(Uuid, Option<i64>)> = docs.iter().map(|doc| (doc.id, None)).collect();
    // At most `MAX_OPEN`, each sent whole: no budget.
    let (states, _) = db::space_docs::states(db, board, &asked, i64::MAX).await?;
    Ok(OpenedDocs { docs, states })
}

/// Takes in an app's changes to `board`'s documents (edits, new ones,
/// moves and the trash): what became of each, in order. Each takes what
/// doing it any other way does (`actions::space_docs`); a move or trash
/// the actor can't make leaves the edits beside it be (`Pushed::Unmoved`).
pub async fn push(actor: &Actor<'_>, board: Uuid, docs: &[PushDoc]) -> ActionResult<Vec<Pushed>> {
    if docs.len() > MAX_PUSH {
        return Err(invalid(format!("at most {MAX_PUSH} documents at once")));
    }
    // How they see every document already there, in one lookup, for the
    // checks below.
    let there: Vec<Uuid> = docs.iter().filter(|doc| doc.new.is_none()).map(|doc| doc.id).collect();
    if !there.is_empty() {
        actor.see_docs(board, &there).await?;
    }
    let mut refused: Vec<Result<Option<String>, Pushed>> = Vec::with_capacity(docs.len());
    let mut incoming = Vec::with_capacity(docs.len());
    for doc in docs {
        let edits = doc.new.is_some() || !doc.edit.0.is_empty();
        let checked = match &doc.new {
            Some(new) => match space_doc::kind(&new.kind) {
                Some(kind) => super::space_docs::check_new(actor, board, new.space, new.parent, kind)
                    .await
                    .map(|place| Some((place, kind))),
                None => Err(invalid(format!("no kind {}", new.kind))),
            },
            None if edits => {
                actor.within(board, Holder::SpaceDoc(doc.id), Need::Write(Permission::Edit)).await.map(|_| None)
            }
            None => Ok(None),
        };
        let new = match checked {
            Ok(new) => new,
            Err(ActionError::NotFound(_)) => {
                refused.push(Err(Pushed::Gone));
                continue;
            }
            Err(ActionError::Internal(err)) => return Err(ActionError::Internal(err)),
            Err(err) => {
                refused.push(Err(Pushed::Refused(err.message().into_owned())));
                continue;
            }
        };
        let may_remove = new.is_some()
            || (edits && actor.within(board, Holder::SpaceDoc(doc.id), Need::Write(Permission::Delete)).await.is_ok());
        // A move or the trash goes once the document's on the server.
        let mut unmoved = None;
        let mut place = None;
        if let (Some(to), None) = (doc.place, &new) {
            match super::space_docs::check_place(actor, board, doc.id).await {
                Ok(_) => place = Some((to, super::space_docs::cant_go_there(actor))),
                Err(ActionError::Internal(err)) => return Err(ActionError::Internal(err)),
                Err(err) => unmoved = Some(err.message().into_owned()),
            }
        }
        let mut trash = None;
        if let (Some(into), None) = (doc.trash, &new) {
            match super::space_docs::check_bin(actor, board, doc.id).await {
                Ok(_) => trash = Some(into),
                Err(ActionError::Internal(err)) => return Err(ActionError::Internal(err)),
                Err(err) => unmoved = Some(err.message().into_owned()),
            }
        }
        incoming.push(db::sync::Incoming { id: doc.id, new, edit: &doc.edit.0, may_remove, place, trash });
        refused.push(Ok(unmoved));
    }
    let outcomes = db::sync::push(&actor.state.db, board, &incoming, actor.user).await?;
    for (doc, outcome) in incoming.iter().zip(&outcomes) {
        if doc.trash == Some(true) && matches!(outcome, Pushed::Kept { .. } | Pushed::Unmoved { .. }) {
            super::space_docs::trashed(actor, doc.id);
        }
    }
    let mut outcomes = outcomes.into_iter();
    Ok(refused
        .into_iter()
        .map(|checked| match checked {
            Err(refused) => refused,
            Ok(unmoved) => match (outcomes.next().unwrap_or(Pushed::Gone), unmoved) {
                (Pushed::Kept { head }, Some(why)) => Pushed::Unmoved { head, why },
                (outcome, _) => outcome,
            },
        })
        .collect())
}
