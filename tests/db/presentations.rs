//! `db::presentations` and `actions::slides`: presentations (space
//! documents, `db::space_docs`) in their spaces, saving from a version
//! (merged with what others saved since), copies, the trash (with the
//! shared `trash` tests), keeping each board's to itself, and private
//! spaces' presentations staying their owner's.

use std::collections::HashSet;

use backend::{
    actions::{self, ActionError, ActionResult, Actor},
    db::{
        boards, presentations, space_docs, spaces,
        spaces::{Holder, Sight},
    },
};
use models::{
    slides::{PRESENTATION, Saved, Slide, SlideDoc, SlideLayout, SlideTheme},
    space::SpaceKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    ANYONE, space_of,
    study::app_user,
    trash::{Kind, new_space, trash_contract},
    user,
};

/// A new presentation in `space` by `by`, with `doc`, through the app.
pub(crate) async fn new_presentation(
    pool: &PgPool,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    title: &str,
    doc: &SlideDoc,
) -> Uuid {
    let (state, by) = app_user(pool, by).await;
    actions::slides::create(&Actor::app(&state, &by), board, space, title, doc).await.unwrap()
}

/// The version presentation `id` is at now.
async fn version(pool: &PgPool, board: Uuid, id: Uuid) -> String {
    presentations::version(pool, board, id).await.unwrap().expect("presentation exists")
}

/// An action refused for want of what it was for.
fn gone<T: std::fmt::Debug>(result: ActionResult<T>) {
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
}

struct Presentations;

impl Kind for Presentations {
    type Key = Uuid;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
        let space = new_space(pool, board, SpaceKind::Slides, by, private).await;
        (new_presentation(pool, board, space, by, "Roadmap", &deck()).await, space)
    }
    async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
        space_docs::trash(pool, board, id, &PRESENTATION, by).await.unwrap()
    }
    async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        space_docs::restore(pool, board, id, &PRESENTATION).await.unwrap()
    }
    async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        space_docs::delete(pool, board, id, &PRESENTATION).await.unwrap()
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
    let points = Slide {
        title: "Next".into(),
        body: "- Ship slides\n- Present".into(),
        notes: "Mention the timeline".into(),
        ..Slide::new(SlideLayout::Content)
    };
    SlideDoc { theme: SlideTheme::Night, slides: vec![title, points] }
}

#[sqlx::test]
async fn presentations_save_from_their_version_and_merge_with_others(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Slides).await;

    let id = new_presentation(&pool, board, space, maya.id, "Pitch", &SlideDoc::default()).await;
    let found = presentations::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((found.doc.slides.len(), found.trashed_at), (0, None));
    let start = found.version;

    // Saved from where it started: a new version, with what was made.
    let doc = deck();
    let saved = presentations::save(&pool, board, id, &start, &doc, maya.id).await.unwrap().unwrap().unwrap();
    let Saved::Saved { version: after_maya } = saved else { panic!("expected Saved, got {saved:?}") };
    assert_ne!(after_maya, start);
    let found = presentations::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((&found.doc, &found.version), (&doc, &after_maya));
    assert_eq!(found.updated_by.map(|by| by.id), Some(maya.id));
    assert_eq!(presentations::version(&pool, board, id).await.unwrap(), Some(after_maya.clone()));

    // Someone still on the first version adds a slide: it's merged with
    // Maya's, not refused, and both are kept, on her theme.
    let thanks = Slide { title: "Thanks".into(), ..Slide::new(SlideLayout::Title) };
    let stale = SlideDoc { slides: vec![thanks.clone()], ..SlideDoc::default() };
    let saved = presentations::save(&pool, board, id, &start, &stale, jonah.id).await.unwrap().unwrap().unwrap();
    let Saved::Merged { version, doc: merged } = saved else { panic!("expected Merged, got {saved:?}") };
    assert_ne!(version, after_maya);
    let both: HashSet<Uuid> = doc.slides.iter().chain([&thanks]).map(|slide| slide.id).collect();
    assert_eq!(merged.slides.iter().map(|slide| slide.id).collect::<HashSet<_>>(), both);
    assert_eq!(merged.theme, SlideTheme::Night);
    let found = presentations::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((&found.doc, &found.version), (&merged, &version));
    assert_eq!(found.updated_by.map(|by| by.id), Some(jonah.id));

    // The list has it, with its slides counted, and counts it on the space.
    let listed = presentations::list(&pool, board, space).await.unwrap();
    assert_eq!(listed.iter().map(|d| (d.id, d.slide_count)).collect::<Vec<_>>(), [(id, 3)]);
    let counted = spaces::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(counted.iter().find(|s| s.id == space).unwrap().count, 1);
}

