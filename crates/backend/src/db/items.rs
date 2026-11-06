//! What links point at (`models::item`): the `items` view, one row for each
//! page, work item, diagram, presentation and deck, read with its space's
//! audience; and `item_links`, what each text links to (kept by triggers;
//! see the migrations).
//!
//! Callers check that the reader may see the *source*; everything here
//! goes from there. A target is shown only if it's out of the trash and
//! `Audience::can_reference` allows it from the source, which also means
//! whoever can read the source can see it.
//!
//! Also what anyone may read of a public space's diagrams, presentations
//! and decks (`public_diagram` and the rest), for their public pages.

use sqlx::{PgPool, types::Json, types::Uuid};

use models::{
    diagram::DiagramDoc,
    item::{
        Audience, DeckContent, EXCERPT_CHARS, HiddenLinks, ItemKind, ItemRef, LinkTarget, Linked, MAX_EMBEDS, MAX_REFS,
        Preview, PublicDeck, PublicDiagram, PublicItem, PublicPlace, PublicPresentation,
    },
    slides::SlideDoc,
    space::{Space, SpaceKind},
    study::Card,
    wiki,
    work_item::{Priority, WorkItemState},
};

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
    /// A members-only space's members.
    members: Option<Vec<Uuid>>,
    /// A page's limits (`Audience::of_page`): whether it or one above it
    /// has one, the one person they limit it to, who's on every list.
    limited: bool,
    limit_owner: Option<Uuid>,
    limit_members: Option<Vec<Uuid>>,
}

