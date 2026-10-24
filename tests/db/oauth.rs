//! OAuth for MCP clients (`db::oauth`): a client registers, someone says
//! yes, the code is traded for tokens once, refresh tokens rotate, and
//! reusing either takes everything back.

use ant::{
    models::token::{NewToken, TokenAccess},
    server::{
        auth::session::hash_token,
        db::{
            api_tokens, boards,
            oauth::{self, Code, NewRequest, NewTokens, Redeemed, Refreshed},
        },
    },
};
use sqlx::{PgPool, types::Uuid};

use crate::user;

const CLIENT: &str = "sh_client_test";
const REDIRECT: &str = "http://localhost/callback";
const RESOURCE: &str = "http://localhost:8035/mcp";

async fn register(db: &PgPool) {
    oauth::register_client(db, CLIENT, "Claude Code", &[REDIRECT.to_owned()]).await.unwrap();
}

/// Starts a sign-in for `user` and approves it with `code`.
async fn approved(db: &PgPool, user: Uuid, code: &str, access: TokenAccess, boards: Option<&[Uuid]>) -> Uuid {
    let request = NewRequest {
        user,
        client_id: CLIENT,
        redirect_uri: REDIRECT,
        state: Some("xyz"),
        code_challenge: "challenge",
        resource: RESOURCE,
        wants_write: true,
    };
    let id = oauth::start_request(db, &request).await.unwrap();
    let answer = oauth::approve(db, id, user, &hash_token(code), access, boards).await.unwrap().expect("waiting");
    assert_eq!((answer.redirect_uri.as_str(), answer.state.as_deref()), (REDIRECT, Some("xyz")));
    id
}

async fn redeem(db: &PgPool, code: &str) -> Code {
    match oauth::redeem_code(db, &hash_token(code)).await.unwrap() {
        Redeemed::Fresh(code) => code,
        other => panic!("expected a fresh code, got {other:?}"),
    }
}

/// Issues tokens named `name`, returning the access and refresh secrets.
async fn issue(db: &PgPool, grant: Uuid, name: &str) -> (String, String) {
    let access = format!("sh_oat_{name}");
    let refresh = format!("sh_ort_{name}");
    let tokens = NewTokens { access_hash: &hash_token(&access), prefix: "sh_oat_x", refresh_hash: &hash_token(&refresh) };
    oauth::issue_tokens(db, grant, &tokens).await.unwrap().expect("grant exists");
    (access, refresh)
}

#[sqlx::test]
async fn a_code_becomes_tokens_that_work_like_a_personal_token(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    register(&pool).await;
    let request = approved(&pool, maya.id, "code-1", TokenAccess::Write, Some(&[puzzle])).await;

    let code = redeem(&pool, "code-1").await;
    assert_eq!((code.request_id, code.user_id, code.client_id.as_str()), (request, maya.id, CLIENT));
    assert_eq!((code.access, code.boards.clone()), (TokenAccess::Write, Some(vec![puzzle])));
    assert_eq!((code.redirect_uri.as_str(), code.code_challenge.as_str(), code.resource.as_str()), (REDIRECT, "challenge", RESOURCE));

    let grant = oauth::create_grant(&pool, &code).await.unwrap().expect("not suspended");
    let (access, _) = issue(&pool, grant, "one").await;
    let bearer = api_tokens::authenticate(&pool, &hash_token(&access)).await.unwrap().expect("live");
    assert_eq!((bearer.user_id, bearer.access), (maya.id, TokenAccess::Write));
    assert!(bearer.allows_board(puzzle));

    let apps = oauth::connected_apps(&pool, maya.id).await.unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!((apps[0].id, apps[0].client_name.as_str(), apps[0].access), (grant, "Claude Code", TokenAccess::Write));
    assert_eq!(apps[0].boards.as_ref().unwrap()[0].name.as_deref(), Some("Co-op puzzle game"));
    assert!(apps[0].last_used_at.is_some(), "using a token marks its app used");

    // OAuth tokens are neither listed with nor counted against personal ones.
    assert!(api_tokens::list(&pool, maya.id).await.unwrap().is_empty());
    assert_eq!(api_tokens::count(&pool, maya.id).await.unwrap(), 0);
    let personal = NewToken { name: "Script".into(), access: TokenAccess::Read, boards: None, expires_in_days: None };
    api_tokens::create(&pool, maya.id, &personal, &hash_token("sh_pat_x"), "sh_pat_x").await.unwrap();
    assert_eq!(api_tokens::count(&pool, maya.id).await.unwrap(), 1);
}

