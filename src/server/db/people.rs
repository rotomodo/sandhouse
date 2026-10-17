//! Discover's People view (`models::person`).

use pgvector::HalfVector;
use sqlx::{PgPool, types::Uuid};

use crate::models::{friend::Friendship, person::Person, post::PostKind, user::PublicUser};

/// What narrows the People view.
#[derive(Clone, Debug, Default)]
pub struct PeopleFilter<'a> {
    /// Into this kind: picked it at sign-up, or have an open post of it.
    pub kind: Option<PostKind>,
    /// Searched for: a name, a word in their bio, one of their tags, or (with
    /// `text_vector`) near what it means.
    pub text: Option<&'a str>,
    pub text_vector: Option<&'a HalfVector>,
}

/// How near a person's vector has to be to the searched text's to count as
/// a match without the words in it. The same bar as post search's
/// (`api::posts::search`).
const TEXT_WITHIN: f64 = 0.72;

/// People for `viewer` (`None` signed out) to meet: nearest to `rank_by`
/// first when it's given (their profile's vector, or the search's), the
/// newest otherwise. Leaves out the viewer, people either side has blocked,
/// suspended accounts and anyone without a username. Each comes with where
/// the viewer stands with them.
pub async fn discover(
    db: &PgPool,
    model: &str,
    viewer: Option<Uuid>,
    rank_by: Option<&HalfVector>,
    filter: &PeopleFilter<'_>,
    limit: i64,
) -> sqlx::Result<Vec<Person>> {
    let text = filter.text.unwrap_or("").trim();
    // A substring, with LIKE's own wildcards taken literally.
    let like = format!("%{}%", text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url, u.bio,
                  COALESCE(i.kinds, '{}') AS "kinds!: Vec<PostKind>",
                  COALESCE(i.tags, '{}') AS "tags!",
                  (SELECT count(*) FROM posts p WHERE p.author_id = u.id AND p.status = 'open') AS "open_posts!",
                  f.requested_by AS "requested_by?", f.accepted_at
           FROM users u
           LEFT JOIN user_interests i ON i.user_id = u.id
           LEFT JOIN user_embeddings e ON e.user_id = u.id AND e.model = $1
           LEFT JOIN friendships f ON f.user_low = LEAST(u.id, $2) AND f.user_high = GREATEST(u.id, $2)
           WHERE u.username IS NOT NULL
             AND u.suspended_at IS NULL
             AND ($2::uuid IS NULL OR u.id <> $2)
             AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_id = $2 AND ub.blocked_id = u.id)
                    OR (ub.blocker_id = u.id AND ub.blocked_id = $2))
             AND ($4::post_kind IS NULL
                  OR $4 = ANY(i.kinds)
                  OR EXISTS (SELECT 1 FROM posts p WHERE p.author_id = u.id AND p.status = 'open' AND p.kind = $4))
             AND ($5 = ''
                  OR u.username ILIKE $6
                  OR u.bio ILIKE $6
                  OR lower($5) = ANY(SELECT lower(tag) FROM unnest(i.tags) AS tag)
                  OR ($7::halfvec IS NOT NULL AND e.embedding <=> $7 < $8))
           ORDER BY (e.embedding <=> $3) ASC NULLS LAST, u.created_at DESC, u.id
           LIMIT $9"#,
        model,
        viewer,
        rank_by as _,
        filter.kind as Option<PostKind>,
        text,
        like,
        filter.text_vector as _,
        TEXT_WITHIN,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Person {
            friendship: match (viewer, row.requested_by, row.accepted_at) {
                (None, _, _) | (_, None, _) => Friendship::None,
                (_, Some(_), Some(_)) => Friendship::Friends,
                (Some(me), Some(by), None) if by == me => Friendship::Requested,
                _ => Friendship::Incoming,
            },
            user: PublicUser { id: row.id, username: row.username, avatar_url: row.avatar_url },
            bio: row.bio,
            kinds: row.kinds,
            tags: row.tags,
            open_posts: row.open_posts,
        })
        .collect())
}
