use chrono::{DateTime, Utc};
use sqlx::{PgExecutor, PgPool, types::Uuid};

use super::Affects;
use crate::db::boards;
use models::{
    board::{BoardImageKind, BoardSummary, JoinPolicy, Visibility},
    post::{Post, PostInput, PostKind, PostStatus},
    user::PublicUser,
};

/// Which posts `list` returns. The default is the browse page: every open
/// post, newest first.
#[derive(Debug, Default)]
pub struct PostFilter {
    pub kind: Option<PostKind>,
    /// Full-text search over title and description.
    pub text: Option<String>,
    /// One author's posts, closed ones included.
    pub author: Option<Uuid>,
    /// Only posts created before this; the last post of one page is the
    /// cursor for the next.
    pub before: Option<DateTime<Utc>>,
}

struct PostRow {
    id: Uuid,
    author_id: Uuid,
    author_username: Option<String>,
    author_avatar_url: Option<String>,
    kind: PostKind,
    status: PostStatus,
    title: String,
    body: String,
    image_url: Option<String>,
    like_count: i64,
    comment_count: i64,
    liked: bool,
    mine: bool,
    board_id: Option<Uuid>,
    board_name: Option<String>,
    board_color: Option<i16>,
    board_visibility: Option<String>,
    board_join_policy: Option<String>,
    board_icon_version: Option<i64>,
    board_member_count: i64,
    board_membership: Option<String>,
    board_pending_count: i64,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<PostRow> for Post {
    fn from(row: PostRow) -> Self {
        Post {
            id: row.id,
            author: PublicUser::new(row.author_id, row.author_username, row.author_avatar_url),
            kind: row.kind,
            status: row.status,
            title: row.title,
            body: row.body,
            legacy_tags: Default::default(),
            image_url: row.image_url,
            like_count: row.like_count,
            comment_count: row.comment_count,
            liked: row.liked,
            mine: row.mine,
            board: row.board_id.zip(row.board_name).map(|(id, name)| BoardSummary {
                id,
                name,
                image_url: row.board_icon_version.map(|version| BoardImageKind::Icon.url(id, version)),
                color: row.board_color,
                join_policy: JoinPolicy::from_slug(row.board_join_policy.as_deref().unwrap_or_default())
                    .effective(Visibility::from_slug(row.board_visibility.as_deref().unwrap_or_default())),
                member_count: row.board_member_count,
                membership: boards::membership_from(row.board_membership.as_deref()),
                pending_count: row.board_pending_count,
                manages: false,
                can_post: false,
            }),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// The one query that reads posts, so `find` and `list` can't disagree on
/// what a post looks like. `viewer` decides `liked`. Closed posts only show
/// up when asked for by id or by author. Posts by suspended accounts never
/// show, nor posts between the viewer and someone either of them blocked.
async fn select(
    db: impl PgExecutor<'_>,
    viewer: Option<Uuid>,
    id: Option<Uuid>,
    ids: Option<&[Uuid]>,
    filter: &PostFilter,
    limit: i64,
) -> sqlx::Result<Vec<Post>> {
    let rows = sqlx::query_as!(
        PostRow,
        r#"SELECT p.id, p.author_id, u.username AS author_username,
                  u.avatar_url AS author_avatar_url,
                  p.kind AS "kind: PostKind", p.status AS "status: PostStatus",
                  p.title, p.body, p.image_url,
                  (SELECT count(*) FROM post_likes l WHERE l.post_id = p.id) AS "like_count!",
                  (SELECT count(*) FROM post_comments c WHERE c.post_id = p.id) AS "comment_count!",
                  EXISTS (SELECT 1 FROM post_likes l WHERE l.post_id = p.id AND l.user_id = $1) AS "liked!",
                  COALESCE(p.author_id = $1, false) AS "mine!",
                  p.board_id, b.name AS "board_name?", b.color AS "board_color?",
                  b.visibility AS "board_visibility?", b.join_policy AS "board_join_policy?",
                  (SELECT (extract(epoch FROM i.updated_at) * 1000)::bigint FROM board_images i
                   WHERE i.board_id = p.board_id AND i.kind = 'icon') AS board_icon_version,
                  (SELECT count(*) FROM board_members m
                   WHERE m.board_id = p.board_id AND m.joined_at IS NOT NULL) AS "board_member_count!",
                  (SELECT CASE WHEN m.joined_at IS NULL THEN 'requested'
                               WHEN m.user_id = b.owner_id THEN 'owner' ELSE 'member' END FROM board_members m
                   WHERE m.board_id = p.board_id AND m.user_id = $1) AS board_membership,
                  CASE WHEN b.owner_id = $1
                       THEN (SELECT count(*) FROM board_members m
                             WHERE m.board_id = p.board_id AND m.joined_at IS NULL AND m.declined_at IS NULL)
                       ELSE 0 END AS "board_pending_count!",
                  p.created_at, p.updated_at
           FROM posts p
           JOIN users u ON u.id = p.author_id
           LEFT JOIN boards b ON b.id = p.board_id
           WHERE u.suspended_at IS NULL
             AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_id = $1 AND ub.blocked_id = p.author_id)
                    OR (ub.blocker_id = p.author_id AND ub.blocked_id = $1))
             AND ($2::uuid IS NULL OR p.id = $2)
             AND ($3::uuid IS NULL OR p.author_id = $3)
             AND (p.status = 'open' OR $2 IS NOT NULL OR $3 IS NOT NULL)
             AND ($4::post_kind IS NULL OR p.kind = $4)
             AND ($5::text IS NULL OR p.search @@ websearch_to_tsquery('english', $5))
             AND ($6::timestamptz IS NULL OR p.created_at < $6)
             AND ($8::uuid[] IS NULL OR p.id = ANY($8))
           ORDER BY p.created_at DESC
           LIMIT $7"#,
        viewer,
        id,
        filter.author,
        filter.kind as Option<PostKind>,
        filter.text,
        filter.before,
        limit,
        ids,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Post::from).collect())
}

pub async fn find(db: &PgPool, viewer: Option<Uuid>, id: Uuid) -> sqlx::Result<Option<Post>> {
    Ok(select(db, viewer, Some(id), None, &PostFilter::default(), 1).await?.pop())
}

pub async fn list(db: &PgPool, viewer: Option<Uuid>, filter: &PostFilter, limit: i64) -> sqlx::Result<Vec<Post>> {
    select(db, viewer, None, None, filter, limit).await
}

/// The open ones among `ids`, in the order given (a ranking from search or
/// discovery).
pub async fn find_many(db: &PgPool, viewer: Option<Uuid>, ids: &[Uuid]) -> sqlx::Result<Vec<Post>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut posts = select(db, viewer, None, Some(ids), &PostFilter::default(), ids.len() as i64).await?;
    posts.sort_by_key(|post| ids.iter().position(|id| *id == post.id));
    Ok(posts)
}

