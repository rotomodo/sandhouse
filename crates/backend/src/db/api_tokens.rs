//! Personal access tokens (`models::token`), for MCP clients, and checking
//! any token `/mcp` gets, OAuth ones included (made in `db::oauth`). Only a
//! hash of each is stored (`auth::session::hash_token`, as for sessions).

use chrono::{DateTime, Utc};
use sqlx::{PgExecutor, PgPool, types::Uuid};

use super::Affects;
use models::token::{ApiToken, NewToken, TokenAccess, TokenBoard};

/// Adds a token for `user` and returns it as their list shows it. Callers
/// validate the input, check the boards are theirs, and make the secret.
pub async fn create(db: &PgPool, user: Uuid, input: &NewToken, hash: &[u8], prefix: &str) -> sqlx::Result<Uuid> {
    sqlx::query_scalar!(
        "INSERT INTO api_tokens (user_id, name, token_hash, prefix, access, board_ids, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(days => $7::int))
         RETURNING id",
        user,
        input.name,
        hash,
        prefix,
        input.access.slug(),
        input.boards.as_deref(),
        input.expires_in_days.map(|days| days as i32),
    )
    .fetch_one(db)
    .await
}

/// What came of `create_capped`.
#[derive(Debug)]
pub enum Created {
    /// Made, as its owner's list shows it.
    Token(ApiToken),
    /// It names a board its owner isn't on.
    NotOnBoards,
    /// Its owner has as many live tokens as they may.
    TooMany,
}

/// Adds a token for `user`, as `create`, if they're on every board it
/// names and have fewer than `max` live tokens, and returns it as their
/// list shows it. The count is taken with their row locked, so two at
/// once can't both pass it. Callers validate (and normalize) the input and
/// make the secret.
pub async fn create_capped(
    db: &PgPool,
    user: Uuid,
    input: &NewToken,
    hash: &[u8],
    prefix: &str,
    max: i64,
) -> sqlx::Result<Created> {
    let mut tx = db.begin().await?;
    sqlx::query!("SELECT id FROM users WHERE id = $1 FOR UPDATE", user).fetch_optional(&mut *tx).await?;
    if let Some(boards) = &input.boards {
        let on = sqlx::query_scalar!(
            r#"SELECT count(DISTINCT board_id) AS "count!" FROM board_members
               WHERE user_id = $1 AND board_id = ANY($2) AND joined_at IS NOT NULL"#,
            user,
            &boards[..],
        )
        .fetch_one(&mut *tx)
        .await?;
        let mut named = boards.clone();
        named.sort_unstable();
        named.dedup();
        if on != named.len() as i64 {
            return Ok(Created::NotOnBoards);
        }
    }
    if count(&mut *tx, user).await? >= max {
        return Ok(Created::TooMany);
    }
    let row = sqlx::query_as!(
        TokenRow,
        r#"WITH t AS (
               INSERT INTO api_tokens (user_id, name, token_hash, prefix, access, board_ids, expires_at)
               VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(days => $7::int))
               RETURNING id, name, prefix, access, created_at, last_used_at, expires_at, board_ids
           )
           SELECT t.id AS "id!", t.name AS "name!", t.prefix AS "prefix!", t.access AS "access!",
                  t.created_at AS "created_at!", t.last_used_at AS "last_used_at?", t.expires_at AS "expires_at?",
                  t.board_ids AS "board_ids?",
                  (SELECT array_agg(b.name ORDER BY i.n) FROM unnest(t.board_ids) WITH ORDINALITY AS i (id, n)
                   LEFT JOIN boards b ON b.id = i.id) AS "board_names?: Vec<Option<String>>"
           FROM t"#,
        user,
        input.name,
        hash,
        prefix,
        input.access.slug(),
        input.boards.as_deref(),
        input.expires_in_days.map(|days| days as i32),
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Created::Token(row.into()))
}

/// A token as its owner's list reads it.
struct TokenRow {
    id: Uuid,
    name: String,
    prefix: String,
    access: String,
    created_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
    expires_at: Option<DateTime<Utc>>,
    board_ids: Option<Vec<Uuid>>,
    /// The names of `board_ids`, in their order; `None` for a deleted one.
    board_names: Option<Vec<Option<String>>>,
}

