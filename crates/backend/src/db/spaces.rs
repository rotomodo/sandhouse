//! A board's project spaces. Callers check the person is on the board and
//! may do what they ask (see `api::boards::ensure_can`); spaces are found
//! by board and id, so one board's can't be reached through another's.
//!
//! A space in the trash takes everything in it along, without marking any
//! of it: its pages, work items and decks just stop showing (the queries
//! that list them skip trashed spaces), and come back with it. Deleting it
//! for good deletes them too.
//!
//! A private space (`private_to`) is its creator's alone, and a
//! members-only one (`members_only`, `space_members`) its members': the
//! queries that list across a board take the `viewer` and leave out what
//! they can't see (the database's `space_visible`), and callers check one
//! before reaching into it (`sight`, through `actions::Actor::within`).

use chrono::{DateTime, Utc};
use sqlx::{PgExecutor, PgPool, types::Uuid};

use super::{Affects, boards::lock_board, trash::trash_ops};
use models::{
    order::insert_before,
    page::{PageLimit, PageSummary},
    space::{PublicWiki, Space, SpaceKind, TrashedSpace, Visibility},
    user::PublicUser,
};

/// Builds a `Space` from a row with its columns and `count`. Each `query!`
/// has its own row type, hence a macro. Reads give `home_page_id` only
/// while that page is out of the trash, so links to it never open one
/// that's there.
macro_rules! space {
    ($row:expr) => {{
        let row = $row;
        Space {
            id: row.id,
            board_id: row.board_id,
            kind: row.kind,
            title: row.title,
            emoji: row.emoji,
            is_public: row.is_public,
            private: row.private_to.is_some(),
            members: row.members,
            created_by: row.created_by,
            home_page: row.home_page_id,
            count: row.count,
        }
    }};
}

/// The board's spaces `viewer` can see (shared ones, their own private
/// ones and members-only ones they're on), but those in the trash, in their order, each with how much is in
/// it.
pub async fn list(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<Space>> {
    let rows = sqlx::query!(
        r#"SELECT s.id, s.board_id, s.kind AS "kind: SpaceKind", s.title, s.emoji, s.is_public,
                  s.private_to, s.created_by, space_member_ids(s.id, s.members_only) AS members,
                  (SELECT p.id FROM board_pages p WHERE p.id = s.home_page_id AND p.trashed_at IS NULL
                     AND page_visible(p.id, $2)) AS home_page_id,
                  CASE s.kind
                      WHEN 'todo' THEN (SELECT count(*) FROM work_items w
                                        WHERE w.space_id = s.id AND w.trashed_at IS NULL
                                          AND w.state NOT IN ('done', 'cancelled'))
                      WHEN 'study' THEN (SELECT count(*) FROM study_decks d
                                         WHERE d.space_id = s.id AND d.trashed_at IS NULL)
                      WHEN 'diagram' THEN (SELECT count(*) FROM diagrams g
                                           WHERE g.space_id = s.id AND g.trashed_at IS NULL)
                      WHEN 'slides' THEN (SELECT count(*) FROM presentations p
                                          WHERE p.space_id = s.id AND p.trashed_at IS NULL)
                      WHEN 'app' THEN (SELECT count(*) FROM space_apps a WHERE a.space_id = s.id)
                      WHEN 'latex' THEN (SELECT count(*) FROM latex_docs l
                                         WHERE l.space_id = s.id AND l.trashed_at IS NULL)
                      ELSE (SELECT count(*) FROM board_pages p WHERE p.space_id = s.id AND p.trashed_at IS NULL
                              AND page_visible(p.id, $2))
                  END AS "count!"
           FROM spaces s
           WHERE s.board_id = $1 AND s.trashed_at IS NULL AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY s.position, s.created_at, s.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| space!(row)).collect())
}

/// A space on the board, with when it went in the trash if it's there.
/// Private or not: callers check (`private_to`).
/// The board a space is on, if there's such a space: for checks that start
/// from the space alone (the gateway's).
pub async fn board_of(db: &PgPool, id: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT board_id FROM spaces WHERE id = $1", id).fetch_optional(db).await
}

pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<(Space, Option<DateTime<Utc>>)>> {
    let row = sqlx::query!(
        r#"SELECT s.id, s.board_id, s.kind AS "kind: SpaceKind", s.title, s.emoji, s.is_public, s.trashed_at,
                  s.private_to, s.created_by, space_member_ids(s.id, s.members_only) AS members,
                  (SELECT p.id FROM board_pages p WHERE p.id = s.home_page_id AND p.trashed_at IS NULL) AS home_page_id, 0::bigint AS "count!"
           FROM spaces s WHERE s.board_id = $1 AND s.id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| {
        let trashed_at = row.trashed_at;
        (space!(row), trashed_at)
    }))
}

/// Adds a space after the others, private to `by` if `private`. Already
/// validated.
pub async fn create(
    db: impl PgExecutor<'_>,
    board: Uuid,
    kind: SpaceKind,
    title: &str,
    emoji: Option<&str>,
    by: Uuid,
    private: bool,
) -> sqlx::Result<Space> {
    let row = sqlx::query!(
        r#"INSERT INTO spaces (board_id, kind, title, emoji, created_by, private_to, position)
           VALUES ($1, $2, $3, $4, $5, $6,
                   (SELECT COALESCE(max(position), -1) + 1 FROM spaces WHERE board_id = $1))
           RETURNING id, board_id, kind AS "kind: SpaceKind", title, emoji, is_public, private_to, created_by,
                     home_page_id, NULL::uuid[] AS members, 0::bigint AS "count!""#,
        board,
        kind as SpaceKind,
        title,
        emoji,
        by,
        private.then_some(by),
    )
    .fetch_one(db)
    .await?;
    Ok(space!(row))
}

/// Makes `page` the wiki's home page (`Space::home_page`), or (`None`)
/// leaves it to open on its first page. False if there's no such wiki, it's
/// in the trash, or `page` isn't one of its pages out of the trash.
pub async fn set_home(db: impl PgExecutor<'_>, board: Uuid, id: Uuid, page: Option<Uuid>) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE spaces s SET home_page_id = $3
         WHERE s.board_id = $1 AND s.id = $2 AND s.kind = 'wiki' AND s.trashed_at IS NULL
           AND ($3::uuid IS NULL
                OR EXISTS (SELECT 1 FROM board_pages p WHERE p.id = $3 AND p.space_id = s.id AND p.trashed_at IS NULL))",
        board,
        id,
        page,
    )
    .one(db)
    .await
}

/// A new title and emoji (`None` for the kind's icon). False if there's no
/// such space, or it's in the trash. Already validated.
pub async fn update(db: &PgPool, board: Uuid, id: Uuid, title: &str, emoji: Option<&str>) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE spaces SET title = $3, emoji = $4
         WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL",
        board,
        id,
        title,
        emoji,
    )
    .one(db)
    .await
}

/// Makes a space readable by anyone with the link, or members only again.
/// False if there's no such space of a kind that can be public
/// (`SpaceKind::can_be_public`), it's in the trash, or it's private.
pub async fn set_public(db: &PgPool, board: Uuid, id: Uuid, public: bool) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE spaces SET is_public = $3
         WHERE board_id = $1 AND id = $2 AND kind IN ('wiki', 'diagram', 'slides', 'study')
           AND trashed_at IS NULL AND private_to IS NULL AND NOT members_only",
        board,
        id,
        public,
    )
    .one(db)
    .await
}

/// Makes a shared space private to `by`, who must have created it (and
/// unpublishes it, if it's a public wiki), or shares one that's private to
/// them with the board. False if there's no such space of theirs out of the
/// trash, or it's that way already.
pub async fn set_private(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, private: bool) -> sqlx::Result<bool> {
    let result = if private {
        let result = sqlx::query!(
            "UPDATE spaces SET private_to = $3, is_public = false, members_only = false
             WHERE board_id = $1 AND id = $2 AND created_by = $3 AND private_to IS NULL AND trashed_at IS NULL",
            board,
            id,
            by,
        )
        .execute(db)
        .await?;
        if result.rows_affected() == 0 {
            return Ok(false);
        }
        // Nobody else's inbox goes on naming its work items.
        sqlx::query!(
            "DELETE FROM notifications n USING work_items w
             WHERE n.work_item_id = w.id AND w.space_id = $1 AND n.user_id <> $2",
            id,
            by,
        )
        .execute(db)
        .await?;
        result
    } else {
        sqlx::query!(
            "UPDATE spaces SET private_to = NULL
             WHERE board_id = $1 AND id = $2 AND private_to = $3 AND trashed_at IS NULL",
            board,
            id,
            by,
        )
        .execute(db)
        .await?
    };
    Ok(result.rows_affected() == 1)
}

