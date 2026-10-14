//! `db::pages`: the page tree, saving, and deleting a page with what's under
//! it.

use ant::server::db::{boards, pages};
use sqlx::PgPool;

use crate::user;

#[sqlx::test]
async fn pages_nest_only_under_pages_on_their_own_board(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    let design = pages::create(&pool, puzzle, None, maya.id, "Design").await.unwrap().unwrap();
    let levels = pages::create(&pool, puzzle, Some(design), maya.id, "Levels").await.unwrap().unwrap();
    assert!(pages::create(&pool, zine, Some(design), maya.id, "Sneaky").await.unwrap().is_none());

    let tree = pages::list(&pool, puzzle).await.unwrap();
    assert_eq!(tree.iter().map(|p| (p.id, p.parent_id)).collect::<Vec<_>>(), [(design, None), (levels, Some(design))]);
    assert!(pages::list(&pool, zine).await.unwrap().is_empty());
    assert!(pages::find(&pool, zine, design).await.unwrap().is_none());
}

#[sqlx::test]
async fn saving_records_who_and_deleting_takes_the_pages_under_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design = pages::create(&pool, board, None, maya.id, "").await.unwrap().unwrap();
    let levels = pages::create(&pool, board, Some(design), maya.id, "Levels").await.unwrap().unwrap();
    let other = pages::create(&pool, board, None, maya.id, "Other").await.unwrap().unwrap();

    assert!(pages::save(&pool, board, design, jonah.id, "Design", "# Rules\n\nOne sees the room.").await.unwrap());
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str()), ("Design", "# Rules\n\nOne sees the room."));
    assert_eq!(page.created_by.unwrap().id, maya.id);
    assert_eq!(page.updated_by.unwrap().id, jonah.id);

    assert!(pages::delete(&pool, board, design).await.unwrap());
    assert!(pages::find(&pool, board, levels).await.unwrap().is_none());
    assert_eq!(pages::list(&pool, board).await.unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), [other]);
    assert!(!pages::delete(&pool, board, design).await.unwrap());
}
