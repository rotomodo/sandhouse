//! `db::pages`: the page tree and its order, moving pages, saving and
//! renaming, icons, templates, history, duplicating, and the trash (with
//! the shared `trash` tests).

use backend::db::{
    boards, pages,
    space_docs::{self, Changed},
};
use models::{
    page::{DiffKind, PAGE, TemplateFill},
    space::SpaceKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    ANYONE, notes,
    trash::{Kind, new_space, trash_contract},
    user,
};

/// One page at a time; the trash taking the pages under a page along is
/// tested below.
struct Pages;

impl Kind for Pages {
    type Key = Uuid;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
        let space = new_space(pool, board, SpaceKind::Pages, by, private).await;
        (pages::create(pool, board, space, None, by, "Design", "").await.unwrap().unwrap(), space)
    }
    async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
        space_docs::trash(pool, board, id, &PAGE, by).await.unwrap()
    }
    async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        space_docs::restore(pool, board, id, &PAGE).await.unwrap()
    }
    async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        space_docs::delete(pool, board, id, &PAGE).await.unwrap()
    }
    async fn trashed(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
        let trashed = crate::trashed(pool, board, &PAGE, viewer).await;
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

    let design =
        pages::create(&pool, puzzle, notes(&pool, puzzle).await, None, maya.id, "Design", "").await.unwrap().unwrap();
    let levels = pages::create(&pool, puzzle, notes(&pool, puzzle).await, Some(design), maya.id, "Levels", "")
        .await
        .unwrap()
        .unwrap();
    assert!(
        pages::create(&pool, zine, notes(&pool, zine).await, Some(design), maya.id, "Sneaky", "")
            .await
            .unwrap()
            .is_none()
    );

    let tree = crate::page_list(&pool, puzzle, ANYONE).await.unwrap();
    assert_eq!(tree.iter().map(|p| (p.id, p.parent_id)).collect::<Vec<_>>(), [(design, None), (levels, Some(design))]);
    assert!(crate::page_list(&pool, zine, ANYONE).await.unwrap().is_empty());
    assert!(pages::find(&pool, zine, design).await.unwrap().is_none());
}

#[sqlx::test]
async fn saving_records_who_and_deleting_takes_the_pages_under_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "", "").await.unwrap().unwrap();
    let levels = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Levels", "")
        .await
        .unwrap()
        .unwrap();
    let other =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Other", "").await.unwrap().unwrap();

    assert!(crate::save_page(&pool, board, design, jonah.id, "Design", "# Rules\n\nOne sees the room.").await.unwrap());
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str()), ("Design", "# Rules\n\nOne sees the room."));
    assert_eq!(page.created_by.unwrap().id, maya.id);
    assert_eq!(page.updated_by.unwrap().id, jonah.id);

    // Only from the trash.
    assert!(!space_docs::delete(&pool, board, design, &PAGE).await.unwrap());
    assert!(space_docs::trash(&pool, board, design, &PAGE, maya.id).await.unwrap());
    assert!(space_docs::delete(&pool, board, design, &PAGE).await.unwrap());
    assert!(pages::find(&pool, board, levels).await.unwrap().is_none());
    assert_eq!(crate::page_list(&pool, board, ANYONE).await.unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), [other]);
    assert!(!space_docs::delete(&pool, board, design, &PAGE).await.unwrap());
}

