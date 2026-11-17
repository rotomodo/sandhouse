//! OAuth for MCP clients (`backend::oauth`, docs/guides/mcp.md): the clients
//! that registered, sign-ins in progress, grants (someone saying yes to a
//! client), and the tokens a grant hands out. Codes and tokens are stored
//! only as hashes (`auth::session::hash_token`), like sessions.

use sqlx::{PgPool, types::Uuid};

use super::Affects;
use models::{
    oauth::ConnectedApp,
    token::{TokenAccess, TokenBoard},
};

/// How long someone has to answer the consent page.
const REQUEST_MINUTES: f64 = 10.0;
/// How long a code can wait to be exchanged.
const CODE_MINUTES: f64 = 5.0;
/// How long an access token lasts.
pub const ACCESS_TOKEN_SECONDS: i64 = 60 * 60;
/// How long a refresh token lasts unused. Each use replaces it with a new
/// one, so a client in use stays connected until it's disconnected.
const REFRESH_TOKEN_DAYS: f64 = 90.0;

/// A registered client.
#[derive(Clone, Debug)]
pub struct Client {
    pub id: String,
    pub name: String,
    pub redirect_uris: Vec<String>,
}

/// Registers a client. Callers check what it sent and make its id.
pub async fn register_client(db: &PgPool, id: &str, name: &str, redirect_uris: &[String]) -> sqlx::Result<()> {
    sqlx::query!("INSERT INTO oauth_clients (id, name, redirect_uris) VALUES ($1, $2, $3)", id, name, redirect_uris)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn client(db: &PgPool, id: &str) -> sqlx::Result<Option<Client>> {
    sqlx::query_as!(Client, "SELECT id, name, redirect_uris FROM oauth_clients WHERE id = $1", id)
        .fetch_optional(db)
        .await
}

/// A sign-in a client started, once `backend::oauth::authorize` has checked
/// it.
pub struct NewRequest<'a> {
    pub user: Uuid,
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub state: Option<&'a str>,
    pub code_challenge: &'a str,
    pub resource: &'a str,
    pub wants_write: bool,
}

/// Starts a sign-in; its id is the consent page's.
pub async fn start_request(db: &PgPool, request: &NewRequest<'_>) -> sqlx::Result<Uuid> {
    sqlx::query_scalar!(
        "INSERT INTO oauth_requests (user_id, client_id, redirect_uri, state, code_challenge, resource, wants_write)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         RETURNING id",
        request.user,
        request.client_id,
        request.redirect_uri,
        request.state,
        request.code_challenge,
        request.resource,
        request.wants_write,
    )
    .fetch_one(db)
    .await
}

/// A sign-in waiting on `user`'s answer.
pub struct PendingRequest {
    pub id: Uuid,
    pub client_name: String,
    pub redirect_uri: String,
    pub wants_write: bool,
}

/// `user`'s sign-in `id`, if it's still waiting for an answer. Someone
/// else's, an answered one and an expired one all look missing.
pub async fn pending_request(db: &PgPool, id: Uuid, user: Uuid) -> sqlx::Result<Option<PendingRequest>> {
    sqlx::query_as!(
        PendingRequest,
        "SELECT r.id, c.name AS client_name, r.redirect_uri, r.wants_write
         FROM oauth_requests r JOIN oauth_clients c ON c.id = r.client_id
         WHERE r.id = $1 AND r.user_id = $2 AND r.approved_at IS NULL
           AND r.created_at > now() - make_interval(mins => $3::float8::int)",
        id,
        user,
        REQUEST_MINUTES,
    )
    .fetch_optional(db)
    .await
}

/// Where to send someone back to after they answer.
#[derive(Debug, PartialEq)]
pub struct Answer {
    pub redirect_uri: String,
    pub state: Option<String>,
}

