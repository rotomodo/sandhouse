//! `db::presentations`: presentations in their spaces, saving over a
//! version (and being turned away when someone saved first), copies, the
//! trash (with the shared `trash` tests), keeping each board's to itself,
//! and private spaces' presentations staying their owner's.

use models::{
    slides::{Saved, Slide, SlideDoc, SlideLayout, SlideTheme},
    space::SpaceKind,
};
use backend::db::{
    boards, presentations, spaces,
    spaces::{Holder, Sight},
};
use sqlx::{PgPool, types::Uuid};

use crate::{space_of, trash::{Kind, new_space, trash_contract}, user, ANYONE};

struct Presentations;

impl Kind for Presentations {
    type Key = Uuid;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
        let space = new_space(pool, board, SpaceKind::Slides, by, private).await;
        (presentations::create(pool, board, space, by, "Roadmap", &deck()).await.unwrap().unwrap(), space)
    }
    async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
        presentations::trash(pool, board, id, by).await.unwrap()
    }
    async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        presentations::restore(pool, board, id).await.unwrap()
    }
    async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        presentations::delete(pool, board, id).await.unwrap()
    }
    async fn trashed(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
        let trashed = presentations::trashed(pool, board, viewer).await.unwrap();
        trashed.into_iter().map(|d| (d.id, d.trashed_by.map(|by| by.id))).collect()
    }
    async fn listed(pool: &PgPool, board: Uuid, space: Uuid, _: Uuid) -> Vec<Uuid> {
        presentations::list(pool, board, space).await.unwrap().into_iter().map(|d| d.id).collect()
    }
    async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
        presentations::find(pool, board, id).await.unwrap().map(|d| d.trashed_at.is_some())
    }
}

trash_contract!(Presentations in a space);

/// A title slide and a slide of points, on a dark theme.
fn deck() -> SlideDoc {
    let title = Slide { title: "Roadmap".into(), body: "Spring".into(), ..Slide::new(SlideLayout::Title) };
    let points = Slide { title: "Next".into(), body: "- Ship slides\n- Present".into(), notes: "Mention the timeline".into(), ..Slide::new(SlideLayout::Content) };
    SlideDoc { theme: SlideTheme::Night, slides: vec![title, points] }
}

#[sqlx::test]
async fn presentations_save_over_the_version_they_started_from(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Slides).await;

    let id = presentations::create(&pool, board, space, maya.id, "Pitch", &SlideDoc::default()).await.unwrap().unwrap();
    let found = presentations::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((found.version, found.doc.slides.len(), found.trashed_at), (0, 0, None));

    // Saved over 0: version 1, with what was drawn.
    let doc = deck();
    let saved = presentations::save(&pool, board, id, 0, &doc, maya.id).await.unwrap().unwrap();
    assert_eq!(saved, Saved::Saved { version: 1 });
    let found = presentations::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((found.doc, found.version), (doc.clone(), 1));
    assert_eq!(found.updated_by.map(|by| by.id), Some(maya.id));
    assert_eq!(presentations::version(&pool, board, id).await.unwrap(), Some(1));

    // Someone still on 0 is turned away, with what's there now, and
    // nothing changes.
    let stale = SlideDoc::default();
    match presentations::save(&pool, board, id, 0, &stale, jonah.id).await.unwrap().unwrap() {
        Saved::Behind { latest } => assert_eq!((latest.version, latest.doc), (1, doc.clone())),
        other => panic!("expected Behind, got {other:?}"),
    }
    assert_eq!(presentations::find(&pool, board, id).await.unwrap().unwrap().doc, doc);

    // The list has it, with its first slide, and counts it on the space.
    let listed = presentations::list(&pool, board, space).await.unwrap();
    assert_eq!(listed.iter().map(|d| (d.id, d.slide_count)).collect::<Vec<_>>(), [(id, 2)]);
    let counted = spaces::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(counted.iter().find(|s| s.id == space).unwrap().count, 1);
}