#[sqlx::test]
async fn trashing_takes_the_pages_under_it_and_restoring_brings_them_back(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design", "").await.unwrap().unwrap();
    let levels = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Levels", "")
        .await
        .unwrap()
        .unwrap();
    let world = pages::create(&pool, board, notes(&pool, board).await, Some(levels), maya.id, "World 1", "")
        .await
        .unwrap()
        .unwrap();
    let edited = pages::find(&pool, board, design).await.unwrap().unwrap().updated_at;

    // World 1 goes first, on its own; then Design, with Levels.
    assert!(space_docs::trash(&pool, board, world, &PAGE, maya.id).await.unwrap());
    assert!(space_docs::trash(&pool, board, design, &PAGE, maya.id).await.unwrap());
    assert!(!space_docs::trash(&pool, board, design, &PAGE, maya.id).await.unwrap());
    assert!(crate::page_list(&pool, board, ANYONE).await.unwrap().is_empty());

    let trash = crate::trashed(&pool, board, &PAGE, ANYONE).await;
    // World 1 is in a page in the trash: listed once that's back.
    assert_eq!(trash.iter().map(|p| (p.id, p.inside)).collect::<Vec<_>>(), [(design, 1)]);
    assert_eq!(trash[0].trashed_by.as_ref().unwrap().id, maya.id);

    // In the trash: can be opened, not edited or added to.
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert!(page.trashed_at.is_some());
    assert_eq!(page.updated_at, edited, "trashing isn't editing");
    assert!(!crate::save_page(&pool, board, design, maya.id, "Design", "late edit").await.unwrap());
    let renamed = crate::edit_page(&pool, board, design, maya.id, Some("Renamed"), crate::Body::Keep).await.unwrap();
    assert_eq!(renamed, Changed::Gone);
    assert!(
        pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Inside", "")
            .await
            .unwrap()
            .is_none()
    );

    // Design comes back with Levels, but not World 1, trashed apart.
    assert!(space_docs::restore(&pool, board, design, &PAGE).await.unwrap());
    let tree = crate::page_list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(tree.iter().map(|p| (p.id, p.parent_id)).collect::<Vec<_>>(), [(design, None), (levels, Some(design))]);
    assert_eq!(crate::trashed(&pool, board, &PAGE, ANYONE).await.iter().map(|p| p.id).collect::<Vec<_>>(), [world]);
    assert!(pages::find(&pool, board, design).await.unwrap().unwrap().trashed_at.is_none());
    assert!(!space_docs::restore(&pool, board, design, &PAGE).await.unwrap());

    // With the page it was in back in the trash, World 1 comes back at the
    // top.
    assert!(space_docs::trash(&pool, board, levels, &PAGE, maya.id).await.unwrap());
    assert!(space_docs::restore(&pool, board, world, &PAGE).await.unwrap());
    let tree = crate::page_list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(tree.iter().map(|p| (p.id, p.parent_id)).collect::<Vec<_>>(), [(design, None), (world, None)]);
}

#[sqlx::test]
async fn duplicating_copies_the_pages_under_it_in_order(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design", "").await.unwrap().unwrap();
    assert!(crate::save_page(&pool, board, design, maya.id, "Design", "# Rules").await.unwrap());
    let levels = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Levels", "")
        .await
        .unwrap()
        .unwrap();
    pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Art", "").await.unwrap().unwrap();
    pages::create(&pool, board, notes(&pool, board).await, Some(levels), maya.id, "World 1", "")
        .await
        .unwrap()
        .unwrap();
    let gone = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Scrapped", "")
        .await
        .unwrap()
        .unwrap();
    assert!(space_docs::trash(&pool, board, gone, &PAGE, maya.id).await.unwrap());

    let copy = pages::duplicate(&pool, board, design, jonah.id).await.unwrap().unwrap();
    let page = pages::find(&pool, board, copy).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str(), page.parent_id), ("Design (copy)", "# Rules", None));
    assert_eq!(page.created_by.unwrap().id, jonah.id);

    let tree = crate::page_list(&pool, board, ANYONE).await.unwrap();
    let titles_under =
        |parent| tree.iter().filter(|p| p.parent_id == Some(parent)).map(|p| p.title.as_str()).collect::<Vec<_>>();
    assert_eq!(titles_under(copy), ["Levels", "Art"], "the trashed page stays behind");
    let levels_copy = tree.iter().find(|p| p.parent_id == Some(copy) && p.title == "Levels").unwrap().id;
    assert_ne!(levels_copy, levels);
    assert_eq!(titles_under(levels_copy), ["World 1"]);

    assert!(space_docs::trash(&pool, board, copy, &PAGE, maya.id).await.unwrap());
    assert!(pages::duplicate(&pool, board, copy, maya.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn renaming_keeps_the_body(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design", "").await.unwrap().unwrap();
    assert!(crate::save_page(&pool, board, design, maya.id, "Design", "# Rules").await.unwrap());

    let renamed =
        crate::edit_page(&pool, board, design, jonah.id, Some(" Game design "), crate::Body::Keep).await.unwrap();
    assert_eq!(renamed, Changed::Done(()));
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str()), ("Game design", "# Rules"));
    assert_eq!(page.updated_by.unwrap().id, jonah.id);
}

