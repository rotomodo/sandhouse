//! `db::sitemap`: the sitemap lists only what anyone may open without
//! signing in, so it never sends a search engine to a "not here" page.

use backend::db::{boards, pages, posts, sitemap, space_docs, spaces};
use models::{
    board::{JoinPolicy, Visibility},
    page::PAGE,
    post::{PostKind, PostStatus},
    space::SpaceKind,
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

    let listed: Vec<_> =
        sitemap::public(&pool).await.unwrap().posts.into_iter().map(|(id, kind, _)| (id, kind)).collect();
    assert_eq!(listed, [(open, PostKind::Game)]);
}

#[sqlx::test]
async fn only_pages_of_public_wikis_out_of_the_trash_are_listed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let guide = spaces::create(&pool, board, SpaceKind::Wiki, "Player guide", None, maya.id, false).await.unwrap();
    let draft = spaces::create(&pool, board, SpaceKind::Wiki, "Lore drafts", None, maya.id, false).await.unwrap();
    let notes = spaces::create(&pool, board, SpaceKind::Pages, "Notes", None, maya.id, false).await.unwrap();
    let how = pages::create(&pool, board, guide.id, None, maya.id, "How to play", "").await.unwrap().unwrap();
    let gone = pages::create(&pool, board, guide.id, None, maya.id, "Scrapped", "").await.unwrap().unwrap();
    assert!(space_docs::trash(&pool, board, gone, &PAGE, maya.id).await.unwrap());
    pages::create(&pool, board, draft.id, None, maya.id, "Backstory", "").await.unwrap().unwrap();
    pages::create(&pool, board, notes.id, None, maya.id, "Ideas", "").await.unwrap().unwrap();
    assert!(spaces::set_public(&pool, board, guide.id, true).await.unwrap());

    let listed = |pool: PgPool| async move {
        sitemap::public(&pool)
            .await
            .unwrap()
            .wiki_pages
            .into_iter()
            .map(|(space, page, _)| (space, page))
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(pool.clone()).await, [(guide.id, how)], "not private wikis, other spaces, or the trash");

    assert!(spaces::trash(&pool, board, guide.id, maya.id).await.unwrap());
    assert!(listed(pool.clone()).await.is_empty(), "nor a public wiki in the trash");
}

#[sqlx::test]
async fn public_diagrams_slides_and_decks_are_listed(pool: PgPool) {
    use crate::{diagrams::new_diagram, presentations::new_presentation};
    use backend::db::space_docs;
    use models::{
        diagram::{DIAGRAM, DiagramDoc},
        item::ItemKind,
        slides::SlideDoc,
    };

    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let maps = spaces::create(&pool, board, SpaceKind::Diagram, "Maps", None, maya.id, false).await.unwrap();
    let sketches = spaces::create(&pool, board, SpaceKind::Diagram, "Sketches", None, maya.id, false).await.unwrap();
    let study_space = spaces::create(&pool, board, SpaceKind::Study, "Rules", None, maya.id, false).await.unwrap();
    let talks = spaces::create(&pool, board, SpaceKind::Slides, "Talks", None, maya.id, false).await.unwrap();
    let map = new_diagram(&pool, board, maps.id, maya.id, "World", &DiagramDoc::default()).await;
    let gone = new_diagram(&pool, board, maps.id, maya.id, "Old world", &DiagramDoc::default()).await;
    assert!(space_docs::trash(&pool, board, gone, &DIAGRAM, maya.id).await.unwrap());
    new_diagram(&pool, board, sketches.id, maya.id, "Doodle", &DiagramDoc::default()).await;
    let deck = crate::study::new_deck(&pool, board, study_space.id, maya.id, "Rules", &[]).await;
    let note = pages::create(&pool, board, study_space.id, None, maya.id, "Glossary", "").await.unwrap().unwrap();
    let talk = new_presentation(&pool, board, talks.id, maya.id, "Pitch", &SlideDoc::starter()).await;
    for space in [maps.id, study_space.id, talks.id] {
        assert!(spaces::set_public(&pool, board, space, true).await.unwrap());
    }

    let public = sitemap::public(&pool).await.unwrap();
    let mut listed: Vec<_> = public.items.into_iter().map(|(kind, id, _)| (kind, id)).collect();
    listed.sort_by_key(|(_, id)| *id);
    let mut expected = vec![(ItemKind::Diagram, map), (ItemKind::Deck, deck), (ItemKind::Slides, talk)];
    expected.sort_by_key(|(_, id)| *id);
    assert_eq!(listed, expected, "not members-only spaces, or the trash");
    // A public study space's notes, as wiki pages are.
    assert_eq!(
        public.wiki_pages.into_iter().map(|(space, page, _)| (space, page)).collect::<Vec<_>>(),
        [(study_space.id, note)]
    );
}