/// Makes a space private to `by`, members only (`members`, which callers
/// make sure include `by`), the board's, or public. Clears what the new
/// level doesn't have: a list, `private_to`, `is_public`; and inbox notices
/// about its work items for whoever can't see it now. False if there's no
/// such space out of the trash (or, for public, of a kind that can be).
/// Callers check who may.
pub async fn set_visibility(db: &PgPool, board: Uuid, id: Uuid, to: &Visibility, by: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let (private_to, members_only, public) = match to {
        Visibility::Private => (Some(by), false, false),
        Visibility::Members(_) => (None, true, false),
        Visibility::Board => (None, false, false),
        Visibility::Public => (None, false, true),
    };
    let updated = sqlx::query!(
        "UPDATE spaces SET private_to = $3, members_only = $4, is_public = $5
         WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL
           AND (NOT $5 OR kind IN ('wiki', 'diagram', 'slides', 'study'))",
        board,
        id,
        private_to,
        members_only,
        public,
    )
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Ok(false);
    }
    let members: &[Uuid] = match to {
        Visibility::Members(members) => members,
        _ => &[],
    };
    sqlx::query!("DELETE FROM space_members WHERE space_id = $1 AND NOT (user_id = ANY($2))", id, members)
        .execute(&mut *tx)
        .await?;
    // Only the board's members (not those asking to join) go on a list.
    sqlx::query!(
        "INSERT INTO space_members (space_id, user_id)
         SELECT $1, m.user_id FROM board_members m
         WHERE m.board_id = $2 AND m.joined_at IS NOT NULL AND m.user_id = ANY($3)
         ON CONFLICT DO NOTHING",
        id,
        board,
        members,
    )
    .execute(&mut *tx)
    .await?;
    // Nobody who can't see it now goes on hearing about its work items.
    sqlx::query!(
        "DELETE FROM notifications n USING work_items w, spaces s
         WHERE n.work_item_id = w.id AND w.space_id = $1 AND s.id = $1
           AND NOT space_visible(s.id, s.private_to, s.members_only, n.user_id)",
        id,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Something that sits in a space, to find which.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Holder {
    Space(Uuid),
    Page(Uuid),
    /// By its number on the board.
    WorkItem(i32),
    Deck(Uuid),
    Card(Uuid),
    /// A deck's saved quiz.
    Quiz(Uuid),
    Diagram(Uuid),
    Presentation(Uuid),
    /// A LaTeX document.
    LatexDoc(Uuid),
    /// A space document (`db::space_docs`): a deck, a quiz, ...
    SpaceDoc(Uuid),
}

/// How `viewer` sees the space holding a thing (`sight`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    /// The whole board sees it; or there's no such thing on the board (and
    /// whoever looks for it finds nothing).
    Shared,
    /// It's private to them: theirs alone, whatever their role.
    Own,
    /// It's members only, and they're on the list.
    Listed,
    /// Private to someone else, or members only without them: as if it
    /// weren't there.
    Hidden,
}

/// How `viewer` sees the space holding `thing` on `board`.
pub async fn sight(db: &PgPool, board: Uuid, thing: Holder, viewer: Uuid) -> sqlx::Result<Sight> {
    let Some(space) = space_of(db, board, thing).await? else {
        return Ok(Sight::Shared);
    };
    let row = sqlx::query!(
        r#"SELECT private_to, members_only,
                  EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = s.id AND m.user_id = $2) AS "listed!"
           FROM spaces s WHERE s.id = $1"#,
        space,
        viewer,
    )
    .fetch_one(db)
    .await?;
    let sight = match (row.private_to, row.members_only) {
        (Some(owner), _) if owner == viewer => Sight::Own,
        (Some(_), _) => Sight::Hidden,
        (None, true) if row.listed => Sight::Listed,
        (None, true) => Sight::Hidden,
        (None, false) => Sight::Shared,
    };
    // A page limited to others (it, or one it's in) is hidden however its
    // space is seen (`page::PageLimit`).
    if let Holder::Page(page) = thing
        && sight != Sight::Hidden
        && !page_visible(db, page, viewer).await?
    {
        return Ok(Sight::Hidden);
    }
    Ok(sight)
}

