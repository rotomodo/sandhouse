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
use sqlx::{Acquire, PgConnection, PgExecutor, PgPool, Postgres, types::Uuid};

use super::{Affects, boards::lock_board};
use models::{
    diagram::DIAGRAM,
    latex::LATEX,
    order::insert_before,
    page::PAGE,
    sketch::SKETCH,
    slides::PRESENTATION,
    space::{PublicWiki, Space, SpaceKind, TrashedSpace, Visibility},
    space_doc::Kind,
    study::DECK,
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

/// The kind of document a space of `kind` counts (`Space::count`), if it
/// counts documents: a todo board counts open work items and an app space
/// its app.
fn counted(kind: SpaceKind) -> Option<&'static dyn Kind> {
    match kind {
        SpaceKind::Pages | SpaceKind::Wiki => Some(&PAGE),
        SpaceKind::Study => Some(&DECK),
        SpaceKind::Diagram => Some(&DIAGRAM),
        SpaceKind::Draw => Some(&SKETCH),
        SpaceKind::Slides => Some(&PRESENTATION),
        SpaceKind::Latex => Some(&LATEX),
        SpaceKind::Todo | SpaceKind::App => None,
    }
}

/// What a todo board has, of what it may only have so many of.
pub(super) struct TodoHas {
    pub labels: i64,
    pub cycles: i64,
}