#[sqlx::test]
async fn a_code_works_once_and_a_second_use_takes_back_its_grant(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    register(&pool).await;
    approved(&pool, maya.id, "code-1", TokenAccess::Read, None).await;
    let code = redeem(&pool, "code-1").await;
    let grant = oauth::create_grant(&pool, &code).await.unwrap().unwrap();
    let (access, _) = issue(&pool, grant, "one").await;

    assert!(matches!(oauth::redeem_code(&pool, &hash_token("code-1")).await.unwrap(), Redeemed::Reused));
    assert!(oauth::connected_apps(&pool, maya.id).await.unwrap().is_empty(), "the grant is gone");
    assert!(api_tokens::authenticate(&pool, &hash_token(&access)).await.unwrap().is_none(), "and its tokens");
    assert!(matches!(oauth::redeem_code(&pool, &hash_token("never-issued")).await.unwrap(), Redeemed::Unknown));
}

#[sqlx::test]
async fn stale_codes_and_requests_are_refused(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    register(&pool).await;

    // A code that waited too long.
    let id = approved(&pool, maya.id, "code-old", TokenAccess::Read, None).await;
    sqlx::query("UPDATE oauth_requests SET approved_at = now() - interval '6 minutes' WHERE id = $1").bind(id).execute(&pool).await.unwrap();
    assert!(matches!(oauth::redeem_code(&pool, &hash_token("code-old")).await.unwrap(), Redeemed::Unknown));

    // A consent page answered too late, or by someone else.
    let request = NewRequest {
        user: maya.id,
        client_id: CLIENT,
        redirect_uri: REDIRECT,
        state: None,
        code_challenge: "c",
        resource: RESOURCE,
        wants_write: false,
    };
    let id = oauth::start_request(&pool, &request).await.unwrap();
    let pending = oauth::pending_request(&pool, id, maya.id).await.unwrap().expect("waiting");
    assert_eq!((pending.client_name.as_str(), pending.wants_write), ("Claude Code", false));
    assert!(oauth::pending_request(&pool, id, sam.id).await.unwrap().is_none(), "someone else's");
    assert!(oauth::approve(&pool, id, sam.id, &hash_token("c2"), TokenAccess::Read, None).await.unwrap().is_none());
    assert!(oauth::deny(&pool, id, sam.id).await.unwrap().is_none());
    sqlx::query("UPDATE oauth_requests SET created_at = now() - interval '11 minutes' WHERE id = $1").bind(id).execute(&pool).await.unwrap();
    assert!(oauth::pending_request(&pool, id, maya.id).await.unwrap().is_none());
    assert!(oauth::approve(&pool, id, maya.id, &hash_token("c3"), TokenAccess::Read, None).await.unwrap().is_none());

    // Saying no forgets it.
    let id = oauth::start_request(&pool, &request).await.unwrap();
    assert!(oauth::deny(&pool, id, maya.id).await.unwrap().is_some());
    assert!(oauth::pending_request(&pool, id, maya.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn refresh_tokens_rotate_and_a_reused_one_revokes_everything(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    register(&pool).await;
    approved(&pool, maya.id, "code-1", TokenAccess::Write, None).await;
    let grant = oauth::create_grant(&pool, &redeem(&pool, "code-1").await).await.unwrap().unwrap();
    let (_, first) = issue(&pool, grant, "one").await;

    // Only for the client it was issued to.
    assert_eq!(oauth::use_refresh_token(&pool, &hash_token(&first), "sh_client_other").await.unwrap(), Refreshed::Invalid);
    assert_eq!(oauth::use_refresh_token(&pool, &hash_token(&first), CLIENT).await.unwrap(), Refreshed::Grant(grant));
    let (second_access, _) = issue(&pool, grant, "two").await;
    assert!(api_tokens::authenticate(&pool, &hash_token(&second_access)).await.unwrap().is_some());

    // The first one again: it leaked, so the connection goes.
    assert_eq!(oauth::use_refresh_token(&pool, &hash_token(&first), CLIENT).await.unwrap(), Refreshed::Reused);
    assert!(api_tokens::authenticate(&pool, &hash_token(&second_access)).await.unwrap().is_none());
    assert!(oauth::connected_apps(&pool, maya.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn suspended_users_and_expired_refresh_tokens_get_nothing(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    register(&pool).await;
    approved(&pool, maya.id, "code-1", TokenAccess::Read, None).await;
    let grant = oauth::create_grant(&pool, &redeem(&pool, "code-1").await).await.unwrap().unwrap();
    let (_, refresh) = issue(&pool, grant, "one").await;

    sqlx::query("UPDATE oauth_refresh_tokens SET expires_at = now() - interval '1 second'").execute(&pool).await.unwrap();
    assert_eq!(oauth::use_refresh_token(&pool, &hash_token(&refresh), CLIENT).await.unwrap(), Refreshed::Invalid);

    let (_, refresh) = issue(&pool, grant, "two").await;
    sqlx::query("UPDATE users SET suspended_at = now() WHERE id = $1").bind(maya.id).execute(&pool).await.unwrap();
    assert_eq!(oauth::use_refresh_token(&pool, &hash_token(&refresh), CLIENT).await.unwrap(), Refreshed::Invalid);
    approved(&pool, maya.id, "code-2", TokenAccess::Read, None).await;
    assert!(oauth::create_grant(&pool, &redeem(&pool, "code-2").await).await.unwrap().is_none());
}

#[sqlx::test]
async fn disconnecting_or_revoking_stops_an_app(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    register(&pool).await;
    approved(&pool, maya.id, "code-1", TokenAccess::Read, None).await;
    let grant = oauth::create_grant(&pool, &redeem(&pool, "code-1").await).await.unwrap().unwrap();
    let (access, refresh) = issue(&pool, grant, "one").await;

    // Revoking the access token stops only it.
    oauth::revoke_token(&pool, &hash_token(&access)).await.unwrap();
    assert!(api_tokens::authenticate(&pool, &hash_token(&access)).await.unwrap().is_none());
    assert_eq!(oauth::connected_apps(&pool, maya.id).await.unwrap().len(), 1);
    // Revoking the refresh token ends the connection.
    oauth::revoke_token(&pool, &hash_token(&refresh)).await.unwrap();
    assert!(oauth::connected_apps(&pool, maya.id).await.unwrap().is_empty());

    approved(&pool, maya.id, "code-2", TokenAccess::Read, None).await;
    let grant = oauth::create_grant(&pool, &redeem(&pool, "code-2").await).await.unwrap().unwrap();
    let (access, _) = issue(&pool, grant, "two").await;
    assert!(!oauth::disconnect(&pool, sam.id, grant).await.unwrap(), "not sam's");
    assert!(oauth::disconnect(&pool, maya.id, grant).await.unwrap());
    assert!(!oauth::disconnect(&pool, maya.id, grant).await.unwrap(), "only once");
    assert!(api_tokens::authenticate(&pool, &hash_token(&access)).await.unwrap().is_none());
}

#[sqlx::test]
async fn pruning_keeps_approved_clients(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    register(&pool).await;
    approved(&pool, maya.id, "code-1", TokenAccess::Read, None).await;
    oauth::register_client(&pool, "sh_client_abandoned", "Nobody", &[REDIRECT.to_owned()]).await.unwrap();
    sqlx::query("UPDATE oauth_clients SET created_at = now() - interval '2 days'").execute(&pool).await.unwrap();
    sqlx::query("UPDATE oauth_requests SET created_at = now() - interval '2 days'").execute(&pool).await.unwrap();

    oauth::prune(&pool).await.unwrap();
    assert!(oauth::client(&pool, CLIENT).await.unwrap().is_some(), "someone said yes to it once");
    assert!(oauth::client(&pool, "sh_client_abandoned").await.unwrap().is_none());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_requests").fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0);
}