/// Whether `viewer`, who sees the page's space, sees the page: passes the
/// limits on it and the pages it's in (the database's `page_visible`).
pub async fn page_visible(db: &PgPool, page: Uuid, viewer: Uuid) -> sqlx::Result<bool> {
    let visible =
        sqlx::query_scalar!(r#"SELECT page_visible($1, $2) AS "visible!""#, page, viewer).fetch_one(db).await?;
    Ok(visible)
}

/// The space holding `thing`, if there's such a thing on the board.
async fn space_of(db: &PgPool, board: Uuid, thing: Holder) -> sqlx::Result<Option<Uuid>> {
    let space = match thing {
        Holder::Space(id) => {
            sqlx::query_scalar!("SELECT id FROM spaces WHERE board_id = $1 AND id = $2", board, id)
                .fetch_optional(db)
                .await?
        }
        Holder::Page(id) => {
            sqlx::query_scalar!(
                "SELECT s.id FROM board_pages p JOIN spaces s ON s.id = p.space_id
                 WHERE p.board_id = $1 AND p.id = $2",
                board,
                id,
            )
            .fetch_optional(db)
            .await?
        }
        Holder::WorkItem(number) => {
            sqlx::query_scalar!(
                "SELECT s.id FROM work_items w JOIN spaces s ON s.id = w.space_id
                 WHERE w.board_id = $1 AND w.number = $2",
                board,
                number,
            )
            .fetch_optional(db)
            .await?
        }
        Holder::SpaceDoc(id) => {
            sqlx::query_scalar!("SELECT space_id FROM space_docs WHERE board_id = $1 AND id = $2", board, id)
                .fetch_optional(db)
                .await?
        }
        Holder::Deck(id) => {
            sqlx::query_scalar!(
                "SELECT s.id FROM study_decks d JOIN spaces s ON s.id = d.space_id
                 WHERE d.board_id = $1 AND d.id = $2",
                board,
                id,
            )
            .fetch_optional(db)
            .await?
        }
        Holder::Card(id) => {
            sqlx::query_scalar!(
                "SELECT s.id FROM study_cards c
                 JOIN study_decks d ON d.id = c.deck_id
                 JOIN spaces s ON s.id = d.space_id
                 WHERE d.board_id = $1 AND c.id = $2",
                board,
                id,
            )
            .fetch_optional(db)
            .await?
        }
        Holder::Diagram(id) => {
            sqlx::query_scalar!(
                "SELECT s.id FROM diagrams g JOIN spaces s ON s.id = g.space_id
                 WHERE g.board_id = $1 AND g.id = $2",
                board,
                id,
            )
            .fetch_optional(db)
            .await?
        }
        Holder::Presentation(id) => {
            sqlx::query_scalar!(
                "SELECT s.id FROM presentations p JOIN spaces s ON s.id = p.space_id
                 WHERE p.board_id = $1 AND p.id = $2",
                board,
                id,
            )
            .fetch_optional(db)
            .await?
        }
        Holder::Quiz(id) => {
            sqlx::query_scalar!(
                "SELECT s.id FROM study_quizzes q
                 JOIN study_decks d ON d.id = q.deck_id
                 JOIN spaces s ON s.id = d.space_id
                 WHERE d.board_id = $1 AND q.id = $2",
                board,
                id,
            )
            .fetch_optional(db)
            .await?
        }
        Holder::LatexDoc(id) => {
            sqlx::query_scalar!(
                "SELECT s.id FROM latex_docs d JOIN spaces s ON s.id = d.space_id
                 WHERE d.board_id = $1 AND d.id = $2",
                board,
                id,
            )
            .fetch_optional(db)
            .await?
        }
    };
    Ok(space)
}

/// Moves a space just before space `before`, or last if that's `None` (or
/// isn't there). False if there's no such space, or it's in the trash.
pub async fn place(db: &PgPool, board: Uuid, id: Uuid, before: Option<Uuid>) -> sqlx::Result<bool> {
    let mut tx = lock_board(db, board).await?;
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM spaces WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL) AS "exists!""#,
        board,
        id,
    )
    .fetch_one(&mut *tx)
    .await?;
    if !exists {
        return Ok(false);
    }
    let mut order = sqlx::query_scalar!(
        "SELECT id FROM spaces WHERE board_id = $1 AND id <> $2 AND trashed_at IS NULL
         ORDER BY position, created_at, id",
        board,
        id,
    )
    .fetch_all(&mut *tx)
    .await?;
    insert_before(&mut order, id, |other| Some(*other) == before);
    sqlx::query!(
        "UPDATE spaces s SET position = o.position::int
         FROM unnest($2::uuid[]) WITH ORDINALITY AS o (id, position)
         WHERE s.board_id = $1 AND s.id = o.id AND s.position <> o.position",
        board,
        &order,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

trash_ops! { "spaces", "id": Uuid;
    /// Moves a space, and everything in it, to the trash. False if there's
    /// no such space, or it's there already.
    trash => pub trash;
    /// Takes a space out of the trash, with everything in it. False if
    /// there's no such space there.
    restore => pub restore;
    /// Deletes a space for good, with everything in it. Only from the
    /// trash: false if there's no such space there.
    delete => pub delete;
}

/// The spaces in the board's trash `viewer` can see, most recently trashed
/// first.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedSpace>> {
    let rows = sqlx::query!(
        r#"SELECT s.id, s.kind AS "kind: SpaceKind", s.title, s.emoji, s.trashed_at AS "trashed_at!",
                  s.private_to IS NOT NULL AS "private!", s.members_only,
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url
           FROM spaces s
           LEFT JOIN users u ON u.id = s.trashed_by
           WHERE s.board_id = $1 AND s.trashed_at IS NOT NULL AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY s.trashed_at DESC, s.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedSpace {
            id: row.id,
            kind: row.kind,
            title: row.title,
            emoji: row.emoji,
            private: row.private,
            members_only: row.members_only,
            trashed_at: row.trashed_at,
            trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        })
        .collect())
}