impl Row {
    fn found(self) -> Option<Found> {
        let audience = Audience::of_space(self.board_id, self.is_public, self.private_to, self.members).of_page(
            self.board_id,
            self.limited,
            self.limit_owner,
            self.limit_members,
        );
        let target = LinkTarget {
            item: ItemRef::new(ItemKind::from_slug(&self.kind)?, self.id),
            board_id: self.board_id,
            space_id: self.space_id,
            title: self.title,
            number: self.number,
            public: audience == Audience::Public,
            board_name: None,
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
                  s.is_public, s.private_to, space_member_ids(s.id, s.members_only) AS members,
                  (i.kind = 'page' AND page_limited(i.id)) AS "limited!",
                  CASE WHEN i.kind = 'page' THEN page_owner(i.id) END AS limit_owner,
                  CASE WHEN i.kind = 'page' THEN page_member_ids(i.id) END AS limit_members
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
/// its target if that's there and `source` may link to it, else nothing;
/// and for those also in `embeds` (at most `MAX_EMBEDS`), its `Preview`.
/// Past `MAX_REFS` the rest are left out.
pub async fn resolve(db: &PgPool, source: &Found, refs: &[ItemRef], embeds: &[ItemRef]) -> sqlx::Result<Vec<Linked>> {
    let refs = &refs[..refs.len().min(MAX_REFS)];
    let ids: Vec<Uuid> = refs.iter().map(|item| item.id).collect();
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT i.kind AS "kind!", i.id AS "id!", i.board_id AS "board_id!", i.space_id AS "space_id!",
                  i.title AS "title!", i.number, (i.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!",
                  s.is_public, s.private_to, space_member_ids(s.id, s.members_only) AS members,
                  (i.kind = 'page' AND page_limited(i.id)) AS "limited!",
                  CASE WHEN i.kind = 'page' THEN page_owner(i.id) END AS limit_owner,
                  CASE WHEN i.kind = 'page' THEN page_member_ids(i.id) END AS limit_members
           FROM items i JOIN spaces s ON s.id = i.space_id
           WHERE i.id = ANY($1)"#,
        &ids,
    )
    .fetch_all(db)
    .await?;
    let found: Vec<Found> = rows.into_iter().filter_map(Row::found).collect();
    let mut linked: Vec<Linked> = refs
        .iter()
        .map(|item| Linked {
            item: *item,
            target: found
                .iter()
                .find(|found| found.target.item == *item && found.live && source.audience.can_reference(&found.audience))
                .map(|found| found.target.clone()),
            preview: None,
        })
        .collect();
    // Only what may be shown gets a preview.
    let shown: Vec<ItemRef> = embeds
        .iter()
        .filter(|item| linked.iter().any(|linked| linked.item == **item && linked.target.is_some()))
        .take(MAX_EMBEDS)
        .copied()
        .collect();
    for (item, preview) in previews(db, &shown).await? {
        if let Some(linked) = linked.iter_mut().find(|linked| linked.item == item) {
            linked.preview = Some(preview);
        }
    }
    Ok(linked)
}

/// What each of `items` shows embedded, for those that are there. Callers
/// have checked they may be shown.
async fn previews(db: &PgPool, items: &[ItemRef]) -> sqlx::Result<Vec<(ItemRef, Preview)>> {
    let of = |kind: ItemKind| -> Vec<Uuid> { items.iter().filter(|item| item.kind == kind).map(|item| item.id).collect() };
    let mut out = Vec::new();

    let pages = of(ItemKind::Page);
    if !pages.is_empty() {
        for row in sqlx::query!("SELECT id, body FROM board_pages WHERE id = ANY($1)", &pages).fetch_all(db).await? {
            let excerpt = wiki::excerpt(&row.body, EXCERPT_CHARS);
            out.push((ItemRef::new(ItemKind::Page, row.id), Preview::Page { excerpt }));
        }
    }
    let work_items = of(ItemKind::WorkItem);
    if !work_items.is_empty() {
        let rows = sqlx::query!(
            // The assignee's name by a subquery, not a LEFT JOIN: sqlx
            // guesses a join's nullable columns from the query plan, which
            // changes with what's in the tables, so `.sqlx/` came out
            // differently from a dev database and CI's empty one.
            r#"SELECT w.id, w.state AS "state: WorkItemState", w.priority AS "priority: Priority",
                      (SELECT u.username FROM users u WHERE u.id = w.assignee_id) AS "username?"
               FROM work_items w
               WHERE w.id = ANY($1)"#,
            &work_items,
        )
        .fetch_all(db)
        .await?;
        for row in rows {
            let preview = Preview::WorkItem { state: row.state, priority: row.priority, assignee: row.username };
            out.push((ItemRef::new(ItemKind::WorkItem, row.id), preview));
        }
    }
    let diagrams = of(ItemKind::Diagram);
    if !diagrams.is_empty() {
        let rows =
            sqlx::query!(r#"SELECT id, doc AS "doc: Json<DiagramDoc>" FROM diagrams WHERE id = ANY($1)"#, &diagrams)
                .fetch_all(db)
                .await?;
        for row in rows {
            out.push((ItemRef::new(ItemKind::Diagram, row.id), Preview::Diagram { doc: row.doc.0 }));
        }
    }
    let presentations = of(ItemKind::Slides);
    if !presentations.is_empty() {
        let rows = sqlx::query!(
            r#"SELECT id, doc AS "doc: Json<SlideDoc>" FROM presentations WHERE id = ANY($1)"#,
            &presentations,
        )
        .fetch_all(db)
        .await?;
        for row in rows {
            let doc = row.doc.0;
            let preview = Preview::Slides { theme: doc.theme, slides: doc.slides.len(), first: doc.slides.into_iter().next() };
            out.push((ItemRef::new(ItemKind::Slides, row.id), preview));
        }
    }
    let decks = of(ItemKind::Deck);
    if !decks.is_empty() {
        let rows = sqlx::query!(
            r#"SELECT d.id, d.description, (SELECT count(*) FROM study_cards c WHERE c.deck_id = d.id) AS "cards!"
               FROM study_decks d WHERE d.id = ANY($1)"#,
            &decks,
        )
        .fetch_all(db)
        .await?;
        for row in rows {
            out.push((ItemRef::new(ItemKind::Deck, row.id), Preview::Deck { description: row.description, cards: row.cards }));
        }
    }
    let latex = of(ItemKind::Latex);
    if !latex.is_empty() {
        let rows = sqlx::query!(
            r#"SELECT d.id,
                      (SELECT f.body FROM latex_files f WHERE f.doc_id = d.id AND f.path = d.main_file) AS main,
                      (SELECT count(*) FROM latex_files f WHERE f.doc_id = d.id) AS "files!",
                      EXISTS (SELECT 1 FROM latex_builds b WHERE b.doc_id = d.id AND b.pdf_key IS NOT NULL) AS "compiled!"
               FROM latex_docs d WHERE d.id = ANY($1)"#,
            &latex,
        )
        .fetch_all(db)
        .await?;
        for row in rows {
            let excerpt = models::latex::excerpt(row.main.as_deref().unwrap_or(""), EXCERPT_CHARS);
            let preview = Preview::Latex { excerpt, files: row.files, compiled: row.compiled };
            out.push((ItemRef::new(ItemKind::Latex, row.id), preview));
        }
    }
    Ok(out)
}

/// What `source` could link to, for the `/link` and `/embed` picker: out
/// of the trash, allowed from it, and with `text` in the title (ignoring
/// case; everything, for none). On its board; and public things on the
/// other boards `user` is on, which come with their board's name. Its own
/// board's first, then titles starting with `text`, then the most recently
/// changed. Not `source` itself.
pub async fn search(db: &PgPool, source: &Found, user: Uuid, text: &str, limit: usize) -> sqlx::Result<Vec<LinkTarget>> {
    let pattern = format!("%{}%", like_escape(text));
    let prefix = format!("{}%", like_escape(text));
    let rows = sqlx::query!(
        r#"SELECT i.kind AS "kind!", i.id AS "id!", i.board_id AS "board_id!", i.space_id AS "space_id!",
                  i.title AS "title!", i.number, s.is_public, s.private_to,
                  space_member_ids(s.id, s.members_only) AS members, b.name AS board_name,
                  (i.kind = 'page' AND page_limited(i.id)) AS "limited!",
                  CASE WHEN i.kind = 'page' THEN page_owner(i.id) END AS limit_owner,
                  CASE WHEN i.kind = 'page' THEN page_member_ids(i.id) END AS limit_members
           FROM items i JOIN spaces s ON s.id = i.space_id JOIN boards b ON b.id = i.board_id
           WHERE i.id <> $2 AND i.trashed_at IS NULL AND s.trashed_at IS NULL AND i.title ILIKE $3
             AND ((i.board_id = $1 AND space_visible(s.id, s.private_to, s.members_only, $6)
                   AND (i.kind <> 'page' OR page_visible(i.id, $6)))
                  OR (i.board_id <> $1 AND s.is_public AND (i.kind <> 'page' OR NOT page_limited(i.id))
                      AND EXISTS (SELECT 1 FROM board_members m WHERE m.board_id = i.board_id AND m.user_id = $6)))
           ORDER BY i.board_id = $1 DESC, i.title ILIKE $4 DESC, i.updated_at DESC
           LIMIT $5"#,
        source.target.board_id,
        source.target.item.id,
        pattern,
        prefix,
        // Some may be left out below (a public page can't link to the
        // board's), so a few spare.
        (limit * 3) as i64,
        user,
    )
    .fetch_all(db)
    .await?;
    let board = source.target.board_id;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let elsewhere = row.board_id != board;
            let found = Row {
                kind: row.kind,
                id: row.id,
                board_id: row.board_id,
                space_id: row.space_id,
                title: row.title,
                number: row.number,
                live: true,
                is_public: row.is_public,
                private_to: row.private_to,
                members: row.members,
                limited: row.limited,
                limit_owner: row.limit_owner,
                limit_members: row.limit_members,
            }
            .found()?;
            let mut target = found.target;
            target.board_name = elsewhere.then_some(row.board_name);
            source.audience.can_reference(&found.audience).then_some(target)
        })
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

/// What changing who can see `space` (on `board`) to `now` would hide:
/// the texts elsewhere whose links to what's in it work now and wouldn't
/// then (`Audience::loses`), counted on its board and off it. Texts in the
/// space itself change with it, so they don't count.
pub async fn hidden_by(db: &PgPool, board: Uuid, space: Uuid, now: &Audience) -> sqlx::Result<HiddenLinks> {
    let rows = sqlx::query!(
        r#"SELECT DISTINCT ON (l.source_id)
                  l.source_id, src.board_id AS "board_id!", ss.is_public, ss.private_to,
                  space_member_ids(ss.id, ss.members_only) AS members,
                  ts.is_public AS was_public, ts.private_to AS was_private_to,
                  space_member_ids(ts.id, ts.members_only) AS was_members,
                  (src.kind = 'page' AND page_limited(src.id)) AS "src_limited!",
                  CASE WHEN src.kind = 'page' THEN page_owner(src.id) END AS src_owner,
                  CASE WHEN src.kind = 'page' THEN page_member_ids(src.id) END AS src_members,
                  (t.kind = 'page' AND page_limited(t.id)) AS "t_limited!",
                  CASE WHEN t.kind = 'page' THEN page_owner(t.id) END AS t_owner,
                  CASE WHEN t.kind = 'page' THEN page_member_ids(t.id) END AS t_members
           FROM item_links l
           JOIN items t ON t.id = l.target_id JOIN spaces ts ON ts.id = t.space_id
           JOIN items src ON src.id = l.source_id JOIN spaces ss ON ss.id = src.space_id
           WHERE t.space_id = $1 AND t.board_id = $2 AND src.space_id <> $1
             AND src.trashed_at IS NULL AND ss.trashed_at IS NULL"#,
        space,
        board,
    )
    .fetch_all(db)
    .await?;
    let mut hidden = HiddenLinks::default();
    for row in rows {
        // Pages' limits narrow both ends, before and after.
        let source = Audience::of_space(row.board_id, row.is_public, row.private_to, row.members).of_page(
            row.board_id,
            row.src_limited,
            row.src_owner,
            row.src_members,
        );
        let was = Audience::of_space(board, row.was_public, row.was_private_to, row.was_members).of_page(
            board,
            row.t_limited,
            row.t_owner,
            row.t_members.clone(),
        );
        let now = now.clone().of_page(board, row.t_limited, row.t_owner, row.t_members);
        if source.loses(&was, &now) {
            if row.board_id == board {
                hidden.here += 1;
            } else {
                hidden.elsewhere += 1;
            }
        }
    }
    Ok(hidden)
}

/// A public space's diagrams, presentations or decks, out of the trash, in
/// the space's order. Nothing for other kinds.
pub async fn in_space(db: &PgPool, space: &Space) -> sqlx::Result<Vec<LinkTarget>> {
    let kind = match space.kind {
        SpaceKind::Diagram => ItemKind::Diagram,
        SpaceKind::Slides => ItemKind::Slides,
        SpaceKind::Study => ItemKind::Deck,
        SpaceKind::Wiki | SpaceKind::Pages | SpaceKind::Todo | SpaceKind::App | SpaceKind::Latex => return Ok(Vec::new()),
    };
    let rows = sqlx::query!(
        r#"SELECT id AS "id!", title AS "title!" FROM (
               SELECT id, title, position, created_at FROM diagrams WHERE space_id = $1 AND trashed_at IS NULL
               UNION ALL
               SELECT id, title, position, created_at FROM presentations WHERE space_id = $1 AND trashed_at IS NULL
               UNION ALL
               SELECT id, title, position, created_at FROM study_decks WHERE space_id = $1 AND trashed_at IS NULL
           ) t
           ORDER BY position, created_at, id"#,
        space.id,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| LinkTarget {
            item: ItemRef::new(kind, row.id),
            board_id: space.board_id,
            space_id: space.id,
            title: row.title,
            number: None,
            public: space.is_public,
            board_name: None,
        })
        .collect())
}

/// Where `item` is, if it's in a public space and neither it, its space nor
/// its board is gone: what its public page needs to say, and when it last
/// changed.
async fn public_place(db: &PgPool, item: ItemRef) -> sqlx::Result<Option<(PublicPlace, String, chrono::DateTime<chrono::Utc>)>> {
    let row = sqlx::query!(
        r#"SELECT i.board_id AS "board_id!", b.name AS board_name, i.space_id AS "space_id!",
                  s.kind AS "space_kind: SpaceKind", s.title AS space_title, s.emoji AS space_emoji,
                  i.title AS "title!", i.updated_at AS "updated_at!"
           FROM items i JOIN spaces s ON s.id = i.space_id JOIN boards b ON b.id = i.board_id
           WHERE i.id = $1 AND i.kind = $2 AND s.is_public AND s.trashed_at IS NULL AND i.trashed_at IS NULL"#,
        item.id,
        item.kind.slug(),
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| {
        let place = PublicPlace {
            board_id: row.board_id,
            board_name: row.board_name,
            space_id: row.space_id,
            space_kind: row.space_kind,
            space_title: row.space_title,
            space_emoji: row.space_emoji,
        };
        (place, row.title, row.updated_at)
    }))
}

