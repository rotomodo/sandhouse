//! `db::pages`: the page tree and its order, moving pages, saving and
//! renaming, duplicating, and the trash (with the shared `trash` tests).

use ant::{
    models::space::SpaceKind,
    server::db::{boards, pages},
};
use sqlx::{PgPool, types::Uuid};

use crate::{notes, trash::{Kind, new_space, trash_contract}, user, ANYONE};

/// One page at a time; the trash taking the pages under a page along is
/// tested below.
struct Pages;

impl Kind for Pages {
    type Key = Uuid;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
        let space = new_space(pool, board, SpaceKind::Pages, by, private).await;
        (pages::create(pool, board, space, None, by, "Design").await.unwrap().unwrap(), space)
    }
    async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
        pages::trash(pool, board, id, by).await.unwrap()
    }
    async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        pages::restore(pool, board, id).await.unwrap()
    }
    async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        pages::delete(pool, board, id).await.unwrap()
    }
    async fn trashed(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
        let trashed = pages::trashed(pool, board, viewer).await.unwrap();
        trashed.into_iter().map(|p| (p.id, p.trashed_by.map(|by| by.id))).collect()
    }
    async fn listed(pool: &PgPool, _: Uuid, space: Uuid, _: Uuid) -> Vec<Uuid> {
        pages::in_space(pool, space).await.unwrap().into_iter().map(|p| p.id).collect()
    }
    async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
        pages::find(pool, board, id).await.unwrap().map(|p| p.trashed_at.is_some())
    }
}

trash_contract!(Pages in a space);

#[sqlx::test]
async fn pages_nest_only_under_pages_on_their_own_board(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    let design = pages::create(&pool, puzzle, notes(&pool, puzzle).await, None, maya.id, "Design").await.unwrap().unwrap();
    let levels = pages::create(&pool, puzzle, notes(&pool, puzzle).await, Some(design), maya.id, "Levels").await.unwrap().unwrap();
    assert!(pages::create(&pool, zine, notes(&pool, zine).await, Some(design), maya.id, "Sneaky").await.unwrap().is_none());

    let tree = pages::list(&pool, puzzle, ANYONE).await.unwrap();
    assert_eq!(tree.iter().map(|p| (p.id, p.parent_id)).collect::<Vec<_>>(), [(design, None), (levels, Some(design))]);
    assert!(pages::list(&pool, zine, ANYONE).await.unwrap().is_empty());
    assert!(pages::find(&pool, zine, design).await.unwrap().is_none());
}

#[sqlx::test]
async fn saving_records_who_and_deleting_takes_the_pages_under_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "").await.unwrap().unwrap();
    let levels = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Levels").await.unwrap().unwrap();
    let other = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Other").await.unwrap().unwrap();

    assert!(pages::save(&pool, board, design, jonah.id, "Design", "# Rules\n\nOne sees the room.").await.unwrap());
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str()), ("Design", "# Rules\n\nOne sees the room."));
    assert_eq!(page.created_by.unwrap().id, maya.id);
    assert_eq!(page.updated_by.unwrap().id, jonah.id);

    // Only from the trash.
    assert!(!pages::delete(&pool, board, design).await.unwrap());
    assert!(pages::trash(&pool, board, design, maya.id).await.unwrap());
    assert!(pages::delete(&pool, board, design).await.unwrap());
    assert!(pages::find(&pool, board, levels).await.unwrap().is_none());
    assert_eq!(pages::list(&pool, board, ANYONE).await.unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), [other]);
    assert!(!pages::delete(&pool, board, design).await.unwrap());
}

#[sqlx::test]
async fn trashing_takes_the_pages_under_it_and_restoring_brings_them_back(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design").await.unwrap().unwrap();
    let levels = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Levels").await.unwrap().unwrap();
    let world = pages::create(&pool, board, notes(&pool, board).await, Some(levels), maya.id, "World 1").await.unwrap().unwrap();
    let edited = pages::find(&pool, board, design).await.unwrap().unwrap().updated_at;

    // World 1 goes first, on its own; then Design, with Levels.
    assert!(pages::trash(&pool, board, world, maya.id).await.unwrap());
    assert!(pages::trash(&pool, board, design, maya.id).await.unwrap());
    assert!(!pages::trash(&pool, board, design, maya.id).await.unwrap());
    assert!(pages::list(&pool, board, ANYONE).await.unwrap().is_empty());

    let trash = pages::trashed(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trash.iter().map(|p| (p.id, p.inside)).collect::<Vec<_>>(), [(design, 1), (world, 0)]);
    assert_eq!(trash[0].trashed_by.as_ref().unwrap().id, maya.id);

    // In the trash: can be opened, not edited or added to.
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert!(page.trashed_at.is_some());
    assert_eq!(page.updated_at, edited, "trashing isn't editing");
    assert!(!pages::save(&pool, board, design, maya.id, "Design", "late edit").await.unwrap());
    assert!(!pages::rename(&pool, board, design, maya.id, "Renamed").await.unwrap());
    assert!(pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Inside").await.unwrap().is_none());

    // Design comes back with Levels, but not World 1, trashed apart.
    assert!(pages::restore(&pool, board, design).await.unwrap());
    let tree = pages::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(tree.iter().map(|p| (p.id, p.parent_id)).collect::<Vec<_>>(), [(design, None), (levels, Some(design))]);
    assert_eq!(pages::trashed(&pool, board, ANYONE).await.unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), [world]);
    assert!(pages::find(&pool, board, design).await.unwrap().unwrap().trashed_at.is_none());
    assert!(!pages::restore(&pool, board, design).await.unwrap());

    // With the page it was in back in the trash, World 1 comes back at the
    // top.
    assert!(pages::trash(&pool, board, levels, maya.id).await.unwrap());
    assert!(pages::restore(&pool, board, world).await.unwrap());
    let tree = pages::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(tree.iter().map(|p| (p.id, p.parent_id)).collect::<Vec<_>>(), [(design, None), (world, None)]);
}

