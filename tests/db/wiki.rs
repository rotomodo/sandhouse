//! Wikis, and what wiki pages have that other pages share: page history
//! (`db::space_docs::{versions, at_version}`), links between
//! pages (`db::pages::linked_from`, kept as `space_docs.wiki_links`), and
//! public wikis (`db::spaces::public_wiki`, `db::pages::public_wiki_view`).

use backend::db::{boards, pages, space_docs, spaces};
use models::{
    page::{DiffKind, PAGE},
    space::SpaceKind,
    space_doc::Version,
};
use sqlx::{PgPool, types::Uuid};

use crate::{notes, set_public, space_of, user};

/// The page's revisions, newest first.
async fn history(pool: &PgPool, board: Uuid, page: Uuid) -> Vec<Version> {
    space_docs::versions(pool, board, page).await.unwrap().expect("page exists")
}

/// Who made each revision, newest first.
async fn editors(pool: &PgPool, board: Uuid, page: Uuid) -> Vec<Uuid> {
    history(pool, board, page).await.iter().map(|r| r.edited_by.as_ref().unwrap().id).collect()
}

/// Moves the page's history an hour back, as if its last edit was a while
/// ago.
async fn an_hour_later(pool: &PgPool, page: Uuid) {
    sqlx::query(
        "UPDATE space_doc_versions
         SET created_at = created_at - interval '1 hour', updated_at = updated_at - interval '1 hour'
         WHERE doc_id = $1",
    )
    .bind(page)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test]
async fn one_persons_stretch_of_saves_is_one_revision(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;

    // Making a page, even untitled and empty, is where its history starts.
    let blank = pages::create(&pool, board, wiki, None, maya.id, "", "").await.unwrap().unwrap();
    assert_eq!(editors(&pool, board, blank).await, [maya.id]);

    let rules = pages::create(&pool, board, wiki, None, maya.id, "Rules", "").await.unwrap().unwrap();
    assert!(crate::save_page(&pool, board, rules, maya.id, "Rules", "One").await.unwrap());
    assert!(crate::save_page(&pool, board, rules, maya.id, "Rules", "One sees").await.unwrap());
    assert_eq!(editors(&pool, board, rules).await, [maya.id], "creating and typing: one stretch");
    let newest = &history(&pool, board, rules).await[0];
    let view = crate::page_version(&pool, board, rules, newest.id).await.unwrap();
    assert_eq!(view.body, "One sees", "brought up to date");

    // Someone else's save is theirs.
    assert!(crate::save_page(&pool, board, rules, jonah.id, "Rules", "One sees the room").await.unwrap());
    assert!(crate::save_page(&pool, board, rules, jonah.id, "Rules", "One sees the room.").await.unwrap());
    assert_eq!(editors(&pool, board, rules).await, [jonah.id, maya.id]);

    // And after a pause, the same person's is a new stretch.
    an_hour_later(&pool, rules).await;
    assert!(crate::save_page(&pool, board, rules, jonah.id, "Rules", "Two see the room.").await.unwrap());
    assert_eq!(editors(&pool, board, rules).await, [jonah.id, jonah.id, maya.id]);

    // Not another board's page.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(space_docs::versions(&pool, zine, rules).await.unwrap().is_none());
}