/// Open posts matching `text` by keyword, best match first: the keyword half
/// of search, ranked for fusing with the semantic half.
pub async fn keyword_ranked(db: &PgPool, text: &str, kind: Option<PostKind>, limit: i64) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar!(
        r#"SELECT p.id
           FROM posts p, websearch_to_tsquery('english', $1) q
           WHERE p.status = 'open'
             AND p.search @@ q
             AND ($2::post_kind IS NULL OR p.kind = $2)
           ORDER BY ts_rank_cd(p.search, q) DESC, p.created_at DESC
           LIMIT $3"#,
        text,
        kind as Option<PostKind>,
        limit,
    )
    .fetch_all(db)
    .await
}

/// Who wrote a post and whether it's open, for permission checks.
pub async fn author_and_status(db: &PgPool, id: Uuid) -> sqlx::Result<Option<(Uuid, PostStatus)>> {
    let row = sqlx::query!(r#"SELECT author_id, status AS "status: PostStatus" FROM posts WHERE id = $1"#, id)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|r| (r.author_id, r.status)))
}

/// Links the post to `board` if given; callers check the author owns it.
pub async fn create(
    db: impl PgExecutor<'_>,
    author: Uuid,
    input: &PostInput,
    board: Option<Uuid>,
) -> sqlx::Result<Uuid> {
    let id = sqlx::query_scalar!(
        "INSERT INTO posts (author_id, kind, title, body, image_url, board_id)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id",
        author,
        input.kind as PostKind,
        input.title,
        input.body,
        input.image_url,
        board,
    )
    .fetch_one(db)
    .await?;
    Ok(id)
}

// Writes below match on the author too, so they're no-ops (false) on someone
// else's post; callers turn that into a 404.

pub async fn update(db: impl PgExecutor<'_>, id: Uuid, author: Uuid, input: &PostInput) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE posts SET kind = $3, title = $4, body = $5, image_url = $6
         WHERE id = $1 AND author_id = $2",
        id,
        author,
        input.kind as PostKind,
        input.title,
        input.body,
        input.image_url,
    )
    .one(db)
    .await
}

/// `create`, and the new post as its author sees it, in one transaction.
pub async fn publish(db: &PgPool, author: Uuid, input: &PostInput, board: Option<Uuid>) -> sqlx::Result<Post> {
    let mut tx = db.begin().await?;
    let id = create(&mut *tx, author, input, board).await?;
    let post = select(&mut *tx, Some(author), Some(id), None, &PostFilter::default(), 1).await?.pop();
    tx.commit().await?;
    post.ok_or(sqlx::Error::RowNotFound)
}

/// `update`, and the post as its author sees it now, in one transaction.
/// `None` if it isn't theirs.
pub async fn edit(db: &PgPool, id: Uuid, author: Uuid, input: &PostInput) -> sqlx::Result<Option<Post>> {
    let mut tx = db.begin().await?;
    if !update(&mut *tx, id, author, input).await? {
        return Ok(None);
    }
    let post = select(&mut *tx, Some(author), Some(id), None, &PostFilter::default(), 1).await?.pop();
    tx.commit().await?;
    Ok(post)
}

pub async fn set_status(db: &PgPool, id: Uuid, author: Uuid, status: PostStatus) -> sqlx::Result<bool> {
    sqlx::query!("UPDATE posts SET status = $3 WHERE id = $1 AND author_id = $2", id, author, status as PostStatus,)
        .one(db)
        .await
}

pub async fn delete(db: &PgPool, id: Uuid, author: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("DELETE FROM posts WHERE id = $1 AND author_id = $2", id, author).one(db).await
}

/// Idempotent: liking twice is still one like.
pub async fn like(db: &PgPool, post: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!("INSERT INTO post_likes (post_id, user_id) VALUES ($1, $2) ON CONFLICT DO NOTHING", post, user,)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn unlike(db: &PgPool, post: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM post_likes WHERE post_id = $1 AND user_id = $2", post, user).execute(db).await?;
    Ok(())
}
