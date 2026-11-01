//! Stored vectors (see migrations/*_embeddings.sql): what the worker keeps up
//! to date, and the nearest-neighbour queries discovery runs on them.
//!
//! Every function takes the model id, so vectors from different models never
//! meet. Distances are cosine (`<=>`): 0 is the same direction, 2 opposite.

use chrono::{DateTime, Utc};
use pgvector::HalfVector;
use sqlx::{PgPool, types::Uuid};

use models::{discovery::PersonMatch, post::PostKind, user::PublicUser};
use crate::embed::text::OwnPost;

// ---------------------------------------------------------------------------
// For the worker
// ---------------------------------------------------------------------------

/// A post whose vector is missing or may be out of date.
pub struct PostSource {
    pub id: Uuid,
    pub kind: PostKind,
    pub title: String,
    pub body: String,
    pub looking_for: Vec<String>,
    pub updated_at: DateTime<Utc>,
    /// Of the text behind the stored vector, if there is one.
    pub content_hash: Option<Vec<u8>>,
}

/// Posts without a vector from `model`, or edited since theirs was checked,
/// oldest change first: for the sweep, which queues them.
pub async fn stale_posts(db: &PgPool, model: &str, limit: i64) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar!(
        "SELECT p.id
         FROM posts p
         LEFT JOIN post_embeddings e ON e.post_id = p.id AND e.model = $1
         WHERE e.post_id IS NULL OR e.source_version < p.updated_at
         ORDER BY p.updated_at
         LIMIT $2",
        model,
        limit,
    )
    .fetch_all(db)
    .await
}

/// These posts as they are now, to embed (those that still exist).
pub async fn post_sources(db: &PgPool, model: &str, ids: &[Uuid]) -> sqlx::Result<Vec<PostSource>> {
    sqlx::query_as!(
        PostSource,
        r#"SELECT p.id, p.kind AS "kind: PostKind", p.title, p.body, p.looking_for, p.updated_at,
                  e.content_hash AS "content_hash?"
           FROM posts p
           LEFT JOIN post_embeddings e ON e.post_id = p.id AND e.model = $1
           WHERE p.id = ANY($2)"#,
        model,
        ids,
    )
    .fetch_all(db)
    .await
}

pub async fn save_post(
    db: &PgPool,
    post: Uuid,
    model: &str,
    content_hash: &[u8],
    version: DateTime<Utc>,
    embedding: &HalfVector,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO post_embeddings (post_id, model, content_hash, source_version, embedding)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (post_id, model) DO UPDATE
         SET content_hash = EXCLUDED.content_hash, source_version = EXCLUDED.source_version,
             embedding = EXCLUDED.embedding, embedded_at = now()",
        post,
        model,
        content_hash,
        version,
        embedding as _,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The post changed, but not its text: the vector stands.
pub async fn check_post(db: &PgPool, post: Uuid, model: &str, version: DateTime<Utc>) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE post_embeddings SET source_version = $3 WHERE post_id = $1 AND model = $2",
        post,
        model,
        version,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// A person whose vector is missing or may be out of date.
pub struct UserSource {
    pub id: Uuid,
    pub bio: Option<String>,
    /// Their interests (see `db::interests`); empty without any.
    pub kinds: Vec<PostKind>,
    pub tags: Vec<String>,
    /// From their match card (`db::match_profiles`), as slugs. What they
    /// seek isn't embedded (`embed::text::card`).
    pub brings: Vec<String>,
    pub brings_other: String,
    pub major: String,
    /// The newest of their own, their interests', their match card's and
    /// their posts' `updated_at`.
    pub version: DateTime<Utc>,
    pub content_hash: Option<Vec<u8>>,
}

/// People with something to embed (a bio, interests or an open post) but no vector
/// from `model`; people whose profile or posts changed since theirs was
/// checked; and anyone not checked for a day, which catches what the version
/// can't see, like a deleted post. For the sweep, which queues them.
pub async fn stale_users(db: &PgPool, model: &str, limit: i64) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar!(
        r#"SELECT u.id
           FROM users u
           LEFT JOIN user_interests i ON i.user_id = u.id
           LEFT JOIN user_match_profiles m ON m.user_id = u.id
           CROSS JOIN LATERAL (
               SELECT GREATEST(u.updated_at, i.updated_at, m.updated_at,
                               (SELECT max(p.updated_at) FROM posts p WHERE p.author_id = u.id)) AS version
           ) v
           LEFT JOIN user_embeddings e ON e.user_id = u.id AND e.model = $1
           WHERE (e.user_id IS NULL AND (u.bio IS NOT NULL
                     OR cardinality(i.kinds) > 0 OR cardinality(i.tags) > 0
                     OR cardinality(m.brings) > 0 OR m.brings_other <> '' OR m.major <> ''
                     OR EXISTS (SELECT 1 FROM posts p WHERE p.author_id = u.id AND p.status = 'open')))
              OR e.source_version < v.version
              OR e.checked_at < now() - interval '1 day'
           ORDER BY v.version
           LIMIT $2"#,
        model,
        limit,
    )
    .fetch_all(db)
    .await
}