impl From<TokenRow> for ApiToken {
    fn from(row: TokenRow) -> Self {
        let names = row.board_names.unwrap_or_default();
        ApiToken {
            id: row.id,
            name: row.name,
            prefix: row.prefix,
            access: TokenAccess::from_slug(&row.access).unwrap_or_default(),
            boards: row.board_ids.map(|ids| {
                ids.into_iter()
                    .enumerate()
                    .map(|(i, id)| TokenBoard { id, name: names.get(i).cloned().flatten() })
                    .collect()
            }),
            created_at: row.created_at,
            last_used_at: row.last_used_at,
            expires_at: row.expires_at,
        }
    }
}

/// `user`'s tokens that aren't revoked, newest first; expired ones too,
/// so they can see and remove them.
pub async fn list(db: &PgPool, user: Uuid) -> sqlx::Result<Vec<ApiToken>> {
    let rows = sqlx::query_as!(
        TokenRow,
        r#"SELECT t.id, t.name, t.prefix, t.access, t.created_at, t.last_used_at, t.expires_at,
                  t.board_ids,
                  (SELECT array_agg(b.name ORDER BY i.n) FROM unnest(t.board_ids) WITH ORDINALITY AS i (id, n)
                   LEFT JOIN boards b ON b.id = i.id) AS "board_names: Vec<Option<String>>"
           FROM api_tokens t
           WHERE t.user_id = $1 AND t.revoked_at IS NULL AND t.kind = 'personal'
           ORDER BY t.created_at DESC, t.id"#,
        user,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(ApiToken::from).collect())
}

/// Revokes one of `user`'s tokens: it stops working at once. False if
/// it isn't theirs, or was revoked already.
pub async fn revoke(db: &PgPool, user: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE api_tokens SET revoked_at = now() WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
        id,
        user,
    )
    .one(db)
    .await
}

/// A token in use, as the MCP server needs it, or the website's own
/// session for an agent in the browser (WebMCP, `mcp::browser`), which
/// has no token but goes through every other MCP check.
#[derive(Clone, Debug)]
pub struct Bearer {
    /// `None` for the browser's session (WebMCP).
    pub token_id: Option<Uuid>,
    pub user_id: Uuid,
    pub access: TokenAccess,
    /// `None` for all the user's boards.
    pub boards: Option<Vec<Uuid>>,
    /// Whether the user's email is verified (writes need it, as in the app).
    pub verified: bool,
}

impl Bearer {
    pub fn allows_board(&self, board: Uuid) -> bool {
        self.boards.as_ref().is_none_or(|boards| boards.contains(&board))
    }
}

/// Who a token acts for, if it's live: not revoked, not expired, and its
/// user not suspended. Notes that it was used (at most once a minute, so a
/// busy client doesn't write on every call).
pub async fn authenticate(db: &PgPool, hash: &[u8]) -> sqlx::Result<Option<Bearer>> {
    let row = sqlx::query!(
        r#"SELECT t.id, t.user_id, t.access, t.board_ids, t.last_used_at, u.email_verified
           FROM api_tokens t JOIN users u ON u.id = t.user_id
           WHERE t.token_hash = $1 AND t.revoked_at IS NULL
             AND (t.expires_at IS NULL OR t.expires_at > now())
             AND u.suspended_at IS NULL"#,
        hash,
    )
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    if row.last_used_at.is_none_or(|at: DateTime<Utc>| at < Utc::now() - chrono::Duration::minutes(1)) {
        // An OAuth token's app shows when it was last used on the account
        // page, through its grant (tokens there come and go every hour).
        sqlx::query!(
            "WITH t AS (UPDATE api_tokens SET last_used_at = now() WHERE id = $1 RETURNING grant_id)
             UPDATE oauth_grants g SET last_used_at = now() FROM t WHERE g.id = t.grant_id",
            row.id,
        )
        .execute(db)
        .await?;
    }
    Ok(Some(Bearer {
        token_id: Some(row.id),
        user_id: row.user_id,
        access: TokenAccess::from_slug(&row.access).unwrap_or_default(),
        boards: row.board_ids,
        verified: row.email_verified,
    }))
}

/// How many live personal tokens `user` has, to cap them. (Connected
/// apps' tokens don't count; see `db::oauth`.)
pub async fn count(db: impl PgExecutor<'_>, user: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM api_tokens WHERE user_id = $1 AND revoked_at IS NULL AND kind = 'personal'"#,
        user,
    )
    .fetch_one(db)
    .await
}