#[sqlx::test]
async fn presentations_only_go_in_live_slide_spaces(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    let doc = SlideDoc::default();
    let result = actions::slides::create(&app, board, pages, "Nope", &doc).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // Another board's space can't be reached through this one.
    let other = boards::create(&pool, maya.id, "Other").await.unwrap();
    let theirs = space_of(&pool, other, SpaceKind::Slides).await;
    assert!(actions::slides::create(&app, board, theirs, "Nope", &doc).await.is_err());
    let id = new_presentation(&pool, other, theirs, maya.id, "Theirs", &doc).await;
    let at = version(&pool, other, id).await;
    assert!(presentations::find(&pool, board, id).await.unwrap().is_none());
    assert_eq!(presentations::save(&pool, board, id, &at, &deck(), maya.id).await.unwrap(), None);
    assert!(actions::slides::rename(&app, board, id, "Mine now").await.is_err());
    assert_eq!(presentations::find(&pool, other, id).await.unwrap().unwrap().title, "Theirs");

    // A space in the trash takes its presentations along: they can't be
    // saved or added to until it's back.
    let space = space_of(&pool, board, SpaceKind::Slides).await;
    let id = new_presentation(&pool, board, space, maya.id, "Roadmap", &doc).await;
    let at = version(&pool, board, id).await;
    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    assert_eq!(presentations::save(&pool, board, id, &at, &deck(), maya.id).await.unwrap(), None);
    gone(actions::slides::create(&app, board, space, "More", &doc).await);
    assert!(spaces::restore(&pool, board, space).await.unwrap());
    let saved = presentations::save(&pool, board, id, &at, &deck(), maya.id).await.unwrap();
    assert!(matches!(saved, Some(Ok(Saved::Saved { .. }))), "{saved:?}");
}

#[sqlx::test]
async fn presentations_copy_rename_and_stay_put_in_the_trash(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Slides).await;
    let first = new_presentation(&pool, board, space, maya.id, "Roadmap", &deck()).await;
    let last = new_presentation(&pool, board, space, maya.id, "Last", &SlideDoc::default()).await;

    // The copy goes after the others: they list oldest first.
    let copy = actions::slides::duplicate(&app, board, first).await.unwrap();
    let listed = presentations::list(&pool, board, space).await.unwrap();
    assert_eq!(listed.iter().map(|d| d.id).collect::<Vec<_>>(), [first, last, copy]);
    assert_eq!(listed[2].title, "Copy of Roadmap");
    assert_eq!((listed[2].first.clone(), listed[2].theme), (listed[0].first.clone(), listed[0].theme));

    actions::slides::rename(&app, board, copy, "Roadmap v2").await.unwrap();
    assert_eq!(presentations::find(&pool, board, copy).await.unwrap().unwrap().title, "Roadmap v2");

    // In the trash: can't be saved over or renamed.
    let at = version(&pool, board, copy).await;
    actions::slides::trash(&app, board, copy).await.unwrap();
    assert_eq!(presentations::save(&pool, board, copy, &at, &SlideDoc::default(), maya.id).await.unwrap(), None);
    gone(actions::slides::rename(&app, board, copy, "Nope").await);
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
    let open = new_presentation(&pool, board, shared, maya.id, "Team", &deck()).await;
    let mine = new_presentation(&pool, board, private, maya.id, "Draft", &deck()).await;

    assert_eq!(spaces::sight(&pool, board, Holder::Presentation(open), jonah.id).await.unwrap(), Sight::Shared);
    assert_eq!(spaces::sight(&pool, board, Holder::Presentation(mine), maya.id).await.unwrap(), Sight::Own);
    assert_eq!(spaces::sight(&pool, board, Holder::Presentation(mine), jonah.id).await.unwrap(), Sight::Hidden);
    // Not on this board: nobody's, and so nothing to find either.
    let other = boards::create(&pool, maya.id, "Other").await.unwrap();
    assert_eq!(spaces::sight(&pool, other, Holder::Presentation(mine), jonah.id).await.unwrap(), Sight::Shared);
}