/// A space anyone may see (a wiki, or a diagram, slides or study space):
/// public, and neither it nor its board gone. `None` otherwise, whether or
/// not it exists, so private ones can't be told from missing ones. With
/// its pages (a study space's notes), and its diagrams, presentations or
/// decks (`PublicWiki::items`).
pub async fn public_wiki(db: &PgPool, id: Uuid) -> sqlx::Result<Option<PublicWiki>> {
    let Some(row) = sqlx::query!(
        r#"SELECT s.id, s.board_id, s.kind AS "kind: SpaceKind", s.title, s.emoji, s.is_public, b.name AS board_name,
                  s.private_to, s.created_by, NULL::uuid[] AS members,
                  (SELECT p.id FROM board_pages p WHERE p.id = s.home_page_id AND p.trashed_at IS NULL
                     AND NOT page_limited(p.id)) AS home_page_id, 0::bigint AS "count!"
           FROM spaces s JOIN boards b ON b.id = s.board_id
           WHERE s.id = $1 AND s.is_public AND s.trashed_at IS NULL"#,
        id,
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let board_name = row.board_name.clone();
    let mut space = space!(row);
    let pages = sqlx::query_as!(
        PageSummary,
        // Pages with a limit (or in one that has) aren't for the public.
        r#"SELECT id, space_id, parent_id, title, emoji, is_template, limit_level AS "limit: PageLimit", updated_at
         FROM board_pages
         WHERE space_id = $1 AND trashed_at IS NULL AND NOT page_limited(id)
         ORDER BY position, created_at, id"#,
        id,
    )
    .fetch_all(db)
    .await?;
    let items = super::items::in_space(db, &space).await?;
    space.count = (pages.len() + items.len()) as i64;
    Ok(Some(PublicWiki { space, board_name, pages, items }))
}
