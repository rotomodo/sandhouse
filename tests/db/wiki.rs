//! Wikis, and what wiki pages have that other pages share: page history
//! (`db::pages::{history, revision, restore_revision}`), links between
//! pages (`db::pages::linked_from`), and public wikis
//! (`db::spaces::public_wiki`).

use models::{
    page::{DiffKind, Revision},
    space::SpaceKind,
};
use backend::db::{boards, pages, spaces};
use sqlx::{PgPool, types::Uuid};

use crate::{notes, space_of, user};

/// The page's revisions, newest first.
async fn history(pool: &PgPool, board: Uuid, page: Uuid) -> Vec<Revision> {
    pages::history(pool, board, page).await.unwrap().expect("page exists")
}

/// Who made each revision, newest first.
async fn editors(pool: &PgPool, board: Uuid, page: Uuid) -> Vec<Uuid> {
    history(pool, board, page).await.iter().map(|r| r.edited_by.as_ref().unwrap().id).collect()
}

/// Moves the page's history an hour back, as if its last edit was a while
/// ago.
async fn an_hour_later(pool: &PgPool, page: Uuid) {
    sqlx::query(
        "UPDATE page_revisions
         SET created_at = created_at - interval '1 hour', updated_at = updated_at - interval '1 hour'
         WHERE page_id = $1",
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

    // An untitled, empty page has nothing to keep yet.
    let blank = pages::create(&pool, board, wiki, None, maya.id, "").await.unwrap().unwrap();
    assert!(history(&pool, board, blank).await.is_empty());

    let rules = pages::create(&pool, board, wiki, None, maya.id, "Rules").await.unwrap().unwrap();
    assert!(pages::save(&pool, board, rules, maya.id, "Rules", "One").await.unwrap());
    assert!(pages::save(&pool, board, rules, maya.id, "Rules", "One sees").await.unwrap());
    assert_eq!(editors(&pool, board, rules).await, [maya.id], "creating and typing: one stretch");
    let newest = &history(&pool, board, rules).await[0];
    let view = pages::revision(&pool, board, rules, newest.id).await.unwrap().unwrap();
    assert_eq!(view.body, "One sees", "brought up to date");

    // Someone else's save is theirs.
    assert!(pages::save(&pool, board, rules, jonah.id, "Rules", "One sees the room").await.unwrap());
    assert!(pages::save(&pool, board, rules, jonah.id, "Rules", "One sees the room.").await.unwrap());
    assert_eq!(editors(&pool, board, rules).await, [jonah.id, maya.id]);

    // And after a pause, the same person's is a new stretch.
    an_hour_later(&pool, rules).await;
    assert!(pages::save(&pool, board, rules, jonah.id, "Rules", "Two see the room.").await.unwrap());
    assert_eq!(editors(&pool, board, rules).await, [jonah.id, jonah.id, maya.id]);

    // Not another board's page.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(pages::history(&pool, zine, rules).await.unwrap().is_none());
}

#[sqlx::test]
async fn renames_are_kept_and_revisions_show_what_they_changed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let setup = pages::create(&pool, board, wiki, None, maya.id, "Setup").await.unwrap().unwrap();
    assert!(pages::save(&pool, board, setup, jonah.id, "Setup", "one\ntwo").await.unwrap());
    assert!(pages::rename(&pool, board, setup, maya.id, "Getting set up").await.unwrap());

    let revisions = history(&pool, board, setup).await;
    let titles: Vec<&str> = revisions.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["Getting set up", "Setup", "Setup"]);
    assert_eq!(editors(&pool, board, setup).await, [maya.id, jonah.id, maya.id]);

    // The rename: a new title, the same text.
    let renamed = pages::revision(&pool, board, setup, revisions[0].id).await.unwrap().unwrap();
    assert_eq!(renamed.old_title.as_deref(), Some("Setup"));
    assert!(renamed.diff.iter().all(|line| line.kind == DiffKind::Same));
    assert_eq!(renamed.diff.len(), 2);

    // Jonah's save: the text, against the empty page before it.
    let saved = pages::revision(&pool, board, setup, revisions[1].id).await.unwrap().unwrap();
    assert_eq!(saved.old_title, None);
    let added: Vec<(DiffKind, &str)> = saved.diff.iter().map(|l| (l.kind, l.text.as_str())).collect();
    assert_eq!(added, [(DiffKind::Added, "one"), (DiffKind::Added, "two")]);

    // The first has nothing before it.
    let first = pages::revision(&pool, board, setup, revisions[2].id).await.unwrap().unwrap();
    assert_eq!((first.old_title, first.diff.len()), (None, 0));

    // A revision is only found through its own page and board.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let other = pages::create(&pool, board, wiki, None, maya.id, "Other").await.unwrap().unwrap();
    assert!(pages::revision(&pool, zine, setup, revisions[0].id).await.unwrap().is_none());
    assert!(pages::revision(&pool, board, other, revisions[0].id).await.unwrap().is_none());
}

