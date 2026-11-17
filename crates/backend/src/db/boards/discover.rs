//! Discover's Boards view: public boards to find and join.

use pgvector::HalfVector;
use sqlx::{PgPool, types::Uuid};

use models::{
    board::{BoardImageKind, BoardSummary, JoinPolicy, Visibility},
    discovery::ListedBoard,
    user::PublicUser,
};

/// What narrows the Boards view.
#[derive(Clone, Debug, Default)]
pub struct BoardSearch<'a> {
    /// Searched for: a word in the board's name or description, its owner's
    /// name, or (with `text_vector`) near what it means.
    pub text: Option<&'a str>,
    pub text_vector: Option<&'a HalfVector>,
}

/// How near a board's vector has to be to the searched text's to count as
/// a match without the words in it. Measured on the seed boards: boards
/// about what was searched for sat 0.47-0.72 from the query ("video
/// games" to the co-op puzzle game the farthest), unrelated ones 0.739 and
/// up, and gibberish's best hit at 0.75. Worth re-checking once there are
/// real boards.
pub const TEXT_WITHIN: f64 = 0.73;

/// Public boards for `viewer` (`None` signed out), nearest to `rank_by`
/// first when it's given (the viewer's profile vector, or the search's),
/// the most recently changed otherwise. Leaves out boards the viewer is
/// on (asking to join doesn't count), boards whose owner is suspended,
/// and boards between the viewer and someone either of them blocked.
pub async fn discover(
    db: &PgPool,
    model: &str,
    viewer: Option<Uuid>,
    rank_by: Option<&HalfVector>,
    search: &BoardSearch<'_>,
    limit: i64,
) -> sqlx::Result<Vec<ListedBoard>> {
    let text = search.text.unwrap_or("").trim();
    // A substring, with LIKE's own wildcards taken literally.
    let like = format!("%{}%", text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let rows = sqlx::query!(
        r#"SELECT b.id, b.name, b.description, b.color, b.join_policy AS "join_policy: JoinPolicy",
                  b.owner_id, u.username, u.avatar_url,
                  (SELECT (extract(epoch FROM i.updated_at) * 1000)::bigint FROM board_images i
                   WHERE i.board_id = b.id AND i.kind = 'icon') AS icon_version,
                  (SELECT count(*) FROM board_members m
                   WHERE m.board_id = b.id AND m.joined_at IS NOT NULL) AS "member_count!",
                  (SELECT count(*) FROM posts p
                   WHERE p.board_id = b.id AND p.status = 'open') AS "open_posts!",
                  EXISTS (SELECT 1 FROM board_members m
                          WHERE m.board_id = b.id AND m.user_id = $2 AND m.joined_at IS NULL) AS "requested!"
           FROM boards b
           JOIN users u ON u.id = b.owner_id
           LEFT JOIN board_embeddings e ON e.board_id = b.id AND e.model = $1
           WHERE b.visibility = 'public'
             AND u.suspended_at IS NULL
             AND NOT EXISTS (SELECT 1 FROM board_members m
                             WHERE m.board_id = b.id AND m.user_id = $2 AND m.joined_at IS NOT NULL)
             AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_id = $2 AND ub.blocked_id = b.owner_id)
                    OR (ub.blocker_id = b.owner_id AND ub.blocked_id = $2))
             AND ($4 = ''
                  OR b.name ILIKE $5 OR b.description ILIKE $5 OR u.username ILIKE $5
                  OR ($6::halfvec IS NOT NULL AND e.embedding <=> $6 < $7))
           ORDER BY (e.embedding <=> $3) ASC NULLS LAST, b.updated_at DESC, b.id
           LIMIT $8"#,
        model,
        viewer,
        rank_by as _,
        text,
        like,
        search.text_vector as _,
        TEXT_WITHIN,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| ListedBoard {
            board: BoardSummary {
                id: row.id,
                name: row.name,
                image_url: row.icon_version.map(|version| BoardImageKind::Icon.url(row.id, version)),
                color: row.color,
                join_policy: row.join_policy.effective(Visibility::Public),
                member_count: row.member_count,
                membership: super::membership_from(row.requested.then_some("requested")),
                pending_count: 0,
                can_post: false,
                manages: false,
            },
            description: row.description,
            owner: PublicUser::new(row.owner_id, row.username, row.avatar_url),
            open_posts: row.open_posts,
        })
        .collect())
}
