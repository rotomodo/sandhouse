//! Personal access tokens for MCP clients (`db::api_tokens`), the board's
//! MCP switch, and the searches MCP tools use.

use backend::{
    auth::session::hash_token,
    db::{api_tokens, boards, pages, space_docs, work_items},
};
use models::{
    page::PAGE,
    token::{NewToken, TokenAccess},
    work_item::{WorkItemInput, WorkItemState},
};
use sqlx::PgPool;

use crate::{ANYONE, notes, todo, user};

fn input(name: &str, access: TokenAccess) -> NewToken {
    NewToken { name: name.into(), access, boards: None, expires_in_days: Some(30) }
}

#[sqlx::test]
async fn a_token_authenticates_until_revoked(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let hash = hash_token("sh_pat_secret");
    let id =
        api_tokens::create(&pool, maya.id, &input("Claude", TokenAccess::Write), &hash, "sh_pat_secr").await.unwrap();

    let listed = api_tokens::list(&pool, maya.id).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].id, listed[0].access, listed[0].boards.clone()), (id, TokenAccess::Write, None));
    assert!(listed[0].expires_at.is_some());
    assert!(listed[0].last_used_at.is_none());

    let bearer = api_tokens::authenticate(&pool, &hash).await.unwrap().expect("live token");
    assert_eq!((bearer.user_id, bearer.access), (maya.id, TokenAccess::Write));
    assert!(api_tokens::list(&pool, maya.id).await.unwrap()[0].last_used_at.is_some(), "use is noted");
    assert!(api_tokens::authenticate(&pool, &hash_token("sh_pat_wrong")).await.unwrap().is_none());

    // Someone else can't revoke it.
    let sam = user(&pool, "sam").await;
    assert!(!api_tokens::revoke(&pool, sam.id, id).await.unwrap());
    assert!(api_tokens::revoke(&pool, maya.id, id).await.unwrap());
    assert!(!api_tokens::revoke(&pool, maya.id, id).await.unwrap(), "only once");
    assert!(api_tokens::authenticate(&pool, &hash).await.unwrap().is_none());
    assert!(api_tokens::list(&pool, maya.id).await.unwrap().is_empty());
    assert_eq!(api_tokens::count(&pool, maya.id).await.unwrap(), 0);
}

#[sqlx::test]
async fn a_capped_token_names_only_your_boards_and_stops_at_the_cap(pool: PgPool) {
    use api_tokens::Created;

    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    let mine = boards::create(&pool, maya.id, "Mine").await.unwrap();
    let theirs = boards::create(&pool, sam.id, "Theirs").await.unwrap();
    let me = maya.id;
    let make = |name: &'static str, boards: Option<Vec<sqlx::types::Uuid>>, max: i64| {
        let pool = pool.clone();
        async move {
            let token = NewToken { boards, ..input(name, TokenAccess::Read) };
            let hash = hash_token(&format!("sh_pat_{name}"));
            api_tokens::create_capped(&pool, me, &token, &hash, "sh_pat_x", max).await.unwrap()
        }
    };

    let Created::Token(token) = make("Scoped", Some(vec![mine]), 2).await else { panic!("made") };
    assert_eq!(api_tokens::list(&pool, maya.id).await.unwrap(), std::slice::from_ref(&token), "as the list shows it");
    let boards = token.boards.unwrap();
    assert_eq!((boards[0].id, boards[0].name.as_deref()), (mine, Some("Mine")));
    assert!(matches!(make("Theirs", Some(vec![mine, theirs]), 2).await, Created::NotOnBoards));
    assert!(matches!(make("All", None, 2).await, Created::Token(_)));
    assert!(matches!(make("One more", None, 2).await, Created::TooMany));
    assert_eq!(api_tokens::count(&pool, maya.id).await.unwrap(), 2);
}