/// Says yes to `user`'s waiting sign-in `id`, with what they picked, and
/// gives it the code (by its hash). `None` if it isn't waiting any more.
/// Callers check the boards are theirs.
pub async fn approve(
    db: &PgPool,
    id: Uuid,
    user: Uuid,
    code_hash: &[u8],
    access: TokenAccess,
    boards: Option<&[Uuid]>,
) -> sqlx::Result<Option<Answer>> {
    let mut tx = db.begin().await?;
    let answer = sqlx::query!(
        "UPDATE oauth_requests SET approved_at = now(), code_hash = $3, access = $4, board_ids = $5
         WHERE id = $1 AND user_id = $2 AND approved_at IS NULL
           AND created_at > now() - make_interval(mins => $6::float8::int)
         RETURNING client_id, redirect_uri, state",
        id,
        user,
        code_hash,
        access.slug(),
        boards,
        REQUEST_MINUTES,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(answer) = answer else {
        return Ok(None);
    };
    sqlx::query!(
        "UPDATE oauth_clients SET approved_at = now() WHERE id = $1 AND approved_at IS NULL",
        answer.client_id,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(Answer { redirect_uri: answer.redirect_uri, state: answer.state }))
}

/// Says no to `user`'s waiting sign-in `id`, which is then forgotten.
pub async fn deny(db: &PgPool, id: Uuid, user: Uuid) -> sqlx::Result<Option<Answer>> {
    sqlx::query_as!(
        Answer,
        "DELETE FROM oauth_requests WHERE id = $1 AND user_id = $2 AND approved_at IS NULL
         RETURNING redirect_uri, state",
        id,
        user,
    )
    .fetch_optional(db)
    .await
}

/// An approved sign-in whose code was just used, for the token endpoint to
/// check against what the client sends.
#[derive(Clone, Debug)]
pub struct Code {
    pub request_id: Uuid,
    pub user_id: Uuid,
    pub client_id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub resource: String,
    pub access: TokenAccess,
    pub boards: Option<Vec<Uuid>>,
}

#[derive(Debug)]
pub enum Redeemed {
    /// First use, in time.
    Fresh(Code),
    /// Used before: whatever grant it made is gone now.
    Reused,
    /// No such code, or it waited too long.
    Unknown,
}

/// Uses the code with this hash, once. Whatever comes next (the client
/// doesn't match, PKCE fails), it can't be used again.
pub async fn redeem_code(db: &PgPool, code_hash: &[u8]) -> sqlx::Result<Redeemed> {
    let mut tx = db.begin().await?;
    let row = sqlx::query!(
        r#"SELECT id, user_id, client_id, redirect_uri, code_challenge, resource, access, board_ids,
                  used_at, grant_id,
                  (approved_at > now() - make_interval(mins => $2::float8::int)) AS "fresh!"
           FROM oauth_requests
           WHERE code_hash = $1 AND approved_at IS NOT NULL
           FOR UPDATE"#,
        code_hash,
        CODE_MINUTES,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        return Ok(Redeemed::Unknown);
    };
    if row.used_at.is_some() {
        // Someone has the code who shouldn't: take back what it gave.
        if let Some(grant) = row.grant_id {
            sqlx::query!("DELETE FROM oauth_grants WHERE id = $1", grant).execute(&mut *tx).await?;
            tracing::warn!(%grant, user_id = %row.user_id, "an OAuth code was used twice; its grant is revoked");
        }
        tx.commit().await?;
        return Ok(Redeemed::Reused);
    }
    sqlx::query!("UPDATE oauth_requests SET used_at = now() WHERE id = $1", row.id).execute(&mut *tx).await?;
    tx.commit().await?;
    if !row.fresh {
        return Ok(Redeemed::Unknown);
    }
    Ok(Redeemed::Fresh(Code {
        request_id: row.id,
        user_id: row.user_id,
        client_id: row.client_id,
        redirect_uri: row.redirect_uri,
        code_challenge: row.code_challenge,
        resource: row.resource,
        access: row.access.as_deref().and_then(TokenAccess::from_slug).unwrap_or_default(),
        boards: row.board_ids,
    }))
}

/// Makes the grant a used code stands for. `None` if its user has been
/// suspended since they said yes.
pub async fn create_grant(db: &PgPool, code: &Code) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    let grant = sqlx::query_scalar!(
        "INSERT INTO oauth_grants (user_id, client_id, access, board_ids, resource)
         SELECT u.id, $2, $3, $4, $5 FROM users u WHERE u.id = $1 AND u.suspended_at IS NULL
         RETURNING id",
        code.user_id,
        code.client_id,
        code.access.slug(),
        code.boards.as_deref(),
        code.resource,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(grant) = grant {
        sqlx::query!("UPDATE oauth_requests SET grant_id = $2 WHERE id = $1", code.request_id, grant)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(grant)
}

/// The secrets for a fresh pair of tokens, by their hashes.
pub struct NewTokens<'a> {
    pub access_hash: &'a [u8],
    /// The access token's first characters, as `api_tokens.prefix`.
    pub prefix: &'a str,
    pub refresh_hash: &'a [u8],
}

/// Stores a new access token and refresh token for `grant`, and answers
/// what they may do. `None` if the grant is gone.
pub async fn issue_tokens(db: &PgPool, grant: Uuid, tokens: &NewTokens<'_>) -> sqlx::Result<Option<TokenAccess>> {
    let mut tx = db.begin().await?;
    // Named after the app, cut to fit; it never shows in the token list,
    // which is personal tokens only.
    let access = sqlx::query_scalar!(
        "INSERT INTO api_tokens (user_id, name, token_hash, prefix, access, board_ids, kind, client_id, grant_id, expires_at)
         SELECT g.user_id, left(c.name, 60), $2, $3, g.access, g.board_ids, 'oauth', g.client_id, g.id,
                now() + make_interval(secs => $4::float8)
         FROM oauth_grants g JOIN oauth_clients c ON c.id = g.client_id
         WHERE g.id = $1
         RETURNING access",
        grant,
        tokens.access_hash,
        tokens.prefix,
        ACCESS_TOKEN_SECONDS as f64,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(access) = access else {
        return Ok(None);
    };
    sqlx::query!(
        "INSERT INTO oauth_refresh_tokens (token_hash, grant_id, expires_at)
         VALUES ($1, $2, now() + make_interval(days => $3::float8::int))",
        tokens.refresh_hash,
        grant,
        REFRESH_TOKEN_DAYS,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(TokenAccess::from_slug(&access))
}

#[derive(Debug, PartialEq)]
pub enum Refreshed {
    /// Good for one new pair of tokens for this grant.
    Grant(Uuid),
    /// Used before: it leaked, so the grant is gone.
    Reused,
    /// Unknown, expired, another client's, or its user is suspended.
    Invalid,
}

/// Uses the refresh token with this hash, once, for `client_id`.
pub async fn use_refresh_token(db: &PgPool, hash: &[u8], client_id: &str) -> sqlx::Result<Refreshed> {
    let mut tx = db.begin().await?;
    let row = sqlx::query!(
        r#"SELECT r.grant_id, r.used_at, g.client_id,
                  (r.expires_at > now()) AS "live!", (u.suspended_at IS NULL) AS "active!"
           FROM oauth_refresh_tokens r
           JOIN oauth_grants g ON g.id = r.grant_id
           JOIN users u ON u.id = g.user_id
           WHERE r.token_hash = $1
           FOR UPDATE OF r"#,
        hash,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        return Ok(Refreshed::Invalid);
    };
    if row.client_id != client_id {
        return Ok(Refreshed::Invalid);
    }
    if row.used_at.is_some() {
        sqlx::query!("DELETE FROM oauth_grants WHERE id = $1", row.grant_id).execute(&mut *tx).await?;
        tx.commit().await?;
        tracing::warn!(grant = %row.grant_id, "an OAuth refresh token was used twice; its grant is revoked");
        return Ok(Refreshed::Reused);
    }
    if !row.live || !row.active {
        return Ok(Refreshed::Invalid);
    }
    sqlx::query!("UPDATE oauth_refresh_tokens SET used_at = now() WHERE token_hash = $1", hash)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Refreshed::Grant(row.grant_id))
}

/// Revokes the OAuth token with this hash (RFC 7009): a refresh token
/// takes its whole grant along, an access token only itself. Anything else
/// is ignored.
pub async fn revoke_token(db: &PgPool, hash: &[u8]) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query!(
        "DELETE FROM oauth_grants WHERE id IN (SELECT grant_id FROM oauth_refresh_tokens WHERE token_hash = $1)",
        hash,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE api_tokens SET revoked_at = now() WHERE token_hash = $1 AND kind = 'oauth' AND revoked_at IS NULL",
        hash,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// The apps `user` has connected, newest first.
pub async fn connected_apps(db: &PgPool, user: Uuid) -> sqlx::Result<Vec<ConnectedApp>> {
    let rows = sqlx::query!(
        r#"SELECT g.id, c.name AS client_name, g.access, g.board_ids, g.created_at, g.last_used_at,
                  (SELECT array_agg(b.name ORDER BY i.n) FROM unnest(g.board_ids) WITH ORDINALITY AS i (id, n)
                   LEFT JOIN boards b ON b.id = i.id) AS "board_names: Vec<Option<String>>"
           FROM oauth_grants g JOIN oauth_clients c ON c.id = g.client_id
           WHERE g.user_id = $1
           ORDER BY g.created_at DESC, g.id"#,
        user,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let names = row.board_names.unwrap_or_default();
            ConnectedApp {
                id: row.id,
                client_name: row.client_name,
                access: TokenAccess::from_slug(&row.access).unwrap_or_default(),
                boards: row.board_ids.map(|ids| {
                    ids.into_iter()
                        .enumerate()
                        .map(|(i, id)| TokenBoard { id, name: names.get(i).cloned().flatten() })
                        .collect()
                }),
                connected_at: row.created_at,
                last_used_at: row.last_used_at,
            }
        })
        .collect())
}

/// Disconnects one of `user`'s apps: its grant and every token it holds go
/// at once. False if it isn't theirs, or is gone already.
pub async fn disconnect(db: &PgPool, user: Uuid, grant: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("DELETE FROM oauth_grants WHERE id = $1 AND user_id = $2", grant, user).one(db).await
}

/// Clears out what's no use any more: sign-ins over a day old, expired
/// refresh tokens and access tokens, and clients nobody approved within a
/// day of registering (most are abandoned attempts). Returns how many rows
/// went.
pub async fn prune(db: &PgPool) -> sqlx::Result<u64> {
    let mut count = 0;
    count += sqlx::query!("DELETE FROM oauth_requests WHERE created_at < now() - interval '1 day'")
        .execute(db)
        .await?
        .rows_affected();
    count +=
        sqlx::query!("DELETE FROM oauth_refresh_tokens WHERE expires_at < now()").execute(db).await?.rows_affected();
    count += sqlx::query!("DELETE FROM api_tokens WHERE kind = 'oauth' AND expires_at < now() - interval '1 day'")
        .execute(db)
        .await?
        .rows_affected();
    count +=
        sqlx::query!("DELETE FROM oauth_clients WHERE approved_at IS NULL AND created_at < now() - interval '1 day'")
            .execute(db)
            .await?
            .rows_affected();
    Ok(count)
}