#[sqlx::test]
async fn renames_are_kept_and_revisions_show_what_they_changed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let setup = pages::create(&pool, board, wiki, None, maya.id, "Setup", "").await.unwrap().unwrap();
    assert!(crate::save_page(&pool, board, setup, jonah.id, "Setup", "one\ntwo").await.unwrap());
    let renamed =
        crate::edit_page(&pool, board, setup, maya.id, Some("Getting set up"), crate::Body::Keep).await.unwrap();
    assert_eq!(renamed, backend::db::space_docs::Changed::Done(()));

    let revisions = history(&pool, board, setup).await;
    let titles: Vec<&str> = revisions.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["Getting set up", "Setup", "Setup"]);
    assert_eq!(editors(&pool, board, setup).await, [maya.id, jonah.id, maya.id]);

    // The rename: a new title, the same text.
    let renamed = crate::page_version(&pool, board, setup, revisions[0].id).await.unwrap();
    assert_eq!(renamed.old_title.as_deref(), Some("Setup"));
    assert!(renamed.diff.iter().all(|line| line.kind == DiffKind::Same));
    assert_eq!(renamed.diff.len(), 2);

    // Jonah's save: the text, against the empty page before it.
    let saved = crate::page_version(&pool, board, setup, revisions[1].id).await.unwrap();
    assert_eq!(saved.old_title, None);
    let added: Vec<(DiffKind, &str)> = saved.diff.iter().map(|l| (l.kind, l.text.as_str())).collect();
    assert_eq!(added, [(DiffKind::Added, "one"), (DiffKind::Added, "two")]);

    // The first has nothing before it.
    let first = crate::page_version(&pool, board, setup, revisions[2].id).await.unwrap();
    assert_eq!((first.old_title, first.diff.len()), (None, 0));

    // A revision is only found through its own page and board.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let other = pages::create(&pool, board, wiki, None, maya.id, "Other", "").await.unwrap().unwrap();
    assert!(crate::page_version(&pool, zine, setup, revisions[0].id).await.is_none());
    assert!(crate::page_version(&pool, board, other, revisions[0].id).await.is_none());
}

#[sqlx::test]
async fn restoring_a_revision_adds_one_and_loses_nothing(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let rules = pages::create(&pool, board, wiki, None, maya.id, "Rules", "").await.unwrap().unwrap();
    assert!(crate::save_page(&pool, board, rules, maya.id, "Rules", "v1").await.unwrap());
    assert!(crate::save_page(&pool, board, rules, jonah.id, "House rules", "v2").await.unwrap());
    let before = history(&pool, board, rules).await;
    assert_eq!(before.len(), 2);
    let v1 = before[1].id;

    // Maya's restore follows Jonah's save, but even right after her own
    // it's a revision of its own.
    assert!(crate::restore_version(&pool, board, rules, v1, maya.id).await);
    let page = pages::find(&pool, board, rules).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str()), ("Rules", "v1"));
    assert_eq!(page.updated_by.unwrap().id, maya.id);
    assert!(crate::restore_version(&pool, board, rules, before[0].id, maya.id).await);
    let after = history(&pool, board, rules).await;
    assert_eq!(after.len(), 4);
    assert_eq!(after[2..].iter().map(|r| r.id).collect::<Vec<_>>(), before.iter().map(|r| r.id).collect::<Vec<_>>());
    let restored = crate::page_version(&pool, board, rules, after[1].id).await.unwrap();
    assert_eq!((restored.body.as_str(), restored.old_title.as_deref()), ("v1", Some("House rules")));
    assert_eq!(pages::find(&pool, board, rules).await.unwrap().unwrap().body, "v2");

    // Not another page's revision, nor into the trash.
    let other = pages::create(&pool, board, wiki, None, maya.id, "Other", "").await.unwrap().unwrap();
    assert!(!crate::restore_version(&pool, board, other, v1, maya.id).await);
    assert!(space_docs::trash(&pool, board, rules, &PAGE, maya.id).await.unwrap());
    assert!(!crate::restore_version(&pool, board, rules, v1, maya.id).await);
    assert_eq!(history(&pool, board, rules).await.len(), 4);
}

#[sqlx::test]
async fn history_keeps_the_newest_two_hundred(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let page = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Log", "").await.unwrap().unwrap();
    // Taking turns, so each save is a revision: 201 with the first.
    for i in 0..200 {
        let by = if i % 2 == 0 { jonah.id } else { maya.id };
        assert!(crate::save_page(&pool, board, page, by, "Log", &i.to_string()).await.unwrap());
    }
    let revisions = history(&pool, board, page).await;
    assert_eq!(revisions.len(), 200);
    let newest = crate::page_version(&pool, board, page, revisions[0].id).await.unwrap();
    let oldest = crate::page_version(&pool, board, page, revisions[199].id).await.unwrap();
    assert_eq!((newest.body.as_str(), oldest.body.as_str()), ("199", "0"), "the empty first one went");
}