#[sqlx::test]
async fn expired_tokens_and_suspended_users_get_nothing(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let hash = hash_token("sh_pat_old");
    let id = api_tokens::create(&pool, maya.id, &input("Old", TokenAccess::Read), &hash, "sh_pat_old").await.unwrap();
    sqlx::query("UPDATE api_tokens SET expires_at = now() - interval '1 day' WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(api_tokens::authenticate(&pool, &hash).await.unwrap().is_none());
    assert_eq!(api_tokens::list(&pool, maya.id).await.unwrap().len(), 1, "still listed, to remove");

    let forever = hash_token("sh_pat_forever");
    let never = NewToken { expires_in_days: None, ..input("Forever", TokenAccess::Read) };
    api_tokens::create(&pool, maya.id, &never, &forever, "sh_pat_fore").await.unwrap();
    assert!(api_tokens::authenticate(&pool, &forever).await.unwrap().is_some());
    sqlx::query("UPDATE users SET suspended_at = now() WHERE id = $1").bind(maya.id).execute(&pool).await.unwrap();
    assert!(api_tokens::authenticate(&pool, &forever).await.unwrap().is_none());
}

#[sqlx::test]
async fn tokens_can_be_kept_to_some_boards(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let other = boards::create(&pool, maya.id, "Book club").await.unwrap();
    let hash = hash_token("sh_pat_some");
    let some = NewToken { boards: Some(vec![puzzle]), ..input("Puzzle only", TokenAccess::Write) };
    api_tokens::create(&pool, maya.id, &some, &hash, "sh_pat_some").await.unwrap();

    let bearer = api_tokens::authenticate(&pool, &hash).await.unwrap().unwrap();
    assert!(bearer.allows_board(puzzle));
    assert!(!bearer.allows_board(other));
    let listed = api_tokens::list(&pool, maya.id).await.unwrap();
    let named = listed[0].boards.clone().unwrap();
    assert_eq!((named[0].id, named[0].name.as_deref()), (puzzle, Some("Co-op puzzle game")));

    // A deleted board stays in the list, nameless.
    assert!(boards::delete(&pool, puzzle, maya.id).await.unwrap());
    let named = api_tokens::list(&pool, maya.id).await.unwrap()[0].boards.clone().unwrap();
    assert_eq!((named[0].id, named[0].name.as_deref()), (puzzle, None));
}

#[sqlx::test]
async fn mcp_is_off_until_turned_on(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    assert_eq!(boards::mcp_enabled(&pool, board).await.unwrap(), Some(false));
    assert!(!boards::settings(&pool, board).await.unwrap().unwrap().mcp_enabled);
    assert!(boards::set_mcp_enabled(&pool, board, true).await.unwrap());
    assert_eq!(boards::mcp_enabled(&pool, board).await.unwrap(), Some(true));
    assert!(boards::settings(&pool, board).await.unwrap().unwrap().mcp_enabled);
    assert_eq!(boards::mcp_enabled(&pool, sqlx::types::Uuid::nil()).await.unwrap(), None);
}

#[sqlx::test]
async fn search_finds_pages_and_work_items_out_of_the_trash(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = notes(&pool, board).await;
    let level = pages::create(&pool, board, space, None, maya.id, "Level design", "").await.unwrap().unwrap();
    crate::save_page(&pool, board, level, maya.id, "Level design", "Each level has a lever puzzle and 100% secrets.")
        .await
        .unwrap();
    let art = pages::create(&pool, board, space, None, maya.id, "Art", "").await.unwrap().unwrap();
    crate::save_page(&pool, board, art, maya.id, "Art", "Levers glow when pulled.").await.unwrap();

    let found = pages::search(&pool, board, ANYONE, "LEVER", 10).await.unwrap();
    assert_eq!(found.iter().map(|page| page.id).collect::<Vec<_>>().len(), 2);
    let found = pages::search(&pool, board, ANYONE, "level", 10).await.unwrap();
    assert_eq!(found[0].id, level, "title matches first");
    assert!(found[0].snippet.contains("lever puzzle"));
    // Wildcards are literal.
    assert_eq!(pages::search(&pool, board, ANYONE, "100%", 10).await.unwrap().len(), 1);
    assert!(pages::search(&pool, board, ANYONE, "_", 10).await.unwrap().is_empty());

    assert!(space_docs::trash(&pool, board, art, &PAGE, maya.id).await.unwrap());
    assert_eq!(pages::search(&pool, board, ANYONE, "lever", 10).await.unwrap().len(), 1);

    let items = todo(&pool, board).await;
    let item = WorkItemInput::new("Fix the lever".into(), WorkItemState::Todo);
    let number = work_items::create(&pool, board, items, maya.id, &item).await.unwrap().unwrap();
    let found = work_items::search(&pool, board, ANYONE, "LEVER", 10).await.unwrap();
    assert_eq!(found, vec![(number, "Fix the lever".to_owned(), WorkItemState::Todo)]);
    assert!(work_items::trash(&pool, board, number, maya.id).await.unwrap());
    assert!(work_items::search(&pool, board, ANYONE, "lever", 10).await.unwrap().is_empty());
}
