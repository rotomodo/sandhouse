//! Comments on work items (`models::work_item::Comment`), oldest first.
//! Found through their item, by board and number, so one board's can't be
//! reached through another's; callers check the person may comment there.
//! Like their item, none can be added, changed or deleted while it (or its
//! todo board) is in the trash.
//!
//! Adding one tells, in their inbox (`NoticeKind::WorkItemComment`), whoever
//! it @mentions and whoever the item's assigned to: those on the board who
//! see its todo board, but the author.

use chrono::{DateTime, Utc};
use sqlx::{PgPool, types::Uuid};

use super::Affects;
use models::{channel::ChannelMessage, inbox::NoticeKind, user::PublicUser, work_item::Comment};

/// A comment row with its author's columns (`a_*`, nullable).
///
/// `add` and `edit` read the author with subqueries, not a `LEFT JOIN
/// users` on their `WITH … RETURNING`: sqlx reads a join's nullability off
/// the query plan, which there differs between a seeded database and CI's
/// empty one, so `.sqlx/` came out different in each. `author_id` is set
/// to NULL when the account goes, so it's the author's id as the join's was.
struct Row {
    id: Uuid,
    body: String,
    created_at: DateTime<Utc>,
    edited_at: Option<DateTime<Utc>>,
    a_id: Option<Uuid>,
    a_username: Option<String>,
    a_avatar_url: Option<String>,
}

impl From<Row> for Comment {
    fn from(row: Row) -> Self {
        Comment {
            id: row.id,
            author: PublicUser::maybe(row.a_id, row.a_username, row.a_avatar_url),
            body: row.body,
            created_at: row.created_at,
            edited_at: row.edited_at,
        }
    }
}

/// The item's comments, oldest first, in the trash or not.
pub async fn list(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<Vec<Comment>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT k.id, k.body, k.created_at, k.edited_at,
                  a.id AS "a_id?", a.username AS a_username, a.avatar_url AS a_avatar_url
           FROM work_item_comments k
           JOIN work_items w ON w.id = k.work_item_id
           LEFT JOIN users a ON a.id = k.author_id
           WHERE w.board_id = $1 AND w.number = $2
           ORDER BY k.created_at, k.id
           LIMIT 1000"#,
        board,
        number,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Comment::from).collect())
}

/// Adds `author`'s comment to the item, and tells whoever it @mentions and
/// whoever's on the item. `body` is already trimmed and checked. `None` if
/// there's no such item, or it's in the trash.
pub async fn add(db: &PgPool, board: Uuid, number: i32, author: Uuid, body: &str) -> sqlx::Result<Option<Comment>> {
    let mut tx = db.begin().await?;
    let Some(item) = sqlx::query!(
        "SELECT w.id, w.assignee_id FROM work_items w JOIN spaces s ON s.id = w.space_id
         WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        number,
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(None);
    };
    let row = sqlx::query_as!(
        Row,
        r#"WITH k AS (
               INSERT INTO work_item_comments (board_id, work_item_id, author_id, body)
               VALUES ($1, $2, $3, $4)
               RETURNING id, body, created_at, edited_at, author_id
           )
           SELECT k.id AS "id!", k.body AS "body!", k.created_at AS "created_at!", k.edited_at,
                  k.author_id AS "a_id?",
                  (SELECT u.username FROM users u WHERE u.id = k.author_id) AS "a_username?",
                  (SELECT u.avatar_url FROM users u WHERE u.id = k.author_id) AS "a_avatar_url?"
           FROM k"#,
        board,
        item.id,
        author,
        body,
    )
    .fetch_one(&mut *tx)
    .await?;
    let mentioned = ChannelMessage::mentioned(body);
    sqlx::query!(
        "INSERT INTO notifications (user_id, kind, board_id, actor_id, work_item_id, comment_id)
         SELECT m.user_id, $5, m.board_id, $3, w.id, $4
         FROM board_members m
         JOIN users u ON u.id = m.user_id
         JOIN work_items w ON w.id = $2
         JOIN spaces s ON s.id = w.space_id
         WHERE m.board_id = $1 AND m.joined_at IS NOT NULL AND m.user_id <> $3
           AND (lower(u.username) = ANY($6) OR m.user_id = $7)
           AND space_visible(s.id, s.private_to, s.members_only, m.user_id)",
        board,
        item.id,
        author,
        row.id,
        NoticeKind::WorkItemComment.slug(),
        &mentioned,
        item.assignee_id,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(row.into()))
}

/// Changes the text of `author`'s comment on the item, and notes when.
/// `body` is already trimmed and checked. `None` if there's no such
/// comment of theirs, or the item is in the trash.
pub async fn edit(
    db: &PgPool,
    board: Uuid,
    number: i32,
    id: Uuid,
    author: Uuid,
    body: &str,
) -> sqlx::Result<Option<Comment>> {
    let row = sqlx::query_as!(
        Row,
        r#"WITH k AS (
               UPDATE work_item_comments k SET body = $5, edited_at = now()
               FROM work_items w JOIN spaces s ON s.id = w.space_id
               WHERE k.id = $3 AND k.author_id = $4 AND k.work_item_id = w.id
                 AND w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL AND s.trashed_at IS NULL
               RETURNING k.id, k.body, k.created_at, k.edited_at, k.author_id
           )
           SELECT k.id AS "id!", k.body AS "body!", k.created_at AS "created_at!", k.edited_at,
                  k.author_id AS "a_id?",
                  (SELECT u.username FROM users u WHERE u.id = k.author_id) AS "a_username?",
                  (SELECT u.avatar_url FROM users u WHERE u.id = k.author_id) AS "a_avatar_url?"
           FROM k"#,
        board,
        number,
        id,
        author,
        body,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(Comment::from))
}

/// Who wrote a comment on the item: `Some(None)` for a deleted account,
/// `None` if there's no such comment there.
pub async fn author_of(db: &PgPool, board: Uuid, number: i32, id: Uuid) -> sqlx::Result<Option<Option<Uuid>>> {
    sqlx::query_scalar!(
        "SELECT k.author_id FROM work_item_comments k JOIN work_items w ON w.id = k.work_item_id
         WHERE k.id = $3 AND w.board_id = $1 AND w.number = $2",
        board,
        number,
        id,
    )
    .fetch_optional(db)
    .await
}

/// Deletes a comment on the item, and the notices about it. False if
/// there's no such comment there, or the item is in the trash.
pub async fn delete(db: &PgPool, board: Uuid, number: i32, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM work_item_comments k USING work_items w, spaces s
         WHERE k.id = $3 AND k.work_item_id = w.id AND s.id = w.space_id
           AND w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        number,
        id,
    )
    .one(db)
    .await
}