#[sqlx::test]
async fn linked_from_finds_links_in_the_same_space_outside_code(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let me = maya.id;
    let page = |title: &'static str, body: &'static str, parent: Option<Uuid>| {
        let pool = pool.clone();
        async move {
            let id = pages::create(&pool, board, wiki, parent, me, title, "").await.unwrap().unwrap();
            assert!(crate::save_page(&pool, board, id, me, title, body).await.unwrap());
            id
        }
    };
    let setup = page("Setup", "How to set up.", None).await;
    let intro = page("Intro", "Start with [[setup]].", None).await;
    let deeper = page("Deeper", "Again: [[ SETUP |the setup]]", Some(intro)).await;
    page("Code", "`[[Setup]]` and\n\n```\n[[Setup]]\n```", None).await;
    page("Elsewhere", "[[Rules]] and [Setup](https://example.com)", None).await;
    let binned = page("Binned", "[[Setup]]", None).await;
    assert!(space_docs::trash(&pool, board, binned, &PAGE, maya.id).await.unwrap());
    // The same title in another space isn't a link to this one.
    let other =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Notes", "").await.unwrap().unwrap();
    assert!(crate::save_page(&pool, board, other, maya.id, "Notes", "[[Setup]]").await.unwrap());

    let mut found: Vec<Uuid> = pages::linked_from(&pool, board, setup).await.unwrap().iter().map(|p| p.id).collect();
    found.sort();
    let mut expected = vec![intro, deeper];
    expected.sort();
    assert_eq!(found, expected);

    // Nothing links to an untitled page, and nothing's found through
    // another board.
    let untitled = pages::create(&pool, board, wiki, None, maya.id, "", "").await.unwrap().unwrap();
    assert!(pages::linked_from(&pool, board, untitled).await.unwrap().is_empty());
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(pages::linked_from(&pool, zine, setup).await.unwrap().is_empty());
}

#[sqlx::test]
async fn only_public_wikis_out_of_the_trash_can_be_read_by_anyone(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let notes = notes(&pool, board).await;
    let rules = pages::create(&pool, board, wiki, None, maya.id, "Rules", "").await.unwrap().unwrap();
    let setup = pages::create(&pool, board, wiki, Some(rules), maya.id, "Setup", "").await.unwrap().unwrap();
    let binned = pages::create(&pool, board, wiki, None, maya.id, "Binned", "").await.unwrap().unwrap();
    assert!(space_docs::trash(&pool, board, binned, &PAGE, maya.id).await.unwrap());

    // Members only, to start with.
    assert!(spaces::public_wiki(&pool, wiki).await.unwrap().is_none());

    assert!(set_public(&pool, board, wiki, true).await);
    let public = spaces::public_wiki(&pool, wiki).await.unwrap().unwrap();
    assert_eq!(
        (public.board_name.as_str(), public.space.kind, public.space.is_public),
        ("Co-op puzzle game", SpaceKind::Wiki, true)
    );
    assert_eq!(
        public.pages.iter().map(|p| (p.id, p.parent_id)).collect::<Vec<_>>(),
        [(rules, None), (setup, Some(rules))]
    );
    assert_eq!(public.space.count, 2);

    // Only wikis can be, and only through their own board.
    assert!(!set_public(&pool, board, notes, true).await);
    assert!(spaces::public_wiki(&pool, notes).await.unwrap().is_none());
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(!set_public(&pool, zine, wiki, false).await);

    // In the trash, it's gone for everyone else, and back when it is.
    assert!(spaces::trash(&pool, board, wiki, maya.id).await.unwrap());
    assert!(spaces::public_wiki(&pool, wiki).await.unwrap().is_none());
    assert!(spaces::restore(&pool, board, wiki).await.unwrap());
    assert!(spaces::public_wiki(&pool, wiki).await.unwrap().is_some());

    assert!(set_public(&pool, board, wiki, false).await);
    assert!(spaces::public_wiki(&pool, wiki).await.unwrap().is_none());
}

