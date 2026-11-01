//! `db::pages`: the page tree and its order, moving pages, saving and
//! renaming, icons, templates, versions and saving over one, duplicating,
//! and the trash (with the shared `trash` tests).

use models::{
    page::{Saved, TemplateFill},
    space::SpaceKind,
};
use backend::db::{boards, pages};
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
        pages::in_space(pool, space, None).await.unwrap().into_iter().map(|p| p.id).collect()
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
async fn icons_show_everywhere_go_with_copies_and_arent_edits(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design").await.unwrap().unwrap();
    let before = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!(before.emoji, None);

    assert!(pages::set_emoji(&pool, board, design, Some("🎮")).await.unwrap());
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!(page.emoji.as_deref(), Some("🎮"));
    assert_eq!((page.version, page.updated_at), (before.version, before.updated_at), "an icon isn't an edit");
    assert_eq!(pages::history(&pool, board, design).await.unwrap().unwrap().len(), 1);
    let listed = pages::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(listed[0].emoji.as_deref(), Some("🎮"));

    let copy = pages::duplicate(&pool, board, design, maya.id).await.unwrap().unwrap();
    assert_eq!(pages::find(&pool, board, copy).await.unwrap().unwrap().emoji.as_deref(), Some("🎮"));

    assert!(pages::set_emoji(&pool, board, design, None).await.unwrap());
    assert_eq!(pages::find(&pool, board, design).await.unwrap().unwrap().emoji, None);

    // Not on another board's page, nor one in the trash; and the column
    // takes nothing long.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(!pages::set_emoji(&pool, zine, design, Some("📚")).await.unwrap());
    assert!(pages::trash(&pool, board, copy, maya.id).await.unwrap());
    assert!(!pages::set_emoji(&pool, board, copy, Some("📚")).await.unwrap());
    let trashed = pages::trashed(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trashed[0].emoji.as_deref(), Some("🎮"));
    assert!(pages::set_emoji(&pool, board, design, Some(&"📚".repeat(17))).await.is_err());
}