#[sqlx::test]
async fn icons_show_everywhere_and_go_with_copies(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design", "").await.unwrap().unwrap();
    let before = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!(before.emoji, None);

    assert_eq!(
        crate::set_page_field(&pool, board, design, maya.id, "emoji", Some("🎮".into())).await.unwrap(),
        Changed::Done(())
    );
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!(page.emoji.as_deref(), Some("🎮"));
    // An edit like any other: in her stretch of editing.
    assert_eq!(space_docs::versions(&pool, board, design).await.unwrap().unwrap().len(), 1);
    let listed = crate::page_list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(listed[0].emoji.as_deref(), Some("🎮"));

    let copy = pages::duplicate(&pool, board, design, maya.id).await.unwrap().unwrap();
    assert_eq!(pages::find(&pool, board, copy).await.unwrap().unwrap().emoji.as_deref(), Some("🎮"));

    assert_eq!(crate::set_page_field(&pool, board, design, maya.id, "emoji", None).await.unwrap(), Changed::Done(()));
    assert_eq!(pages::find(&pool, board, design).await.unwrap().unwrap().emoji, None);

    // Not on another board's page, nor one in the trash; and nothing long.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert_eq!(
        crate::set_page_field(&pool, zine, design, maya.id, "emoji", Some("📚".into())).await.unwrap(),
        Changed::Gone
    );
    assert!(space_docs::trash(&pool, board, copy, &PAGE, maya.id).await.unwrap());
    assert_eq!(
        crate::set_page_field(&pool, board, copy, maya.id, "emoji", Some("📚".into())).await.unwrap(),
        Changed::Gone
    );
    assert_eq!(pages::find(&pool, board, copy).await.unwrap().unwrap().emoji.as_deref(), Some("🎮"));
    let long = "📚".repeat(17);
    assert!(matches!(
        crate::set_page_field(&pool, board, design, maya.id, "emoji", Some(long.clone().into())).await.unwrap(),
        Changed::Refused(_)
    ));
}

#[sqlx::test]
async fn templates_make_filled_in_copies_that_arent_templates(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = notes(&pool, board).await;
    let template = pages::create(&pool, board, space, None, maya.id, "Standup {{date}}", "").await.unwrap().unwrap();
    assert!(
        crate::save_page(&pool, board, template, maya.id, "Standup {{date}}", "By {{me}} at {{time}}\n\n{{other}}")
            .await
            .unwrap()
    );
    assert_eq!(
        crate::set_page_field(&pool, board, template, maya.id, "emoji", Some("🗓️".into())).await.unwrap(),
        Changed::Done(())
    );
    let notes_page =
        pages::create(&pool, board, space, Some(template), maya.id, "Notes {{ME}}", "").await.unwrap().unwrap();

    // The tree hears of it.
    assert_eq!(
        crate::set_page_field(&pool, board, template, maya.id, "template", Some(true.into())).await.unwrap(),
        Changed::Done(())
    );
    let page = pages::find(&pool, board, template).await.unwrap().unwrap();
    assert!(page.is_template);
    let listed = crate::page_list(&pool, board, maya.id).await.unwrap();
    assert!(listed.iter().find(|p| p.id == template).unwrap().is_template);

    // Made in another space, under a page there, last.
    let other = new_space(&pool, board, SpaceKind::Wiki, maya.id, false).await;
    let parent = pages::create(&pool, board, other, None, maya.id, "Meetings", "").await.unwrap().unwrap();
    let older = pages::create(&pool, board, other, Some(parent), maya.id, "Older", "").await.unwrap().unwrap();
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
    assert_eq!(space_docs::versions(&pool, board, made).await.unwrap().unwrap().len(), 1);
    let tree = crate::page_list(&pool, board, maya.id).await.unwrap();
    let under = |parent| tree.iter().filter(|p| p.parent_id == Some(parent)).map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(under(parent), [older, made], "after what's there");
    let inside = under(made);
    assert_eq!(inside.len(), 1, "the pages under it come too");
    let copy = tree.iter().find(|p| p.id == inside[0]).unwrap();
    assert_eq!((copy.title.as_str(), copy.space_id, copy.is_template), ("Notes maya", other, false));
    assert!(
        pages::find(&pool, board, notes_page).await.unwrap().unwrap().parent_id == Some(template),
        "the template stays"
    );

    // At the top of a space; not from another board's page, into another
    // board's space, under a page in another space, or from the trash.
    let top = pages::create_from_template(&pool, board, template, space, None, maya.id, &fill).await.unwrap().unwrap();
    assert_eq!(pages::find(&pool, board, top).await.unwrap().unwrap().parent_id, None);
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let elsewhere = notes(&pool, zine).await;
    assert!(
        pages::create_from_template(&pool, zine, template, elsewhere, None, maya.id, &fill).await.unwrap().is_none()
    );
    assert!(
        pages::create_from_template(&pool, board, template, elsewhere, None, maya.id, &fill).await.unwrap().is_none()
    );
    assert!(
        pages::create_from_template(&pool, board, template, space, Some(parent), maya.id, &fill)
            .await
            .unwrap()
            .is_none()
    );
    assert!(space_docs::trash(&pool, board, template, &PAGE, maya.id).await.unwrap());
    assert!(pages::create_from_template(&pool, board, template, space, None, maya.id, &fill).await.unwrap().is_none());
    assert_eq!(
        crate::set_page_field(&pool, board, template, maya.id, "template", Some(false.into())).await.unwrap(),
        Changed::Gone
    );
}

