//! `db::presentations` and `actions::slides`: presentations (space
//! documents, `db::space_docs`, written whole as the app writes them) in
//! their spaces, copies, the trash (with the shared `trash` tests),
//! keeping each board's to itself, and private spaces' presentations
//! staying their owner's.

use backend::{
    actions::{self, ActionError, ActionResult, Actor},
    db::{
        boards, presentations, space_docs, spaces,
        spaces::{Holder, Sight},
    },
};
use models::{
    slides::{PRESENTATION, PresentationFile, Slide, SlideDoc, SlideLayout, SlideTheme},
    space::SpaceKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    ANYONE, space_of,
    study::app_user,
    trash::{Kind, new_space, trash_contract},
    user,
};

/// A new presentation in `space` by `by`, with `doc`, as the app makes one.
pub(crate) async fn new_presentation(
    pool: &PgPool,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    title: &str,
    doc: &SlideDoc,
) -> Uuid {
    let (state, by) = app_user(pool, by).await;
    try_create(&Actor::app(&state, &by), board, space, title, doc).await.unwrap()
}

async fn try_create(actor: &Actor<'_>, board: Uuid, space: Uuid, title: &str, doc: &SlideDoc) -> ActionResult<Uuid> {
    let file = PresentationFile { title: title.into(), doc: doc.clone() };
    actions::space_docs::create(actor, board, space, None, &PRESENTATION, serde_json::to_value(file).unwrap()).await
}

/// Presentation `id` as it is now.
async fn file(pool: &PgPool, board: Uuid, id: Uuid) -> Option<PresentationFile> {
    let read = space_docs::read(pool, board, id).await.unwrap()?;
    Some(serde_json::from_value(read.value).unwrap())
}

/// Writes presentation `id` whole, as the app sends what was made.
async fn write(actor: &Actor<'_>, board: Uuid, id: Uuid, title: &str, doc: &SlideDoc) -> ActionResult<String> {
    let file = PresentationFile { title: title.into(), doc: doc.clone() };
    actions::space_docs::write(actor, board, id, None, serde_json::to_value(file).unwrap()).await
}

/// The presentations in `space` out of the trash, in order.
async fn listed(pool: &PgPool, board: Uuid, space: Uuid) -> Vec<(Uuid, PresentationFile)> {
    let listed = space_docs::of_kind(pool, board, space, &PRESENTATION).await.unwrap();
    listed.into_iter().map(|doc| (doc.id, serde_json::from_value(doc.value).unwrap())).collect()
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
        listed(pool, board, space).await.into_iter().map(|(id, _)| id).collect()
    }
    async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
        space_docs::read(pool, board, id).await.unwrap().map(|read| read.trashed_at.is_some())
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
async fn presentations_are_written_whole_and_listed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Slides).await;

    let id = new_presentation(&pool, board, space, maya.id, "Pitch", &SlideDoc::default()).await;
    assert!(file(&pool, board, id).await.unwrap().doc.slides.is_empty());

    let doc = deck();
    write(&app, board, id, "Pitch", &doc).await.unwrap();
    let found = file(&pool, board, id).await.unwrap();
    assert_eq!((found.title.as_str(), &found.doc), ("Pitch", &doc));
    assert_eq!(found.doc.theme, SlideTheme::Night);
    let read = space_docs::read(&pool, board, id).await.unwrap().unwrap();
    assert_eq!(read.updated_by.map(|by| by.id), Some(maya.id));

    // The list has it, and counts it on the space.
    let shown = listed(&pool, board, space).await;
    assert_eq!(shown.iter().map(|(id, file)| (*id, file.doc.slides.len())).collect::<Vec<_>>(), [(id, 2)]);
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
    let result = try_create(&app, board, pages, "Nope", &doc).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // Another board's space can't be reached through this one.
    let other = boards::create(&pool, maya.id, "Other").await.unwrap();
    let theirs = space_of(&pool, other, SpaceKind::Slides).await;
    assert!(try_create(&app, board, theirs, "Nope", &doc).await.is_err());
    let id = new_presentation(&pool, other, theirs, maya.id, "Theirs", &doc).await;
    assert!(file(&pool, board, id).await.is_none());
    gone(write(&app, board, id, "Mine now", &deck()).await);
    assert_eq!(file(&pool, other, id).await.unwrap().title, "Theirs");

    // A space in the trash takes its presentations along: they can't be
    // written or added to until it's back.
    let space = space_of(&pool, board, SpaceKind::Slides).await;
    let id = new_presentation(&pool, board, space, maya.id, "Roadmap", &doc).await;
    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    gone(write(&app, board, id, "Roadmap", &deck()).await);
    gone(try_create(&app, board, space, "More", &doc).await);
    assert!(spaces::restore(&pool, board, space).await.unwrap());
    write(&app, board, id, "Roadmap", &deck()).await.unwrap();
}

#[sqlx::test]
async fn presentations_copy_and_stay_put_in_the_trash(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Slides).await;
    let first = new_presentation(&pool, board, space, maya.id, "Roadmap", &deck()).await;
    let last = new_presentation(&pool, board, space, maya.id, "Last", &SlideDoc::default()).await;

    // The copy goes after the others.
    let copy = actions::slides::duplicate(&app, board, first).await.unwrap();
    let shown = listed(&pool, board, space).await;
    assert_eq!(shown.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [first, last, copy]);
    assert_eq!(shown[2].1.title, "Copy of Roadmap");
    assert_eq!(shown[2].1.doc, shown[0].1.doc);

    // In the trash: can't be written over.
    actions::slides::trash(&app, board, copy).await.unwrap();
    gone(write(&app, board, copy, "Nope", &SlideDoc::default()).await);
    let trashed = presentations::trashed(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trashed.iter().map(|d| (d.id, d.title.as_str())).collect::<Vec<_>>(), [(copy, "Copy of Roadmap")]);
    assert_eq!(listed(&pool, board, space).await.len(), 2);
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