/// Locks todo board `space` on `board` (out of the trash) in `tx`, so
/// two adding to it at once take turns and can't both take its last
/// place, and counts what it has once it's held. `None` if there's no
/// such todo board.
pub(super) async fn lock_todo(tx: &mut PgConnection, board: Uuid, space: Uuid) -> sqlx::Result<Option<TodoHas>> {
    let todo = sqlx::query_scalar!(
        "SELECT id FROM spaces WHERE id = $2 AND board_id = $1 AND kind = 'todo' AND trashed_at IS NULL FOR UPDATE",
        board,
        space,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if todo.is_none() {
        return Ok(None);
    }
    // A statement of its own, so it sees what whoever held it before added.
    let has = sqlx::query_as!(
        TodoHas,
        r#"SELECT (SELECT count(*) FROM work_item_labels WHERE space_id = $1) AS "labels!",
                  (SELECT count(*) FROM work_item_cycles WHERE space_id = $1) AS "cycles!""#,
        space,
    )
    .fetch_one(&mut *tx)
    .await?;
    Ok(Some(has))
}

/// The ids of the spaces `list` gives, and nothing else of them: what a
/// sync needs to know which documents `viewer` sees.
pub async fn visible_ids(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar!(
        "SELECT s.id FROM spaces s
         WHERE s.board_id = $1 AND s.trashed_at IS NULL AND space_visible(s.id, s.private_to, s.members_only, $2)",
        board,
        viewer,
    )
    .fetch_all(db)
    .await
}

/// The board's spaces `viewer` can see (shared ones, their own private
/// ones and members-only ones they're on), but those in the trash, in their order, each with how much is in
/// it.
pub async fn list(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<Space>> {
    // `counted`, as two arrays SQL pairs up.
    let (spaces, docs): (Vec<SpaceKind>, Vec<&str>) =
        SpaceKind::ALL.iter().filter_map(|&space| Some((space, counted(space)?.name()))).unzip();
    let rows = sqlx::query!(
        r#"SELECT s.id, s.board_id, s.kind AS "kind: SpaceKind", s.title, s.emoji, s.is_public,
                  s.private_to, s.created_by, space_member_ids(s.id, s.members_only) AS members,
                  (SELECT p.id FROM space_docs p WHERE p.id = s.home_page_id AND p.trashed_at IS NULL)
                  AS home_page_id,
                  CASE s.kind
                      WHEN 'todo' THEN (SELECT count(*) FROM work_items w
                                        WHERE w.space_id = s.id AND w.trashed_at IS NULL
                                          AND w.state NOT IN ('done', 'cancelled'))
                      WHEN 'app' THEN (SELECT count(*) FROM space_apps a WHERE a.space_id = s.id)
                      ELSE (SELECT count(*) FROM space_docs d
                            WHERE d.space_id = s.id AND d.trashed_at IS NULL
                              AND d.kind = (SELECT c.doc FROM unnest($3::space_kind[], $4::text[]) AS c (space, doc)
                                            WHERE c.space = s.kind))
                  END AS "count!"
           FROM spaces s
           WHERE s.board_id = $1 AND s.trashed_at IS NULL AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY s.position, s.created_at, s.id"#,
        board,
        viewer,
        &spaces as &[SpaceKind],
        &docs as &[&str],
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

pub async fn find(
    db: impl PgExecutor<'_>,
    board: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<(Space, Option<DateTime<Utc>>)>> {
    let row = sqlx::query!(
        r#"SELECT s.id, s.board_id, s.kind AS "kind: SpaceKind", s.title, s.emoji, s.is_public, s.trashed_at,
                  s.private_to, s.created_by, space_member_ids(s.id, s.members_only) AS members,
                  (SELECT p.id FROM space_docs p WHERE p.id = s.home_page_id AND p.trashed_at IS NULL) AS home_page_id,
                  0::bigint AS "count!"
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
                OR EXISTS (SELECT 1 FROM space_docs p
                           WHERE p.id = $3 AND p.space_id = s.id AND p.kind = $4 AND p.trashed_at IS NULL))",
        board,
        id,
        page,
        PAGE.name(),
    )
    .one(db)
    .await
}

/// A new title and emoji (`None` for the kind's icon). False if there's no
/// such space, or it's in the trash. Already validated.
pub async fn update(
    db: impl PgExecutor<'_>,
    board: Uuid,
    id: Uuid,
    title: &str,
    emoji: Option<&str>,
) -> sqlx::Result<bool> {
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

/// Makes a space private to `by`, members only (`members`, which callers
/// make sure include `by`), the board's, or public. Clears what the new
/// level doesn't have: a list, `private_to`, `is_public`; and inbox notices
/// about its work items for whoever can't see it now. False if there's no
/// such space out of the trash (or, for public, of a kind that can be).
/// Callers check who may.
pub async fn set_visibility(
    db: impl Acquire<'_, Database = Postgres>,
    board: Uuid,
    id: Uuid,
    to: &Visibility,
    by: Uuid,
) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let (private_to, members_only, public) = match to {
        Visibility::Private => (Some(by), false, false),
        Visibility::Members(_) => (None, true, false),
        Visibility::Board => (None, false, false),
        Visibility::Public => (None, false, true),
    };
    let publishable: Vec<SpaceKind> = SpaceKind::ALL.into_iter().filter(|kind| kind.can_be_public()).collect();
    let updated = sqlx::query!(
        "UPDATE spaces SET private_to = $3, members_only = $4, is_public = $5
         WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL
           AND (NOT $5 OR kind = ANY($6))",
        board,
        id,
        private_to,
        members_only,
        public,
        &publishable as &[SpaceKind],
    )
    .any(&mut *tx)
    .await?;
    if !updated {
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

/// How `viewer` sees the space holding `thing` on `board`. One query:
/// finding the space and reading its rule go together, since this is
/// checked before nearly everything done inside a board.
pub async fn sight(db: &PgPool, board: Uuid, thing: Holder, viewer: Uuid) -> sqlx::Result<Sight> {
    // Which table `thing` is in, and its id there (`any` kind of space
    // document, or the one named).
    let (what, id, number) = match thing {
        Holder::Space(id) => ("space", Some(id), None),
        Holder::WorkItem(number) => ("work_item", None, Some(number)),
        Holder::Page(id) => ("page", Some(id), None),
        Holder::Deck(id) => ("deck", Some(id), None),
        Holder::Quiz(id) => ("quiz", Some(id), None),
        Holder::Diagram(id) => ("diagram", Some(id), None),
        Holder::Presentation(id) => ("slides", Some(id), None),
        Holder::LatexDoc(id) => ("latex", Some(id), None),
        Holder::SpaceDoc(id) => ("any", Some(id), None),
    };
    let row = sqlx::query!(
        r#"SELECT private_to, members_only,
                  EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = s.id AND m.user_id = $5) AS "listed!"
           FROM spaces s
           WHERE s.board_id = $1 AND s.id = CASE $2::text
               WHEN 'space' THEN $3
               WHEN 'work_item' THEN (SELECT w.space_id FROM work_items w WHERE w.board_id = $1 AND w.number = $4)
               ELSE (SELECT d.space_id FROM space_docs d
                     WHERE d.board_id = $1 AND d.id = $3 AND ($2 = 'any' OR d.kind = $2))
           END"#,
        board,
        what,
        id,
        number,
        viewer,
    )
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(Sight::Shared);
    };
    Ok(sight_of(row.private_to, row.members_only, row.listed, viewer))
}

/// How `viewer` sees a space by its rule: private to someone, members
/// only, and whether they're on its list.
fn sight_of(private_to: Option<Uuid>, members_only: bool, listed: bool, viewer: Uuid) -> Sight {
    match (private_to, members_only) {
        (Some(owner), _) if owner == viewer => Sight::Own,
        (Some(_), _) => Sight::Hidden,
        (None, true) if listed => Sight::Listed,
        (None, true) => Sight::Hidden,
        (None, false) => Sight::Shared,
    }
}

/// `sight` of each of space documents `docs` on `board` there is, in one
/// query (in no particular order); one that isn't there is `Shared`, as
/// `sight` has it.
pub async fn doc_sights(db: &PgPool, board: Uuid, docs: &[Uuid], viewer: Uuid) -> sqlx::Result<Vec<(Uuid, Sight)>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, s.private_to, s.members_only,
                  EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = s.id AND m.user_id = $3) AS "listed!"
           FROM space_docs d JOIN spaces s ON s.id = d.space_id AND s.board_id = $1
           WHERE d.board_id = $1 AND d.id = ANY($2)"#,
        board,
        docs,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, sight_of(row.private_to, row.members_only, row.listed, viewer))).collect())
}

