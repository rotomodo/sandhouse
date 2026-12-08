//! A board's space documents for an app that keeps them on the device
//! (`models::sync`): what each is and where, the contents of those it's
//! behind on, and its edits back, several documents (new ones too) in one
//! transaction.

use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use models::{
    space_doc::{self, Kind},
    sync::{BoardMark, DocMeta, DocPlace, Known, PULL_BYTES, Pushed},
};

use super::space_docs::{self, Place};

/// Each of `boards` that `user` is on, with its mark (`BoardMark`), in one
/// statement: a row per board, and its documents' edit numbers summed from
/// `space_docs_board_idx`.
pub async fn marks(db: &PgPool, user: Uuid, boards: &[Uuid]) -> sqlx::Result<Vec<(Uuid, BoardMark)>> {
    let rows = sqlx::query!(
        r#"SELECT m.board_id AS "board!",
                  coalesce(l.changes, 0) AS "list!",
                  coalesce((SELECT sum(d.head) FROM space_docs d WHERE d.board_id = m.board_id), 0)::int8 AS "edits!"
           FROM board_members m
           LEFT JOIN board_doc_lists l ON l.board_id = m.board_id
           WHERE m.user_id = $1 AND m.joined_at IS NOT NULL AND m.board_id = ANY($2)"#,
        user,
        boards,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.board, BoardMark { list: row.list, edits: row.edits })).collect())
}

/// Every document in `spaces` (all on `board`), trashed ones too, so an
/// app drops or greys them; or with `only`, just those of them.
pub async fn metas(db: &PgPool, board: Uuid, spaces: &[Uuid], only: Option<&[Uuid]>) -> sqlx::Result<Vec<DocMeta>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.parent_id, d.kind, d.title, d.summary, d.size, d.position, d.head, d.updated_at,
                  d.trashed_at, d.trashed_by, d.created_by, d.updated_by, d.others_edited, w.number AS "number?"
           FROM space_docs d
           LEFT JOIN work_items w ON w.id = d.id
           WHERE d.board_id = $1 AND d.space_id = ANY($2) AND ($3::uuid[] IS NULL OR d.id = ANY($3))
           ORDER BY d.space_id, d.position, d.created_at, d.id"#,
        board,
        spaces,
        only,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| DocMeta {
            id: row.id,
            space: row.space_id,
            parent: row.parent_id,
            kind: row.kind,
            title: row.title,
            summary: row.summary,
            size: row.size,
            position: row.position,
            trashed_at: row.trashed_at,
            head: row.head,
            updated_at: row.updated_at,
            created_by: row.created_by,
            updated_by: row.updated_by,
            trashed_by: row.trashed_by,
            others_edited: row.others_edited,
            number: row.number,
        })
        .collect())
}

/// The contents of the documents in `docs` that `known` is behind on (or
/// lacks), those in `first` (the ones open) before the rest, about
/// `PULL_BYTES` of them: whether there are more. One statement however
/// many (`space_docs::states`).
pub async fn states(
    db: &PgPool,
    board: Uuid,
    docs: &[DocMeta],
    known: &[Known],
    wanted: impl Fn(&DocMeta) -> bool,
    first: &[Uuid],
) -> sqlx::Result<(Vec<(Uuid, space_doc::DocState)>, bool)> {
    let mut behind: Vec<(Uuid, Option<i64>)> = docs
        .iter()
        .filter(|doc| wanted(doc))
        .filter_map(|doc| match known.iter().find(|known| known.id == doc.id) {
            Some(known) if known.head >= doc.head => None,
            Some(known) => Some((doc.id, Some(known.head))),
            None => Some((doc.id, None)),
        })
        .collect();
    if behind.is_empty() {
        return Ok((Vec::new(), false));
    }
    // Stable: the rest keep their order.
    behind.sort_by_key(|(id, _)| !first.contains(id));
    space_docs::states(db, board, &behind, PULL_BYTES).await
}