#[sqlx::test]
async fn restoring_a_revision_adds_one_and_loses_nothing(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let rules = pages::create(&pool, board, wiki, None, maya.id, "Rules").await.unwrap().unwrap();
    assert!(pages::save(&pool, board, rules, maya.id, "Rules", "v1").await.unwrap());
    assert!(pages::save(&pool, board, rules, jonah.id, "House rules", "v2").await.unwrap());
    let before = history(&pool, board, rules).await;
    assert_eq!(before.len(), 2);
    let v1 = before[1].id;

    // Maya's restore follows Jonah's save, but even right after her own
    // it's a revision of its own.
    assert!(pages::restore_revision(&pool, board, rules, v1, maya.id).await.unwrap());
    let page = pages::find(&pool, board, rules).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str()), ("Rules", "v1"));
    assert_eq!(page.updated_by.unwrap().id, maya.id);
    assert!(pages::restore_revision(&pool, board, rules, before[0].id, maya.id).await.unwrap());
    let after = history(&pool, board, rules).await;
    assert_eq!(after.len(), 4);
    assert_eq!(after[2..].iter().map(|r| r.id).collect::<Vec<_>>(), before.iter().map(|r| r.id).collect::<Vec<_>>());
    let restored = pages::revision(&pool, board, rules, after[1].id).await.unwrap().unwrap();
    assert_eq!((restored.body.as_str(), restored.old_title.as_deref()), ("v1", Some("House rules")));
    assert_eq!(pages::find(&pool, board, rules).await.unwrap().unwrap().body, "v2");

    // Not another page's revision, nor into the trash.
    let other = pages::create(&pool, board, wiki, None, maya.id, "Other").await.unwrap().unwrap();
    assert!(!pages::restore_revision(&pool, board, other, v1, maya.id).await.unwrap());
    assert!(pages::trash(&pool, board, rules, maya.id).await.unwrap());
    assert!(!pages::restore_revision(&pool, board, rules, v1, maya.id).await.unwrap());
    assert_eq!(history(&pool, board, rules).await.len(), 4);
}

#[sqlx::test]
async fn history_keeps_the_newest_two_hundred(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let page = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Log").await.unwrap().unwrap();
    // Taking turns, so each save is a revision: 201 with the first.
    for i in 0..200 {
        let by = if i % 2 == 0 { jonah.id } else { maya.id };
        assert!(pages::save(&pool, board, page, by, "Log", &i.to_string()).await.unwrap());
    }
    let revisions = history(&pool, board, page).await;
    assert_eq!(revisions.len(), 200);
    let newest = pages::revision(&pool, board, page, revisions[0].id).await.unwrap().unwrap();
    let oldest = pages::revision(&pool, board, page, revisions[199].id).await.unwrap().unwrap();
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
            let id = pages::create(&pool, board, wiki, parent, me, title).await.unwrap().unwrap();
            assert!(pages::save(&pool, board, id, me, title, body).await.unwrap());
            id
        }
    };
    let setup = page("Setup", "How to set up.", None).await;
    let intro = page("Intro", "Start with [[setup]].", None).await;
    let deeper = page("Deeper", "Again: [[ SETUP |the setup]]", Some(intro)).await;
    page("Code", "`[[Setup]]` and\n\n```\n[[Setup]]\n```", None).await;
    page("Elsewhere", "[[Rules]] and [Setup](https://example.com)", None).await;
    let binned = page("Binned", "[[Setup]]", None).await;
    assert!(pages::trash(&pool, board, binned, maya.id).await.unwrap());
    // The same title in another space isn't a link to this one.
    let other = pages::create(&pool, board, notes(&pool, board).await, None, maya.id, "Notes").await.unwrap().unwrap();
    assert!(pages::save(&pool, board, other, maya.id, "Notes", "[[Setup]]").await.unwrap());

    let mut found: Vec<Uuid> = pages::linked_from(&pool, board, setup, None).await.unwrap().iter().map(|p| p.id).collect();
    found.sort();
    let mut expected = vec![intro, deeper];
    expected.sort();
    assert_eq!(found, expected);

    // Nothing links to an untitled page, and nothing's found through
    // another board.
    let untitled = pages::create(&pool, board, wiki, None, maya.id, "").await.unwrap().unwrap();
    assert!(pages::linked_from(&pool, board, untitled, None).await.unwrap().is_empty());
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(pages::linked_from(&pool, zine, setup, None).await.unwrap().is_empty());
}