/// Which of `docs` (space documents on `board`) `viewer` can't see, as
/// `sight` would find them `Hidden`, in one query rather than one each.
pub async fn hidden_docs(db: &PgPool, board: Uuid, docs: &[Uuid], viewer: Uuid) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar!(
        "SELECT d.id FROM space_docs d JOIN spaces s ON s.id = d.space_id
         WHERE d.board_id = $1 AND d.id = ANY($2) AND s.board_id = $1
           AND NOT space_visible(s.id, s.private_to, s.members_only, $3)",
        board,
        docs,
        viewer,
    )
    .fetch_all(db)
    .await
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

/// Moves a space, and everything in it, to the trash. False if there's no
/// such space, or it's there already.
pub async fn trash(db: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE spaces SET trashed_at = now(), trashed_by = $3
         WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL",
        board,
        id,
        by,
    )
    .one(db)
    .await
}

/// Takes a space out of the trash, with everything in it. False if there's
/// no such space there.
pub async fn restore(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE spaces SET trashed_at = NULL, trashed_by = NULL
         WHERE board_id = $1 AND id = $2 AND trashed_at IS NOT NULL",
        board,
        id,
    )
    .one(db)
    .await
}

/// Deletes a space for good, with everything in it. Only from the trash:
/// false if there's no such space there.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("DELETE FROM spaces WHERE board_id = $1 AND id = $2 AND trashed_at IS NOT NULL", board, id)
        .one(db)
        .await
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
                  (SELECT p.id FROM space_docs p WHERE p.id = s.home_page_id AND p.trashed_at IS NULL)
                  AS home_page_id, 0::bigint AS "count!"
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
    let pages = super::pages::in_space(db, id).await?;
    let items = super::items::in_space(db, &space).await?;
    space.count = (pages.len() + items.len()) as i64;
    Ok(Some(PublicWiki { space, board_name, pages, items }))
}