#[sqlx::test]
async fn templates_make_filled_in_copies_that_arent_templates(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = notes(&pool, board).await;
    let template = pages::create(&pool, board, space, None, maya.id, "Standup {{date}}").await.unwrap().unwrap();
    assert!(pages::save(&pool, board, template, maya.id, "Standup {{date}}", "By {{me}} at {{time}}\n\n{{other}}").await.unwrap());
    assert!(pages::set_emoji(&pool, board, template, Some("🗓️")).await.unwrap());
    let notes_page = pages::create(&pool, board, space, Some(template), maya.id, "Notes {{ME}}").await.unwrap().unwrap();
    let before = pages::find(&pool, board, template).await.unwrap().unwrap();

    // Marking it isn't an edit, and the tree hears of it.
    assert!(pages::set_template(&pool, board, template, true).await.unwrap());
    let page = pages::find(&pool, board, template).await.unwrap().unwrap();
    assert!(page.is_template);
    assert_eq!((page.version, page.updated_at), (before.version, before.updated_at));
    let listed = pages::list(&pool, board, maya.id).await.unwrap();
    assert!(listed.iter().find(|p| p.id == template).unwrap().is_template);

    // Made in another space, under a page there, last.
    let other = new_space(&pool, board, SpaceKind::Wiki, maya.id, false).await;
    let parent = pages::create(&pool, board, other, None, maya.id, "Meetings").await.unwrap().unwrap();
    let older = pages::create(&pool, board, other, Some(parent), maya.id, "Older").await.unwrap().unwrap();
    let at = chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap().and_hms_opt(9, 5, 0).unwrap();
    let fill = TemplateFill::at(at, "maya");
    let made = pages::create_from_template(&pool, board, template, other, Some(parent), maya.id, &fill)
        .await
        .unwrap()
        .unwrap();
    let page = pages::find(&pool, board, made).await.unwrap().unwrap();
    assert_eq!(page.title, "Standup 2026-11-01");
    assert_eq!(page.body, "By maya at 09:05\n\n{{other}}");
    assert_eq!((page.space_id, page.parent_id, page.emoji.as_deref()), (other, Some(parent), Some("🗓️")));
    assert!(!page.is_template, "copies aren't templates");
    assert_eq!(pages::history(&pool, board, made).await.unwrap().unwrap().len(), 1);
    let tree = pages::list(&pool, board, maya.id).await.unwrap();
    let under = |parent| tree.iter().filter(|p| p.parent_id == Some(parent)).map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(under(parent), [older, made], "after what's there");
    let inside = under(made);
    assert_eq!(inside.len(), 1, "the pages under it come too");
    let copy = tree.iter().find(|p| p.id == inside[0]).unwrap();
    assert_eq!((copy.title.as_str(), copy.space_id, copy.is_template), ("Notes maya", other, false));
    assert!(pages::find(&pool, board, notes_page).await.unwrap().unwrap().parent_id == Some(template), "the template stays");

    // At the top of a space; not from another board's page, into another
    // board's space, under a page in another space, or from the trash.
    let top = pages::create_from_template(&pool, board, template, space, None, maya.id, &fill).await.unwrap().unwrap();
    assert_eq!(pages::find(&pool, board, top).await.unwrap().unwrap().parent_id, None);
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let elsewhere = notes(&pool, zine).await;
    assert!(pages::create_from_template(&pool, zine, template, elsewhere, None, maya.id, &fill).await.unwrap().is_none());
    assert!(pages::create_from_template(&pool, board, template, elsewhere, None, maya.id, &fill).await.unwrap().is_none());
    assert!(pages::create_from_template(&pool, board, template, space, Some(parent), maya.id, &fill).await.unwrap().is_none());
    assert!(pages::trash(&pool, board, template, maya.id).await.unwrap());
    assert!(pages::create_from_template(&pool, board, template, space, None, maya.id, &fill).await.unwrap().is_none());
    assert!(!pages::set_template(&pool, board, template, false).await.unwrap());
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

    let titles = |tree: &[models::page::PageSummary], parent| {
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

#[sqlx::test]
async fn a_save_over_an_old_version_is_refused_with_theirs(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design").await.unwrap().unwrap();
    assert_eq!(pages::version(&pool, board, design).await.unwrap(), Some(0));

    // Both opened version 0; Jonah saves first.
    let Some(Saved::Saved { page }) = pages::save_over(&pool, board, design, jonah.id, 0, "Design", "Jonah's").await.unwrap() else {
        panic!("Jonah's save over the version he opened goes through");
    };
    assert_eq!((page.version, page.body.as_str()), (1, "Jonah's"));

    // Maya's, over the version she opened, comes back with his, and his stays.
    let Some(Saved::Behind { latest }) = pages::save_over(&pool, board, design, maya.id, 0, "Design", "Maya's").await.unwrap() else {
        panic!("Maya's save over an old version is refused");
    };
    assert_eq!((latest.version, latest.body.as_str()), (1, "Jonah's"));
    assert_eq!(pages::find(&pool, board, design).await.unwrap().unwrap().body, "Jonah's");

    // Over his version, hers goes through, as a revision in her name.
    let Some(Saved::Saved { page }) = pages::save_over(&pool, board, design, maya.id, 1, "Design", "Both").await.unwrap() else {
        panic!("a save over the latest version goes through");
    };
    assert_eq!((page.version, page.updated_by.unwrap().id), (2, maya.id));
    let history = pages::history(&pool, board, design).await.unwrap().unwrap();
    assert_eq!(history[0].edited_by.as_ref().unwrap().id, maya.id);
    assert_eq!(history[1].edited_by.as_ref().unwrap().id, jonah.id);
}

#[sqlx::test]
async fn every_change_to_the_text_moves_the_version_on(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = notes(&pool, board).await;
    let design = pages::create(&pool, board, space, None, maya.id, "Design").await.unwrap().unwrap();
    let other = pages::create(&pool, board, space, None, maya.id, "Other").await.unwrap().unwrap();
    let version = || async { pages::version(&pool, board, design).await.unwrap().unwrap() };

    assert!(pages::save(&pool, board, design, maya.id, "Design", "v1").await.unwrap());
    assert_eq!(version().await, 1);
    // The same text again changes nothing, so an editor that opened it
    // isn't sent back to merge.
    assert!(pages::save(&pool, board, design, maya.id, "Design", "v1").await.unwrap());
    assert_eq!(version().await, 1);
    // Jonah's rename is a revision of its own, so there's one to go back to.
    assert!(pages::rename(&pool, board, design, jonah.id, "Level design").await.unwrap());
    assert_eq!(version().await, 2);
    let first = pages::history(&pool, board, design).await.unwrap().unwrap().last().unwrap().id;
    assert!(pages::restore_revision(&pool, board, design, first, maya.id).await.unwrap());
    assert_eq!(version().await, 3);
    // Moving it isn't a change to what it says.
    assert!(pages::place(&pool, board, design, Some(other), None).await.unwrap());
    assert_eq!(version().await, 3);
}

#[sqlx::test]
async fn saving_over_a_page_in_the_trash_finds_nothing(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design").await.unwrap().unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    assert!(pages::save_over(&pool, zine, design, maya.id, 0, "Design", "elsewhere").await.unwrap().is_none());
    assert!(pages::trash(&pool, board, design, maya.id).await.unwrap());
    assert!(pages::save_over(&pool, board, design, maya.id, 0, "Design", "late edit").await.unwrap().is_none());
    assert_eq!(pages::find(&pool, board, design).await.unwrap().unwrap().body, "");
}
