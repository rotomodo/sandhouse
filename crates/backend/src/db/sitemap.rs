//! What `/sitemap.xml` lists (the app's `site::seo`): what anyone may read without
//! signing in, with when it last changed. Each list follows the rules of
//! the page it links to, so the sitemap never names a page that would say
//! "not here".
use chrono::{DateTime, Utc};
use sqlx::{PgPool, types::Uuid};

use models::{item::ItemKind, page::PAGE, post::PostKind, space::SpaceKind, space_doc::Kind};

/// Most of each kind listed, newest first. Together they stay under a
/// sitemap file's 50,000 URLs; past that it needs splitting into an index.
const MOST: i64 = 15_000;

pub struct Public {
    /// Public boards: their overview is open to anyone.
    pub boards: Vec<(Uuid, DateTime<Utc>)>,
    /// Open posts by accounts that aren't suspended, as on Discover, with
    /// their kind (for Discover's page of each). Closed ones still open by
    /// link, but aren't worth sending people to.
    pub posts: Vec<(Uuid, PostKind, DateTime<Utc>)>,
    /// Pages of public wikis and notes of public study spaces, as `(space,
    /// page, updated)`, neither in the trash.
    pub wiki_pages: Vec<(Uuid, Uuid, DateTime<Utc>)>,
    /// Diagrams, presentations and decks in public spaces, out of the trash.
    pub items: Vec<(ItemKind, Uuid, DateTime<Utc>)>,
}

pub async fn public(db: &PgPool) -> sqlx::Result<Public> {
    let boards = sqlx::query!(
        "SELECT id, updated_at FROM boards WHERE visibility = 'public' ORDER BY updated_at DESC LIMIT $1",
        MOST,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| (row.id, row.updated_at))
    .collect();

    let posts = sqlx::query!(
        r#"SELECT p.id, p.kind AS "kind: PostKind", p.updated_at FROM posts p JOIN users u ON u.id = p.author_id
         WHERE p.status = 'open' AND u.suspended_at IS NULL
         ORDER BY p.updated_at DESC LIMIT $1"#,
        MOST,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| (row.id, row.kind, row.updated_at))
    .collect();

    // Pages in the spaces that hold them and can be public: wikis' and
    // study spaces'.
    let published: Vec<SpaceKind> = PAGE.spaces().iter().copied().filter(|kind| kind.can_be_public()).collect();
    let wiki_pages = sqlx::query!(
        r#"SELECT p.space_id, p.id, p.updated_at
           FROM space_docs p JOIN spaces s ON s.id = p.space_id
           WHERE p.kind = $2 AND s.kind = ANY($3) AND s.is_public AND s.trashed_at IS NULL
             AND p.trashed_at IS NULL
           ORDER BY p.updated_at DESC LIMIT $1"#,
        MOST,
        PAGE.name(),
        &published as &[SpaceKind],
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| (row.space_id, row.id, row.updated_at))
    .collect();

    let items = sqlx::query!(
        r#"SELECT i.kind AS "kind!", i.id AS "id!", i.updated_at AS "updated_at!"
           FROM items i JOIN spaces s ON s.id = i.space_id
           WHERE i.kind IN ('diagram', 'slides', 'deck') AND s.is_public AND s.trashed_at IS NULL AND i.trashed_at IS NULL
           ORDER BY i.updated_at DESC LIMIT $1"#,
        MOST,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .filter_map(|row| Some((ItemKind::from_slug(&row.kind)?, row.id, row.updated_at)))
    .collect();

    Ok(Public { boards, posts, wiki_pages, items })
}