/// A diagram anyone may see, in a public space; `None` otherwise, whether
/// or not it exists.
pub async fn public_diagram(db: &PgPool, id: Uuid) -> sqlx::Result<Option<PublicDiagram>> {
    let Some((place, title, updated_at)) = public_place(db, ItemRef::new(ItemKind::Diagram, id)).await? else {
        return Ok(None);
    };
    let doc = sqlx::query_scalar!(r#"SELECT doc AS "doc: Json<DiagramDoc>" FROM diagrams WHERE id = $1"#, id)
        .fetch_one(db)
        .await?;
    Ok(Some(PublicItem { id, place, title, updated_at, content: doc.0 }))
}

/// A presentation anyone may see, in a public space.
pub async fn public_presentation(db: &PgPool, id: Uuid) -> sqlx::Result<Option<PublicPresentation>> {
    let Some((place, title, updated_at)) = public_place(db, ItemRef::new(ItemKind::Slides, id)).await? else {
        return Ok(None);
    };
    let doc = sqlx::query_scalar!(r#"SELECT doc AS "doc: Json<SlideDoc>" FROM presentations WHERE id = $1"#, id)
        .fetch_one(db)
        .await?;
    Ok(Some(PublicItem { id, place, title, updated_at, content: doc.0 }))
}

/// A deck anyone may see, in a public space: its cards, without anyone's
/// progress.
pub async fn public_deck(db: &PgPool, id: Uuid) -> sqlx::Result<Option<PublicDeck>> {
    let Some((place, title, updated_at)) = public_place(db, ItemRef::new(ItemKind::Deck, id)).await? else {
        return Ok(None);
    };
    let description = sqlx::query_scalar!("SELECT description FROM study_decks WHERE id = $1", id).fetch_one(db).await?;
    let cards = sqlx::query!(
        r#"SELECT id, front, back,
                  front_diagram AS "front_diagram: Json<DiagramDoc>", back_diagram AS "back_diagram: Json<DiagramDoc>"
           FROM study_cards WHERE deck_id = $1
           ORDER BY position, created_at, id"#,
        id,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|card| Card {
        id: card.id,
        front: card.front,
        back: card.back,
        front_diagram: card.front_diagram.map(|doc| doc.0),
        back_diagram: card.back_diagram.map(|doc| doc.0),
        progress: None,
        from: None,
    })
    .collect();
    Ok(Some(PublicItem { id, place, title, updated_at, content: DeckContent { description, cards } }))
}