/// These people as they are now, to embed (those that still exist).
pub async fn user_sources(db: &PgPool, model: &str, ids: &[Uuid]) -> sqlx::Result<Vec<UserSource>> {
    sqlx::query_as!(
        UserSource,
        r#"SELECT u.id, u.bio,
                  COALESCE(i.kinds, '{}') AS "kinds!: Vec<PostKind>", COALESCE(i.tags, '{}') AS "tags!",
                  COALESCE(m.brings, '{}') AS "brings!", COALESCE(m.brings_other, '') AS "brings_other!",
                  COALESCE(m.major, '') AS "major!",
                  v.version AS "version!", e.content_hash AS "content_hash?"
           FROM users u
           LEFT JOIN user_interests i ON i.user_id = u.id
           LEFT JOIN user_match_profiles m ON m.user_id = u.id
           CROSS JOIN LATERAL (
               SELECT GREATEST(u.updated_at, i.updated_at, m.updated_at,
                               (SELECT max(p.updated_at) FROM posts p WHERE p.author_id = u.id)) AS version
           ) v
           LEFT JOIN user_embeddings e ON e.user_id = u.id AND e.model = $1
           WHERE u.id = ANY($2)"#,
        model,
        ids,
    )
    .fetch_all(db)
    .await
}

/// What a person's open posts are about, newest first, for their profile
/// text.
pub async fn open_posts_of(db: &PgPool, user: Uuid, limit: i64) -> sqlx::Result<Vec<OwnPost>> {
    sqlx::query_as!(
        OwnPost,
        "SELECT title, looking_for FROM posts
         WHERE author_id = $1 AND status = 'open'
         ORDER BY created_at DESC
         LIMIT $2",
        user,
        limit,
    )
    .fetch_all(db)
    .await
}

pub async fn save_user(
    db: &PgPool,
    user: Uuid,
    model: &str,
    content_hash: &[u8],
    version: DateTime<Utc>,
    embedding: &HalfVector,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO user_embeddings (user_id, model, content_hash, source_version, embedding)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (user_id, model) DO UPDATE
         SET content_hash = EXCLUDED.content_hash, source_version = EXCLUDED.source_version,
             embedding = EXCLUDED.embedding, checked_at = now(), embedded_at = now()",
        user,
        model,
        content_hash,
        version,
        embedding as _,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn check_user(db: &PgPool, user: Uuid, model: &str, version: DateTime<Utc>) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE user_embeddings SET source_version = $3, checked_at = now()
         WHERE user_id = $1 AND model = $2",
        user,
        model,
        version,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// They've nothing left to embed (bio cleared, posts closed).
pub async fn delete_user(db: &PgPool, user: Uuid, model: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM user_embeddings WHERE user_id = $1 AND model = $2", user, model)
        .execute(db)
        .await?;
    Ok(())
}

/// A board whose vector is missing or may be out of date.
pub struct BoardSource {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub updated_at: DateTime<Utc>,
    pub content_hash: Option<Vec<u8>>,
}

/// Boards without a vector from `model`, or changed since theirs was
/// checked: for the sweep, which queues them.
pub async fn stale_boards(db: &PgPool, model: &str, limit: i64) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar!(
        "SELECT b.id
         FROM boards b
         LEFT JOIN board_embeddings e ON e.board_id = b.id AND e.model = $1
         WHERE e.board_id IS NULL OR e.source_version < b.updated_at
         ORDER BY b.updated_at
         LIMIT $2",
        model,
        limit,
    )
    .fetch_all(db)
    .await
}

pub async fn board_sources(db: &PgPool, model: &str, ids: &[Uuid]) -> sqlx::Result<Vec<BoardSource>> {
    sqlx::query_as!(
        BoardSource,
        r#"SELECT b.id, b.name, b.description, b.updated_at, e.content_hash AS "content_hash?"
           FROM boards b
           LEFT JOIN board_embeddings e ON e.board_id = b.id AND e.model = $1
           WHERE b.id = ANY($2)"#,
        model,
        ids,
    )
    .fetch_all(db)
    .await
}