#[sqlx::test]
async fn pages_move_and_keep_their_order(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let design =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design", "").await.unwrap().unwrap();
    let levels = pages::create(&pool, board, notes(&pool, board).await, Some(design), maya.id, "Levels", "")
        .await
        .unwrap()
        .unwrap();
    let art = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Art", "").await.unwrap().unwrap();
    let memo =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Notes", "").await.unwrap().unwrap();
    let cover =
        pages::create(&pool, zine, notes(&pool, zine).await, None, maya.id, "Cover", "").await.unwrap().unwrap();
    let edited = pages::find(&pool, board, memo).await.unwrap().unwrap().updated_at;

    let titles = |tree: &[models::page::PageSummary], parent| {
        tree.iter().filter(|p| p.parent_id == parent).map(|p| p.title.clone()).collect::<Vec<_>>()
    };
    let tree = crate::page_list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(titles(&tree, None), ["Design", "Art", "Notes"], "new pages go last");

    // To the top, then under Design after Levels: moving isn't editing.
    assert!(space_docs::place(&pool, board, memo, &PAGE, None, None, Some(design)).await.unwrap());
    assert_eq!(titles(&crate::page_list(&pool, board, ANYONE).await.unwrap(), None), ["Notes", "Design", "Art"]);
    assert!(space_docs::place(&pool, board, memo, &PAGE, None, Some(design), None).await.unwrap());
    let tree = crate::page_list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(titles(&tree, None), ["Design", "Art"]);
    assert_eq!(titles(&tree, Some(design)), ["Levels", "Notes"]);
    assert_eq!(pages::find(&pool, board, memo).await.unwrap().unwrap().updated_at, edited);

    // Not into itself or a page under it, another board's, or the trash.
    assert!(!space_docs::place(&pool, board, design, &PAGE, None, Some(design), None).await.unwrap());
    assert!(!space_docs::place(&pool, board, design, &PAGE, None, Some(levels), None).await.unwrap());
    assert!(!space_docs::place(&pool, board, art, &PAGE, None, Some(cover), None).await.unwrap());
    assert!(!space_docs::place(&pool, zine, art, &PAGE, None, None, None).await.unwrap());
    assert!(space_docs::trash(&pool, board, levels, &PAGE, maya.id).await.unwrap());
    assert!(!space_docs::place(&pool, board, art, &PAGE, None, Some(levels), None).await.unwrap());
    assert!(!space_docs::place(&pool, board, levels, &PAGE, None, None, None).await.unwrap());

    // A copy goes right after its original.
    let copy = pages::duplicate(&pool, board, design, maya.id).await.unwrap().unwrap();
    let tree = crate::page_list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(titles(&tree, None), ["Design", "Design (copy)", "Art"]);
    assert_eq!(titles(&tree, Some(copy)), ["Notes"]);
}