#[sqlx::test]
async fn presentations_only_go_in_live_slide_spaces(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    let doc = SlideDoc::default();
    assert_eq!(presentations::create(&pool, board, pages, maya.id, "Nope", &doc).await.unwrap(), None);

    // Another board's space can't be reached through this one.
    let other = boards::create(&pool, maya.id, "Other").await.unwrap();
    let theirs = space_of(&pool, other, SpaceKind::Slides).await;
    assert_eq!(presentations::create(&pool, board, theirs, maya.id, "Nope", &doc).await.unwrap(), None);
    let id = presentations::create(&pool, other, theirs, maya.id, "Theirs", &doc).await.unwrap().unwrap();
    assert!(presentations::find(&pool, board, id).await.unwrap().is_none());
    assert_eq!(presentations::save(&pool, board, id, 0, &deck(), maya.id).await.unwrap(), None);
    assert!(!presentations::rename(&pool, board, id, "Mine now").await.unwrap());

    // A space in the trash takes its presentations along: they can't be saved
    // or added to until it's back.
    let space = space_of(&pool, board, SpaceKind::Slides).await;
    let id = presentations::create(&pool, board, space, maya.id, "Roadmap", &doc).await.unwrap().unwrap();
    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    assert_eq!(presentations::save(&pool, board, id, 0, &deck(), maya.id).await.unwrap(), None);
    assert_eq!(presentations::create(&pool, board, space, maya.id, "More", &doc).await.unwrap(), None);
    assert!(spaces::restore(&pool, board, space).await.unwrap());
    assert!(matches!(presentations::save(&pool, board, id, 0, &deck(), maya.id).await.unwrap(), Some(Saved::Saved { version: 1 })));
}

#[sqlx::test]
async fn presentations_copy_rename_and_stay_put_in_the_trash(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Slides).await;
    let first = presentations::create(&pool, board, space, maya.id, "Roadmap", &deck()).await.unwrap().unwrap();
    let last = presentations::create(&pool, board, space, maya.id, "Last", &SlideDoc::default()).await.unwrap().unwrap();

    // The copy goes just after what it copies.
    let copy = presentations::duplicate(&pool, board, first, maya.id).await.unwrap().unwrap();
    let listed = presentations::list(&pool, board, space).await.unwrap();
    assert_eq!(listed.iter().map(|d| d.id).collect::<Vec<_>>(), [first, copy, last]);
    assert_eq!(listed[1].title, "Copy of Roadmap");
    assert_eq!((listed[1].first.clone(), listed[1].theme), (listed[0].first.clone(), listed[0].theme));

    assert!(presentations::rename(&pool, board, copy, "Roadmap v2").await.unwrap());

    // In the trash: can't be saved over or renamed.
    assert!(presentations::trash(&pool, board, copy, maya.id).await.unwrap());
    assert_eq!(presentations::save(&pool, board, copy, 0, &SlideDoc::default(), maya.id).await.unwrap(), None);
    assert!(!presentations::rename(&pool, board, copy, "Nope").await.unwrap());
    let trashed = presentations::trashed(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trashed.iter().map(|d| (d.id, d.title.as_str())).collect::<Vec<_>>(), [(copy, "Roadmap v2")]);
    assert_eq!(presentations::list(&pool, board, space).await.unwrap().len(), 2);
}

#[sqlx::test]
async fn a_private_spaces_presentations_are_its_owners(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let shared = new_space(&pool, board, SpaceKind::Slides, maya.id, false).await;
    let private = new_space(&pool, board, SpaceKind::Slides, maya.id, true).await;
    let open = presentations::create(&pool, board, shared, maya.id, "Team", &deck()).await.unwrap().unwrap();
    let mine = presentations::create(&pool, board, private, maya.id, "Draft", &deck()).await.unwrap().unwrap();

    assert_eq!(spaces::sight(&pool, board, Holder::Presentation(open), jonah.id).await.unwrap(), Sight::Shared);
    assert_eq!(spaces::sight(&pool, board, Holder::Presentation(mine), maya.id).await.unwrap(), Sight::Own);
    assert_eq!(spaces::sight(&pool, board, Holder::Presentation(mine), jonah.id).await.unwrap(), Sight::Hidden);
    // Not on this board: nobody's, and so nothing to find either.
    let other = boards::create(&pool, maya.id, "Other").await.unwrap();
    assert_eq!(spaces::sight(&pool, other, Holder::Presentation(mine), jonah.id).await.unwrap(), Sight::Shared);
}