/// One document's edits, as `push` takes them.
pub struct Incoming<'a> {
    pub id: Uuid,
    /// For a document made on the device: where, and its kind. Its row is
    /// made unless it's there already (the app sent it before, and didn't
    /// hear back).
    pub new: Option<(Place, &'static dyn Kind)>,
    /// Empty if only its place or the trash changes.
    pub edit: &'a [u8],
    /// Whether its writer may take things out of it (cards out of a deck).
    pub may_remove: bool,
    /// Where it moves, which its writer may do
    /// (`actions::space_docs::check_place`), and what to say if it can't
    /// go there.
    pub place: Option<(DocPlace, String)>,
    /// Into the trash (`true`) or out of it, which its writer may do.
    pub trash: Option<bool>,
}

/// Takes in each document's changes, by `by`, in one transaction: what
/// became of each, in order. One refused leaves the others be.
pub async fn push(db: &PgPool, board: Uuid, docs: &[Incoming<'_>], by: Uuid) -> sqlx::Result<Vec<Pushed>> {
    let mut tx = db.begin().await?;
    // Moves take turns on a board (`space_docs::place`), before any row's
    // locked here.
    if docs.iter().any(|doc| doc.place.is_some()) {
        super::boards::hold_board(&mut tx, board).await?;
    }
    let mut outcomes = Vec::with_capacity(docs.len());
    for doc in docs {
        outcomes.push(push_one(&mut tx, board, doc, by).await?);
    }
    tx.commit().await?;
    Ok(outcomes)
}

/// One document's changes: out of the trash first, then its edits, then
/// where it goes, then into the trash.
async fn push_one(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    incoming: &Incoming<'_>,
    by: Uuid,
) -> sqlx::Result<Pushed> {
    // Whether it's here yet, and its kind: only a new one, or one coming
    // out of the trash, needs to know before it's opened (an edit alone
    // finds out by opening it).
    if incoming.new.is_some() || incoming.trash == Some(false) {
        let exists = sqlx::query_scalar!("SELECT kind FROM space_docs WHERE id = $1", incoming.id)
            .fetch_optional(&mut **tx)
            .await?;
        if let (Some((place, kind)), None) = (incoming.new, &exists) {
            let doc = space_doc::new_doc();
            if let Err(err) = space_doc::accept(&doc, kind, incoming.edit) {
                return Ok(Pushed::Refused(err.0));
            }
            if let Err(err) = kind.parse(space_doc::read(&doc)) {
                return Ok(Pushed::Refused(err.0));
            }
            space_docs::create_from(tx, place, incoming.id, kind, &doc, by).await?;
            return Ok(Pushed::Kept { head: 0 });
        }
        let Some(kind) = exists.as_deref().and_then(space_doc::kind) else {
            return Ok(Pushed::Gone);
        };
        // Out of the trash (or already), so its edits can follow.
        if incoming.trash == Some(false) {
            space_docs::restore(&mut **tx, board, incoming.id, kind).await?;
        }
    }
    let Some(mut open) = space_docs::open(tx, board, incoming.id).await? else {
        return Ok(Pushed::Gone);
    };
    if !incoming.edit.is_empty() {
        if !open.live {
            return Ok(Pushed::Gone);
        }
        let before = open.kind.item_ids(&space_doc::read(&open.doc));
        if let Err(err) = space_doc::accept(&open.doc, open.kind, incoming.edit) {
            return Ok(Pushed::Refused(err.0));
        }
        if !incoming.may_remove && space_docs::removes(&open, &before) {
            return Ok(Pushed::Refused(models::board::Permission::Delete.refusal().into()));
        }
        space_docs::save(tx, &mut open, by).await?;
    }
    let mut unmoved = None;
    if let Some((to, refused)) = &incoming.place
        && !space_docs::place_in(tx, board, incoming.id, open.kind, to.space, to.parent, to.before).await?
    {
        unmoved = Some(refused.clone());
    }
    // Into the trash (or already there).
    if incoming.trash == Some(true) {
        space_docs::trash(&mut **tx, board, incoming.id, open.kind, by).await?;
    }
    Ok(match unmoved {
        None => Pushed::Kept { head: open.head },
        Some(why) => Pushed::Unmoved { head: open.head, why },
    })
}