#[sqlx::test]
async fn duplicating_copies_the_pages_under_it_in_order(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design").await.unwrap().unwrap();
    assert!(pages::save(&pool, board, design, maya.id, "Design", "# Rules").await.unwrap());
    let levels = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Levels").await.unwrap().unwrap();
    pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Art").await.unwrap().unwrap();
    pages::create(&pool, board, notes(&pool, board).await, Some(levels), maya.id, "World 1").await.unwrap().unwrap();
    let gone = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Scrapped").await.unwrap().unwrap();
    assert!(pages::trash(&pool, board, gone, maya.id).await.unwrap());

    let copy = pages::duplicate(&pool, board, design, jonah.id).await.unwrap().unwrap();
    let page = pages::find(&pool, board, copy).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str(), page.parent_id), ("Design (copy)", "# Rules", None));
    assert_eq!(page.created_by.unwrap().id, jonah.id);

    let tree = pages::list(&pool, board, ANYONE).await.unwrap();
    let titles_under = |parent| tree.iter().filter(|p| p.parent_id == Some(parent)).map(|p| p.title.as_str()).collect::<Vec<_>>();
    assert_eq!(titles_under(copy), ["Levels", "Art"], "the trashed page stays behind");
    let levels_copy = tree.iter().find(|p| p.parent_id == Some(copy) && p.title == "Levels").unwrap().id;
    assert_ne!(levels_copy, levels);
    assert_eq!(titles_under(levels_copy), ["World 1"]);

    assert!(pages::trash(&pool, board, copy, maya.id).await.unwrap());
    assert!(pages::duplicate(&pool, board, copy, maya.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn renaming_keeps_the_body(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design").await.unwrap().unwrap();
    assert!(pages::save(&pool, board, design, maya.id, "Design", "# Rules").await.unwrap());

    assert!(pages::rename(&pool, board, design, jonah.id, "Game design").await.unwrap());
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str()), ("Game design", "# Rules"));
    assert_eq!(page.updated_by.unwrap().id, jonah.id);
}

#[sqlx::test]
async fn pages_move_and_keep_their_order(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let design = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design").await.unwrap().unwrap();
    let levels = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Levels").await.unwrap().unwrap();
    let art = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Art").await.unwrap().unwrap();
    let memo = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Notes").await.unwrap().unwrap();
    let cover = pages::create(&pool, zine, notes(&pool, zine).await, None, maya.id, "Cover").await.unwrap().unwrap();
    let edited = pages::find(&pool, board, memo).await.unwrap().unwrap().updated_at;

    let titles = |tree: &[ant::models::page::PageSummary], parent| {
        tree.iter().filter(|p| p.parent_id == parent).map(|p| p.title.clone()).collect::<Vec<_>>()
    };
    let tree = pages::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(titles(&tree, None), ["Design", "Art", "Notes"], "new pages go last");

    // To the top, then under Design after Levels: moving isn't editing.
    assert!(pages::place(&pool, board, memo, None, Some(design)).await.unwrap());
    assert_eq!(titles(&pages::list(&pool, board, ANYONE).await.unwrap(), None), ["Notes", "Design", "Art"]);
    assert!(pages::place(&pool, board, memo, Some(design), None).await.unwrap());
    let tree = pages::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(titles(&tree, None), ["Design", "Art"]);
    assert_eq!(titles(&tree, Some(design)), ["Levels", "Notes"]);
    assert_eq!(pages::find(&pool, board, memo).await.unwrap().unwrap().updated_at, edited);

    // Not into itself or a page under it, another board's, or the trash.
    assert!(!pages::place(&pool, board, design, Some(design), None).await.unwrap());
    assert!(!pages::place(&pool, board, design, Some(levels), None).await.unwrap());
    assert!(!pages::place(&pool, board, art, Some(cover), None).await.unwrap());
    assert!(!pages::place(&pool, zine, art, None, None).await.unwrap());
    assert!(pages::trash(&pool, board, levels, maya.id).await.unwrap());
    assert!(!pages::place(&pool, board, art, Some(levels), None).await.unwrap());
    assert!(!pages::place(&pool, board, levels, None, None).await.unwrap());

    // A copy goes right after its original.
    let copy = pages::duplicate(&pool, board, design, maya.id).await.unwrap().unwrap();
    let tree = pages::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(titles(&tree, None), ["Design", "Design (copy)", "Art"]);
    assert_eq!(titles(&tree, Some(copy)), ["Notes"]);
}