pub async fn save_board(
    db: &PgPool,
    board: Uuid,
    model: &str,
    content_hash: &[u8],
    version: DateTime<Utc>,
    embedding: &HalfVector,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO board_embeddings (board_id, model, content_hash, source_version, embedding)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (board_id, model) DO UPDATE
         SET content_hash = EXCLUDED.content_hash, source_version = EXCLUDED.source_version,
             embedding = EXCLUDED.embedding, embedded_at = now()",
        board,
        model,
        content_hash,
        version,
        embedding as _,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The board changed, but not its name or description: the vector stands.
pub async fn check_board(db: &PgPool, board: Uuid, model: &str, version: DateTime<Utc>) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE board_embeddings SET source_version = $3 WHERE board_id = $1 AND model = $2",
        board,
        model,
        version,
    )
    .execute(db)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// For discovery
// ---------------------------------------------------------------------------

pub async fn post_vector(db: &PgPool, model: &str, post: Uuid) -> sqlx::Result<Option<HalfVector>> {
    sqlx::query_scalar!(
        r#"SELECT embedding AS "embedding: HalfVector" FROM post_embeddings WHERE post_id = $1 AND model = $2"#,
        post,
        model,
    )
    .fetch_optional(db)
    .await
}

pub async fn user_vector(db: &PgPool, model: &str, user: Uuid) -> sqlx::Result<Option<HalfVector>> {
    sqlx::query_scalar!(
        r#"SELECT embedding AS "embedding: HalfVector" FROM user_embeddings WHERE user_id = $1 AND model = $2"#,
        user,
        model,
    )
    .fetch_optional(db)
    .await
}

/// The average of the posts someone opened, liked or responded to in the
/// last `days`: what they actually go for, as opposed to what their profile
/// says. `None` before they've done any of that.
pub async fn taste_vector(db: &PgPool, model: &str, user: Uuid, days: i32) -> sqlx::Result<Option<HalfVector>> {
    sqlx::query_scalar!(
        r#"SELECT avg(e.embedding) AS "taste: HalfVector"
           FROM events ev
           JOIN post_embeddings e ON e.post_id = ev.post_id AND e.model = $1
           WHERE ev.user_id = $2
             AND ev.kind IN ('open', 'like', 'respond')
             AND ev.created_at > now() - make_interval(days => $3)"#,
        model,
        user,
        days,
    )
    .fetch_one(db)
    .await
}

/// What to leave out of `nearest_posts`.
#[derive(Default)]
pub struct NearestFilter {
    pub kind: Option<PostKind>,
    pub exclude_post: Option<Uuid>,
    pub exclude_author: Option<Uuid>,
}

/// Open posts nearest to `query`, nearest first, with their distances.
pub async fn nearest_posts(
    db: &PgPool,
    model: &str,
    query: &HalfVector,
    filter: &NearestFilter,
    limit: i64,
) -> sqlx::Result<Vec<(Uuid, f64)>> {
    let rows = sqlx::query!(
        r#"SELECT p.id, (e.embedding <=> $2) AS "distance!"
           FROM post_embeddings e JOIN posts p ON p.id = e.post_id
           WHERE e.model = $1
             AND p.status = 'open'
             AND ($3::post_kind IS NULL OR p.kind = $3)
             AND ($4::uuid IS NULL OR p.id <> $4)
             AND ($5::uuid IS NULL OR p.author_id <> $5)
           ORDER BY e.embedding <=> $2
           LIMIT $6"#,
        model,
        query as _,
        filter.kind as Option<PostKind>,
        filter.exclude_post,
        filter.exclude_author,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.distance)).collect())
}

/// People nearest to `query`, nearest first, leaving out `exclude`, anyone
/// blocked by or blocking someone in `exclude` (callers put the viewer
/// there), suspended accounts, and anyone without a username (there'd be
/// nothing to call them).
pub async fn nearest_people(
    db: &PgPool,
    model: &str,
    query: &HalfVector,
    exclude: &[Uuid],
    limit: i64,
) -> sqlx::Result<Vec<PersonMatch>> {
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url, u.bio
           FROM user_embeddings e JOIN users u ON u.id = e.user_id
           WHERE e.model = $1
             AND u.username IS NOT NULL
             AND NOT (u.id = ANY($3))
             AND u.suspended_at IS NULL
             AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_id = ANY($3) AND ub.blocked_id = u.id)
                    OR (ub.blocker_id = u.id AND ub.blocked_id = ANY($3)))
           ORDER BY e.embedding <=> $2
           LIMIT $4"#,
        model,
        query as _,
        exclude,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| PersonMatch {
            user: PublicUser::new(r.id, r.username, r.avatar_url),
            bio: r.bio,
        })
        .collect())
}
