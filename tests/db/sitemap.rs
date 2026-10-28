//! `db::sitemap`: the sitemap lists only what anyone may open without
//! signing in, so it never sends a search engine to a "not here" page.

use ant::{
    models::{
        board::{JoinPolicy, Visibility},
        post::{PostKind, PostStatus},
        space::SpaceKind,
    },
    server::db::{boards, pages, posts, sitemap, spaces},
};
use sqlx::PgPool;

use crate::{post, user};

#[sqlx::test]
async fn only_public_boards_are_listed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let open = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let hidden = boards::create(&pool, maya.id, "Surprise party").await.unwrap();
    assert!(boards::set_access(&pool, hidden, Visibility::Private, JoinPolicy::Request).await.unwrap());

    let listed: Vec<_> = sitemap::public(&pool).await.unwrap().boards.into_iter().map(|(id, _)| id).collect();
    assert_eq!(listed, [open]);
}

#[sqlx::test]
async fn closed_posts_and_suspended_authors_posts_are_left_out(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let open = post(&pool, maya.id, PostKind::Game, "Co-op puzzler").await;
    let closed = post(&pool, maya.id, PostKind::Game, "Found a team").await;
    assert!(posts::set_status(&pool, closed, maya.id, PostStatus::Closed).await.unwrap());
    post(&pool, jonah.id, PostKind::Art, "Zine").await;
    // Set directly: the admin path isn't what's under test.
    sqlx::query("UPDATE users SET suspended_at = now() WHERE id = $1").bind(jonah.id).execute(&pool).await.unwrap();

    let listed: Vec<_> = sitemap::public(&pool).await.unwrap().posts.into_iter().map(|(id, kind, _)| (id, kind)).collect();
    assert_eq!(listed, [(open, PostKind::Game)]);
}

#[sqlx::test]
async fn only_pages_of_public_wikis_out_of_the_trash_are_listed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let guide = spaces::create(&pool, board, SpaceKind::Wiki, "Player guide", None, maya.id, false).await.unwrap();
    let draft = spaces::create(&pool, board, SpaceKind::Wiki, "Lore drafts", None, maya.id, false).await.unwrap();
    let notes = spaces::create(&pool, board, SpaceKind::Pages, "Notes", None, maya.id, false).await.unwrap();
    let how = pages::create(&pool, board, guide.id, None, maya.id, "How to play").await.unwrap().unwrap();
    let gone = pages::create(&pool, board, guide.id, None, maya.id, "Scrapped").await.unwrap().unwrap();
    assert!(pages::trash(&pool, board, gone, maya.id).await.unwrap());
    pages::create(&pool, board, draft.id, None, maya.id, "Backstory").await.unwrap().unwrap();
    pages::create(&pool, board, notes.id, None, maya.id, "Ideas").await.unwrap().unwrap();
    assert!(spaces::set_public(&pool, board, guide.id, true).await.unwrap());

    let listed = |pool: PgPool| async move {
        sitemap::public(&pool).await.unwrap().wiki_pages.into_iter().map(|(space, page, _)| (space, page)).collect::<Vec<_>>()
    };
    assert_eq!(listed(pool.clone()).await, [(guide.id, how)], "not private wikis, other spaces, or the trash");

    assert!(spaces::trash(&pool, board, guide.id, maya.id).await.unwrap());
    assert!(listed(pool.clone()).await.is_empty(), "nor a public wiki in the trash");
}