#[sqlx::test]
async fn only_public_wikis_out_of_the_trash_can_be_read_by_anyone(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let notes = notes(&pool, board).await;
    let rules = pages::create(&pool, board, wiki, None, maya.id, "Rules").await.unwrap().unwrap();
    let setup = pages::create(&pool, board, wiki, Some(rules), maya.id, "Setup").await.unwrap().unwrap();
    let binned = pages::create(&pool, board, wiki, None, maya.id, "Binned").await.unwrap().unwrap();
    assert!(pages::trash(&pool, board, binned, maya.id).await.unwrap());

    // Members only, to start with.
    assert!(spaces::public_wiki(&pool, wiki).await.unwrap().is_none());

    assert!(spaces::set_public(&pool, board, wiki, true).await.unwrap());
    let public = spaces::public_wiki(&pool, wiki).await.unwrap().unwrap();
    assert_eq!((public.board_name.as_str(), public.space.kind, public.space.is_public), ("Co-op puzzle game", SpaceKind::Wiki, true));
    assert_eq!(public.pages.iter().map(|p| (p.id, p.parent_id)).collect::<Vec<_>>(), [(rules, None), (setup, Some(rules))]);
    assert_eq!(public.space.count, 2);

    // Only wikis can be, and only through their own board.
    assert!(!spaces::set_public(&pool, board, notes, true).await.unwrap());
    assert!(spaces::public_wiki(&pool, notes).await.unwrap().is_none());
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(!spaces::set_public(&pool, zine, wiki, false).await.unwrap());

    // In the trash, it's gone for everyone else, and back when it is.
    assert!(spaces::trash(&pool, board, wiki, maya.id).await.unwrap());
    assert!(spaces::public_wiki(&pool, wiki).await.unwrap().is_none());
    assert!(spaces::restore(&pool, board, wiki).await.unwrap());
    assert!(spaces::public_wiki(&pool, wiki).await.unwrap().is_some());

    assert!(spaces::set_public(&pool, board, wiki, false).await.unwrap());
    assert!(spaces::public_wiki(&pool, wiki).await.unwrap().is_none());
}