#[sqlx::test]
async fn edits_go_onto_the_page_as_it_is(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design", "").await.unwrap().unwrap();
    let body = || async { pages::find(&pool, board, design).await.unwrap().unwrap().body };

    // An append to nothing is the text; after something, a paragraph.
    let edit = |body| crate::edit_page(&pool, board, design, maya.id, None, body);
    assert_eq!(edit(crate::Body::Append("One sees the room.")).await.unwrap(), Changed::Done(()));
    assert_eq!(body().await, "One sees the room.");
    assert_eq!(edit(crate::Body::Append("The other the levers.")).await.unwrap(), Changed::Done(()));
    assert_eq!(body().await, "One sees the room.\n\nThe other the levers.");
    // Too long for a page: refused, and nothing changes.
    let long = "x".repeat(models::page::Page::MAX_BODY);
    assert!(matches!(edit(crate::Body::Append(&long)).await.unwrap(), Changed::Refused(_)));
    assert_eq!(body().await, "One sees the room.\n\nThe other the levers.");
}

#[sqlx::test]
async fn history_keeps_each_stretch_of_editing_and_puts_one_back(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = notes(&pool, board).await;
    let design = pages::create(&pool, board, space, None, maya.id, "Design", "").await.unwrap().unwrap();
    let other = pages::create(&pool, board, space, None, maya.id, "Other", "").await.unwrap().unwrap();
    let history = || async { space_docs::versions(&pool, board, design).await.unwrap().unwrap() };

    // Maya's saves, soon after making it, are one stretch; Jonah's rename
    // is a revision of its own.
    assert!(crate::save_page(&pool, board, design, maya.id, "Design", "v1").await.unwrap());
    assert!(crate::save_page(&pool, board, design, maya.id, "Design", "v1\nv2").await.unwrap());
    assert_eq!(history().await.len(), 1);
    let renamed =
        crate::edit_page(&pool, board, design, jonah.id, Some("Level design"), crate::Body::Keep).await.unwrap();
    assert_eq!(renamed, Changed::Done(()));
    let revisions = history().await;
    assert_eq!(revisions.len(), 2);
    assert_eq!((revisions[0].title.as_str(), revisions[0].edited_by.as_ref().unwrap().id), ("Level design", jonah.id));
    assert_eq!(revisions[1].edited_by.as_ref().unwrap().id, maya.id);

    // Each reads as it was, with what it changed.
    let first = crate::page_version(&pool, board, design, revisions[1].id).await.unwrap();
    assert_eq!((first.title.as_str(), first.body.as_str(), first.old_title), ("Design", "v1\nv2", None));
    assert!(first.diff.iter().all(|line| line.kind == DiffKind::Added));
    let rename = crate::page_version(&pool, board, design, revisions[0].id).await.unwrap();
    assert_eq!(rename.old_title.as_deref(), Some("Design"));
    assert!(rename.diff.iter().all(|line| line.kind == DiffKind::Same));
    // Not another page's, nor through another board.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(crate::page_version(&pool, board, other, revisions[0].id).await.is_none());
    assert!(crate::page_version(&pool, zine, design, revisions[0].id).await.is_none());
    assert!(space_docs::versions(&pool, zine, design).await.unwrap().is_none());

    // Putting the first back is a new revision; moving the page isn't one.
    assert!(crate::restore_version(&pool, board, design, revisions[1].id, maya.id).await);
    let page = pages::find(&pool, board, design).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str()), ("Design", "v1\nv2"));
    assert_eq!(history().await.len(), 3);
    assert!(space_docs::place(&pool, board, design, &PAGE, None, Some(other), None).await.unwrap());
    assert_eq!(history().await.len(), 3);
    assert!(!crate::restore_version(&pool, board, other, revisions[1].id, maya.id).await);
}

#[sqlx::test]
async fn editing_a_page_in_the_trash_finds_nothing(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let design =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Design", "").await.unwrap().unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();

    assert!(!crate::save_page(&pool, zine, design, maya.id, "Design", "elsewhere").await.unwrap());
    assert!(space_docs::trash(&pool, board, design, &PAGE, maya.id).await.unwrap());
    assert!(!crate::save_page(&pool, board, design, maya.id, "Design", "late edit").await.unwrap());
    let first = space_docs::versions(&pool, board, design).await.unwrap().unwrap()[0].id;
    assert!(!crate::restore_version(&pool, board, design, first, maya.id).await);
    assert_eq!(pages::find(&pool, board, design).await.unwrap().unwrap().body, "");
}
