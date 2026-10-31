//! What links point at (`models::item`): the `items` view, one row for each
//! page, work item, diagram, presentation and deck, read with its space's
//! audience; and `item_links`, what each text links to (kept by triggers;
//! see the migration).
//!
//! Callers check that the reader may see the *source*; everything here
//! goes from there. A target is shown only if it's out of the trash and
//! `Audience::can_reference` allows it from the source, which also means
//! whoever can read the source can see it.

use sqlx::{PgPool, types::Uuid};

use models::item::{Audience, ItemKind, ItemRef, Linked, LinkTarget, MAX_REFS};

use super::pages::like_escape;

/// An item, with who can see it and whether it's out of the trash.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub target: LinkTarget,
    pub audience: Audience,
    /// Neither it nor its space is in the trash.
    pub live: bool,
}

/// A row of `items` joined to its space, as the queries below read it.
struct Row {
    kind: String,
    id: Uuid,
    board_id: Uuid,
    space_id: Uuid,
    title: String,
    number: Option<i32>,
    live: bool,
    is_public: bool,
    private_to: Option<Uuid>,
}

impl Row {
    fn found(self) -> Option<Found> {
        let audience = Audience::of_space(self.board_id, self.is_public, self.private_to);
        let target = LinkTarget {
            item: ItemRef::new(ItemKind::from_slug(&self.kind)?, self.id),
            board_id: self.board_id,
            space_id: self.space_id,
            title: self.title,
            number: self.number,
            public: audience == Audience::Public,
        };
        Some(Found { target, audience, live: self.live })
    }
}

/// One item, wherever it is; `None` if there's no such thing.
pub async fn find(db: &PgPool, item: ItemRef) -> sqlx::Result<Option<Found>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT i.kind AS "kind!", i.id AS "id!", i.board_id AS "board_id!", i.space_id AS "space_id!",
                  i.title AS "title!", i.number, (i.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!",
                  s.is_public, s.private_to
           FROM items i JOIN spaces s ON s.id = i.space_id
           WHERE i.id = $1 AND i.kind = $2"#,
        item.id,
        item.kind.slug(),
    )
    .fetch_optional(db)
    .await?;
    Ok(row.and_then(Row::found))
}

/// `refs`, the links in `source`'s text, each with what to show for it:
/// its target if that's there and `source` may link to it, else nothing.
/// Past `MAX_REFS` the rest are left out.
pub async fn resolve(db: &PgPool, source: &Found, refs: &[ItemRef]) -> sqlx::Result<Vec<Linked>> {
    let refs = &refs[..refs.len().min(MAX_REFS)];
    let ids: Vec<Uuid> = refs.iter().map(|item| item.id).collect();
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT i.kind AS "kind!", i.id AS "id!", i.board_id AS "board_id!", i.space_id AS "space_id!",
                  i.title AS "title!", i.number, (i.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!",
                  s.is_public, s.private_to
           FROM items i JOIN spaces s ON s.id = i.space_id
           WHERE i.id = ANY($1)"#,
        &ids,
    )
    .fetch_all(db)
    .await?;
    let found: Vec<Found> = rows.into_iter().filter_map(Row::found).collect();
    Ok(refs
        .iter()
        .map(|item| Linked {
            item: *item,
            target: found
                .iter()
                .find(|found| found.target.item == *item && found.live && source.audience.can_reference(found.audience))
                .map(|found| found.target.clone()),
        })
        .collect())
}

/// What `source` could link to on its board, for the `/link` picker: out
/// of the trash, allowed from it, and with `text` in the title (ignoring
/// case; everything, for none), titles starting with it first, then the
/// most recently changed. Not `source` itself.
pub async fn search(db: &PgPool, source: &Found, text: &str, limit: usize) -> sqlx::Result<Vec<LinkTarget>> {
    let pattern = format!("%{}%", like_escape(text));
    let prefix = format!("{}%", like_escape(text));
    // A private source may also link to its owner's private spaces.
    let owner = match source.audience {
        Audience::Private { owner, .. } => Some(owner),
        Audience::Board(_) | Audience::Public => None,
    };
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT i.kind AS "kind!", i.id AS "id!", i.board_id AS "board_id!", i.space_id AS "space_id!",
                  i.title AS "title!", i.number, TRUE AS "live!", s.is_public, s.private_to
           FROM items i JOIN spaces s ON s.id = i.space_id
           WHERE i.board_id = $1 AND i.id <> $2 AND i.trashed_at IS NULL AND s.trashed_at IS NULL
             AND (s.private_to IS NULL OR s.private_to = $3)
             AND i.title ILIKE $4
           ORDER BY i.title ILIKE $5 DESC, i.updated_at DESC
           LIMIT $6"#,
        source.target.board_id,
        source.target.item.id,
        owner,
        pattern,
        prefix,
        // Some may be left out below (a public page can't link to the
        // board's), so a few spare.
        (limit * 3) as i64,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(Row::found)
        .filter(|found| source.audience.can_reference(found.audience))
        .map(|found| found.target)
        .take(limit)
        .collect())
}

/// What `source`'s text links to, as `item_links` has it: each target, and
/// whether it's embedded. In no particular order.
pub async fn links_from(db: &PgPool, source: Uuid) -> sqlx::Result<Vec<(ItemRef, bool)>> {
    let rows = sqlx::query!("SELECT target_kind, target_id, embed FROM item_links WHERE source_id = $1", source)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| Some((ItemRef::new(ItemKind::from_slug(&row.target_kind)?, row.target_id), row.embed)))
        .collect())
}