#[sqlx::test]
async fn a_wiki_opens_on_a_home_page_of_its_own(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let notes = notes(&pool, board).await;
    let home =
        |pool: PgPool| async move { spaces::find(&pool, board, wiki).await.unwrap().expect("wiki exists").0.home_page };
    let rules = pages::create(&pool, board, wiki, None, maya.id, "Rules", "").await.unwrap().unwrap();
    let elsewhere = pages::create(&pool, board, notes, None, maya.id, "Plans", "").await.unwrap().unwrap();
    assert_eq!(home(pool.clone()).await, None, "none until one's set");

    assert!(spaces::set_home(&pool, board, wiki, Some(rules)).await.unwrap());
    assert_eq!(home(pool.clone()).await, Some(rules));
    let listed = spaces::list(&pool, board, maya.id).await.unwrap();
    assert_eq!(listed.iter().find(|space| space.id == wiki).unwrap().home_page, Some(rules));

    // Only one of its own pages, out of the trash, and only for a wiki.
    assert!(!spaces::set_home(&pool, board, wiki, Some(elsewhere)).await.unwrap());
    assert!(!spaces::set_home(&pool, board, notes, Some(elsewhere)).await.unwrap());
    let old = pages::create(&pool, board, wiki, None, maya.id, "Old", "").await.unwrap().unwrap();
    assert!(space_docs::trash(&pool, board, old, &PAGE, maya.id).await.unwrap());
    assert!(!spaces::set_home(&pool, board, wiki, Some(old)).await.unwrap());
    assert_eq!(home(pool.clone()).await, Some(rules));

    // In the trash, it isn't offered as the home (links to the wiki go to
    // its space again), and it is once it's back.
    assert!(space_docs::trash(&pool, board, rules, &PAGE, maya.id).await.unwrap());
    assert_eq!(home(pool.clone()).await, None);
    assert!(space_docs::restore(&pool, board, rules, &PAGE).await.unwrap());
    assert_eq!(home(pool.clone()).await, Some(rules));

    // Deleted for good, it's no longer anyone's home.
    assert!(space_docs::trash(&pool, board, rules, &PAGE, maya.id).await.unwrap());
    assert!(space_docs::delete(&pool, board, rules, &PAGE).await.unwrap());
    assert_eq!(home(pool.clone()).await, None);

    // And it can be cleared by hand.
    let again = pages::create(&pool, board, wiki, None, maya.id, "Again", "").await.unwrap().unwrap();
    assert!(spaces::set_home(&pool, board, wiki, Some(again)).await.unwrap());
    assert!(spaces::set_home(&pool, board, wiki, None).await.unwrap());
    assert_eq!(home(pool.clone()).await, None);
}

/// What a wiki search finds, by title.
async fn found(pool: &PgPool, wiki: Uuid, board: Option<Uuid>, text: &str) -> Vec<String> {
    pages::search_wiki(pool, wiki, board, text, 10).await.unwrap().into_iter().map(|hit| hit.title).collect()
}

#[sqlx::test]
async fn wiki_search_finds_titles_first_then_bodies_and_only_whats_shown(pool: PgPool) {
    use backend::actions::Actor;

    use crate::actions::{board_with, signed_in, state};

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    let page = |title: &'static str, body: &'static str| crate::new_page(&as_maya, board, wiki, None, title, body);
    page("Setup", "Shuffle the dragon cards and deal five.").await.unwrap();
    page("Dragons", "The big ones.").await.unwrap();
    page("Secret dragon", "Maya's notes.").await.unwrap();
    let gone = page("Old dragon rules", "").await.unwrap();
    page("Odds", "100% of the time, it works.").await.unwrap();
    assert!(space_docs::trash(&pool, board, gone, &PAGE, maya.id).await.unwrap());

    // Titles first, then bodies; any case; not what's in the trash.
    let member = Some(board);
    assert_eq!(found(&pool, wiki, member, "DRAGON").await, ["Secret dragon", "Dragons", "Setup"]);
    let hits = pages::search_wiki(&pool, wiki, member, "dragon cards", 10).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].snippet, "Shuffle the dragon cards and deal five.");
    // LIKE's wildcards are only themselves.
    assert_eq!(found(&pool, wiki, member, "100%").await, ["Odds"]);
    assert!(found(&pool, wiki, member, "1_0").await.is_empty());

    // Nobody asking through another board finds anything.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(found(&pool, wiki, Some(zine), "dragon").await.is_empty());

    // The public: nothing until it's public.
    assert!(found(&pool, wiki, None, "dragon").await.is_empty());
    assert!(set_public(&pool, board, wiki, true).await);
    assert_eq!(found(&pool, wiki, None, "dragon").await, ["Secret dragon", "Dragons", "Setup"]);
}