#[sqlx::test]
async fn a_wiki_opens_on_a_home_page_of_its_own(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let notes = notes(&pool, board).await;
    let home = |pool: PgPool| async move {
        spaces::find(&pool, board, wiki).await.unwrap().expect("wiki exists").0.home_page
    };
    let rules = pages::create(&pool, board, wiki, None, maya.id, "Rules").await.unwrap().unwrap();
    let elsewhere = pages::create(&pool, board, notes, None, maya.id, "Plans").await.unwrap().unwrap();
    assert_eq!(home(pool.clone()).await, None, "none until one's set");

    assert!(spaces::set_home(&pool, board, wiki, Some(rules)).await.unwrap());
    assert_eq!(home(pool.clone()).await, Some(rules));
    let listed = spaces::list(&pool, board, maya.id).await.unwrap();
    assert_eq!(listed.iter().find(|space| space.id == wiki).unwrap().home_page, Some(rules));

    // Only one of its own pages, out of the trash, and only for a wiki.
    assert!(!spaces::set_home(&pool, board, wiki, Some(elsewhere)).await.unwrap());
    assert!(!spaces::set_home(&pool, board, notes, Some(elsewhere)).await.unwrap());
    let old = pages::create(&pool, board, wiki, None, maya.id, "Old").await.unwrap().unwrap();
    assert!(pages::trash(&pool, board, old, maya.id).await.unwrap());
    assert!(!spaces::set_home(&pool, board, wiki, Some(old)).await.unwrap());
    assert_eq!(home(pool.clone()).await, Some(rules));

    // In the trash, it isn't offered as the home (links to the wiki go to
    // its space again), and it is once it's back.
    assert!(pages::trash(&pool, board, rules, maya.id).await.unwrap());
    assert_eq!(home(pool.clone()).await, None);
    assert!(pages::restore(&pool, board, rules).await.unwrap());
    assert_eq!(home(pool.clone()).await, Some(rules));

    // Deleted for good, it's no longer anyone's home.
    assert!(pages::trash(&pool, board, rules, maya.id).await.unwrap());
    assert!(pages::delete(&pool, board, rules).await.unwrap());
    assert_eq!(home(pool.clone()).await, None);

    // And it can be cleared by hand.
    let again = pages::create(&pool, board, wiki, None, maya.id, "Again").await.unwrap().unwrap();
    assert!(spaces::set_home(&pool, board, wiki, Some(again)).await.unwrap());
    assert!(spaces::set_home(&pool, board, wiki, None).await.unwrap());
    assert_eq!(home(pool.clone()).await, None);
}

/// What a wiki search finds, by title.
async fn found(pool: &PgPool, wiki: Uuid, member: Option<(Uuid, Uuid)>, text: &str) -> Vec<String> {
    pages::search_wiki(pool, wiki, member, text, 10).await.unwrap().into_iter().map(|hit| hit.title).collect()
}

#[sqlx::test]
async fn wiki_search_finds_titles_first_then_bodies_and_only_whats_shown(pool: PgPool) {
    use backend::actions::{self, Actor};
    use models::space::Visibility;

    use crate::actions::{board_with, signed_in, state};

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));
    let page =
        |title: &'static str, body: &'static str| actions::pages::create(&as_maya, board, wiki, None, title, body);
    page("Setup", "Shuffle the dragon cards and deal five.").await.unwrap();
    page("Dragons", "The big ones.").await.unwrap();
    let secret = page("Secret dragon", "Maya's notes.").await.unwrap();
    let gone = page("Old dragon rules", "").await.unwrap();
    page("Odds", "100% of the time, it works.").await.unwrap();
    assert!(pages::trash(&pool, board, gone, maya.id).await.unwrap());
    actions::pages::set_visibility(&as_maya, board, secret, Some(Visibility::Private)).await.unwrap();

    // Titles first, then bodies; any case; not what's in the trash.
    let member = Some((board, maya.id));
    assert_eq!(found(&pool, wiki, member, "DRAGON").await, ["Secret dragon", "Dragons", "Setup"]);
    let hits = pages::search_wiki(&pool, wiki, member, "dragon cards", 10).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].snippet, "Shuffle the dragon cards and deal five.");
    // LIKE's wildcards are only themselves.
    assert_eq!(found(&pool, wiki, member, "100%").await, ["Odds"]);
    assert!(found(&pool, wiki, member, "1_0").await.is_empty());

    // Someone a page is kept from doesn't find it.
    assert_eq!(found(&pool, wiki, Some((board, priya.id)), "dragon").await, ["Dragons", "Setup"]);
    // Nor does anyone asking through another board.
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert!(found(&pool, wiki, Some((zine, maya.id)), "dragon").await.is_empty());

    // The public: nothing until it's public, then not what's limited.
    assert!(found(&pool, wiki, None, "dragon").await.is_empty());
    assert!(spaces::set_public(&pool, board, wiki, true).await.unwrap());
    assert_eq!(found(&pool, wiki, None, "dragon").await, ["Dragons", "Setup"]);
}