#[sqlx::test]
async fn a_public_wiki_and_its_open_page_come_in_one_answer(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let rules = pages::create(&pool, board, wiki, None, maya.id, "Rules", "").await.unwrap().unwrap();
    let setup = pages::create(&pool, board, wiki, None, maya.id, "Setup", "").await.unwrap().unwrap();
    assert!(crate::save_page(&pool, board, rules, maya.id, "Rules", "First, [[Setup]].").await.unwrap());
    let elsewhere =
        pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Plans", "").await.unwrap().unwrap();

    assert!(pages::public_wiki_view(&pool, wiki, None).await.unwrap().is_none(), "not public yet");
    assert!(set_public(&pool, board, wiki, true).await);

    // No page asked for: the home page (the first, with none set).
    let home = pages::public_wiki_view(&pool, wiki, None).await.unwrap().unwrap();
    let open = home.page.as_ref().expect("a home page");
    assert_eq!(open.page.id, rules);
    assert_eq!(open.page.created_by, None, "who wrote it stays with the board");
    assert_eq!(home.wiki.pages.len(), 2);

    // A page asked for, with what links to it.
    let view = pages::public_wiki_view(&pool, wiki, Some(setup)).await.unwrap().unwrap().view().unwrap();
    assert_eq!(view.page.id, setup);
    assert_eq!(view.linked_from.iter().map(|p| p.id).collect::<Vec<_>>(), [rules]);
    assert_eq!(view.pages.len(), 2);

    // Not one of its pages, or in the trash: nothing.
    assert!(pages::public_wiki_view(&pool, wiki, Some(elsewhere)).await.unwrap().is_none());
    assert!(space_docs::trash(&pool, board, setup, &PAGE, maya.id).await.unwrap());
    assert!(pages::public_wiki_view(&pool, wiki, Some(setup)).await.unwrap().is_none());
}

#[sqlx::test]
async fn pages_from_before_wiki_links_were_kept_get_theirs_from_the_data_migration(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let setup = pages::create(&pool, board, wiki, None, maya.id, "Setup", "").await.unwrap().unwrap();
    let intro = pages::create(&pool, board, wiki, None, maya.id, "Intro", "").await.unwrap().unwrap();
    assert!(
        crate::save_page(&pool, board, intro, maya.id, "Intro", "Start with [[ setup |it]], not `[[Code]]`.")
            .await
            .unwrap()
    );
    assert_eq!(
        pages::linked_from(&pool, board, setup).await.unwrap().iter().map(|p| p.id).collect::<Vec<_>>(),
        [intro]
    );

    // As the pages already there were when the column came.
    sqlx::query("UPDATE space_docs SET wiki_links = NULL").execute(&pool).await.unwrap();
    assert!(pages::linked_from(&pool, board, setup).await.unwrap().is_empty());
    assert_eq!(backend::migrate::pending(&pool).await.unwrap().len(), 1);

    let pools = backend::Pools { db: pool.clone(), direct: pool.clone() };
    backend::migrate::run(&pools).await.unwrap();
    assert!(backend::migrate::pending(&pool).await.unwrap().is_empty());
    let links: Vec<String> = sqlx::query_scalar("SELECT unnest(wiki_links) FROM space_docs WHERE id = $1")
        .bind(intro)
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(links, ["setup"]);
    assert_eq!(
        pages::linked_from(&pool, board, setup).await.unwrap().iter().map(|p| p.id).collect::<Vec<_>>(),
        [intro]
    );
}
