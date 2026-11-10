//! `db::diagrams` and `actions::diagrams`: diagrams (space documents,
//! `db::space_docs`) in their spaces, saving from a version (merged with
//! what others saved since), copies, the trash (with the shared `trash`
//! tests), keeping each board's diagrams to itself, shapes' links in
//! `item_links`, and where people's pointers are.

use std::collections::HashSet;

use backend::{
    actions::{self, ActionError, ActionResult, Actor},
    db::{boards, diagrams, items, space_docs, spaces},
};
use models::{
    diagram::{Cursor, DIAGRAM, DiagramDoc, Edge, End, Saved, Shape, ShapeKind},
    item::{ItemKind, ItemRef},
    space::SpaceKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    ANYONE, space_of,
    study::app_user,
    trash::{Kind, new_space, trash_contract},
    user,
};

/// A new diagram in `space` by `by`, drawn as `doc`, through the app.
pub(crate) async fn new_diagram(
    pool: &PgPool,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    title: &str,
    doc: &DiagramDoc,
) -> Uuid {
    let (state, by) = app_user(pool, by).await;
    actions::diagrams::create(&Actor::app(&state, &by), board, space, title, doc).await.unwrap()
}

/// The version diagram `id` is at now.
async fn version(pool: &PgPool, board: Uuid, id: Uuid) -> String {
    diagrams::version(pool, board, id).await.unwrap().expect("diagram exists")
}

/// An action refused for want of what it was for.
fn gone<T: std::fmt::Debug>(result: ActionResult<T>) {
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
}

struct Diagrams;

impl Kind for Diagrams {
    type Key = Uuid;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
        let space = new_space(pool, board, SpaceKind::Diagram, by, private).await;
        (new_diagram(pool, board, space, by, "Flow", &drawing()).await, space)
    }
    async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
        space_docs::trash(pool, board, id, &DIAGRAM, by).await.unwrap()
    }
    async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        space_docs::restore(pool, board, id, &DIAGRAM).await.unwrap()
    }
    async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        space_docs::delete(pool, board, id, &DIAGRAM).await.unwrap()
    }
    async fn trashed(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
        let trashed = diagrams::trashed(pool, board, viewer).await.unwrap();
        trashed.into_iter().map(|d| (d.id, d.trashed_by.map(|by| by.id))).collect()
    }
    async fn listed(pool: &PgPool, board: Uuid, space: Uuid, _: Uuid) -> Vec<Uuid> {
        diagrams::list(pool, board, space).await.unwrap().into_iter().map(|d| d.id).collect()
    }
    async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
        diagrams::find(pool, board, id).await.unwrap().map(|d| d.trashed_at.is_some())
    }
}

trash_contract!(Diagrams in a space);

/// Two boxes and an arrow between them.
fn drawing() -> DiagramDoc {
    let a = Shape { text: "Browser".into(), ..Shape::new(ShapeKind::Rect, 0.0, 0.0, 140.0, 70.0) };
    let b = Shape::new(ShapeKind::Cylinder, 300.0, 0.0, 90.0, 100.0);
    let edge = Edge::new(End::on(&a), End::on(&b));
    DiagramDoc { shapes: vec![a, b], edges: vec![edge] }
}

fn shape_ids(doc: &DiagramDoc) -> HashSet<Uuid> {
    doc.shapes.iter().map(|shape| shape.id).collect()
}

#[sqlx::test]
async fn diagrams_save_from_their_version_and_merge_with_others(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;

    let id = new_diagram(&pool, board, space, maya.id, "Architecture", &DiagramDoc::default()).await;
    let found = diagrams::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((found.doc.shapes.len(), found.trashed_at), (0, None));
    let start = found.version;

    // Saved from where it started: a new version, with what was drawn.
    let doc = drawing();
    let saved = diagrams::save(&pool, board, id, &start, &doc, maya.id).await.unwrap().unwrap().unwrap();
    let Saved::Saved { version: after_maya } = saved else { panic!("expected Saved, got {saved:?}") };
    assert_ne!(after_maya, start);
    let found = diagrams::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((&found.doc, &found.version), (&doc, &after_maya));
    assert_eq!(found.updated_by.map(|by| by.id), Some(maya.id));
    assert_eq!(diagrams::version(&pool, board, id).await.unwrap(), Some(after_maya.clone()));

    // Someone still on the first version adds a box: it's merged with
    // Maya's drawing, not refused, and both are kept.
    let cache = Shape { text: "Cache".into(), ..Shape::new(ShapeKind::Rect, 0.0, 200.0, 140.0, 70.0) };
    let stale = DiagramDoc { shapes: vec![cache.clone()], edges: Vec::new() };
    let saved = diagrams::save(&pool, board, id, &start, &stale, jonah.id).await.unwrap().unwrap().unwrap();
    let Saved::Merged { version, doc: merged } = saved else { panic!("expected Merged, got {saved:?}") };
    assert_ne!(version, after_maya);
    let both: HashSet<Uuid> = doc.shapes.iter().chain([&cache]).map(|shape| shape.id).collect();
    assert_eq!(shape_ids(&merged), both);
    assert_eq!(merged.edges, doc.edges);
    let found = diagrams::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((&found.doc, &found.version), (&merged, &version));
    assert_eq!(found.updated_by.map(|by| by.id), Some(jonah.id));

    // The list has it, drawing and all, and counts it on the space.
    let listed = diagrams::list(&pool, board, space).await.unwrap();
    assert_eq!(listed.iter().map(|d| (d.id, d.doc.shapes.len())).collect::<Vec<_>>(), [(id, 3)]);
    let counted = spaces::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(counted.iter().find(|s| s.id == space).unwrap().count, 1);
}

#[sqlx::test]
async fn diagrams_only_go_in_live_diagram_spaces(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    let doc = DiagramDoc::default();
    let result = actions::diagrams::create(&app, board, pages, "Nope", &doc).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // Another board's space can't be reached through this one.
    let other = boards::create(&pool, maya.id, "Other").await.unwrap();
    let theirs = space_of(&pool, other, SpaceKind::Diagram).await;
    assert!(actions::diagrams::create(&app, board, theirs, "Nope", &doc).await.is_err());
    let id = new_diagram(&pool, other, theirs, maya.id, "Theirs", &doc).await;
    let at = version(&pool, other, id).await;
    assert!(diagrams::find(&pool, board, id).await.unwrap().is_none());
    assert_eq!(diagrams::save(&pool, board, id, &at, &drawing(), maya.id).await.unwrap(), None);
    assert!(actions::diagrams::rename(&app, board, id, "Mine now").await.is_err());
    assert_eq!(diagrams::find(&pool, other, id).await.unwrap().unwrap().title, "Theirs");

    // A space in the trash takes its diagrams along: they can't be saved
    // or added to until it's back.
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let id = new_diagram(&pool, board, space, maya.id, "Flow", &doc).await;
    let at = version(&pool, board, id).await;
    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    assert_eq!(diagrams::save(&pool, board, id, &at, &drawing(), maya.id).await.unwrap(), None);
    gone(actions::diagrams::create(&app, board, space, "More", &doc).await);
    assert!(spaces::restore(&pool, board, space).await.unwrap());
    let saved = diagrams::save(&pool, board, id, &at, &drawing(), maya.id).await.unwrap();
    assert!(matches!(saved, Some(Ok(Saved::Saved { .. }))), "{saved:?}");
}

#[sqlx::test]
async fn diagrams_copy_rename_and_stay_put_in_the_trash(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let first = new_diagram(&pool, board, space, maya.id, "Flow", &drawing()).await;
    let last = new_diagram(&pool, board, space, maya.id, "Last", &DiagramDoc::default()).await;

    // The copy goes after the others: they list oldest first.
    let copy = actions::diagrams::duplicate(&app, board, first).await.unwrap();
    let listed = diagrams::list(&pool, board, space).await.unwrap();
    assert_eq!(listed.iter().map(|d| d.id).collect::<Vec<_>>(), [first, last, copy]);
    assert_eq!(listed[2].title, "Copy of Flow");
    assert_eq!(listed[2].doc, listed[0].doc);

    actions::diagrams::rename(&app, board, copy, "Flow v2").await.unwrap();
    assert_eq!(diagrams::find(&pool, board, copy).await.unwrap().unwrap().title, "Flow v2");

    // In the trash: can't be saved over or renamed.
    let at = version(&pool, board, copy).await;
    actions::diagrams::trash(&app, board, copy).await.unwrap();
    assert_eq!(diagrams::save(&pool, board, copy, &at, &DiagramDoc::default(), maya.id).await.unwrap(), None);
    gone(actions::diagrams::rename(&app, board, copy, "Nope").await);
    let trashed = diagrams::trashed(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trashed.iter().map(|d| (d.id, d.title.as_str())).collect::<Vec<_>>(), [(copy, "Flow v2")]);
    assert_eq!(diagrams::list(&pool, board, space).await.unwrap().len(), 2);
}

#[sqlx::test]
async fn shapes_links_to_board_items_are_item_links(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let map = new_diagram(&pool, board, space, fred.id, "Map", &drawing()).await;
    let detail = new_diagram(&pool, board, space, fred.id, "Detail", &drawing()).await;
    let detail = ItemRef::new(ItemKind::Diagram, detail);

    // One shape links to the other diagram, one to the web: only the first
    // is a link between things on the board.
    let mut doc = drawing();
    doc.shapes[0].link = Some(detail.href());
    doc.shapes[1].link = Some("https://example.com".into());
    let at = version(&pool, board, map).await;
    let saved = diagrams::save(&pool, board, map, &at, &doc, fred.id).await.unwrap();
    assert!(matches!(saved, Some(Ok(_))), "{saved:?}");
    assert_eq!(items::links_from(&pool, map).await.unwrap(), [(detail, false)]);

    // Taken off: gone.
    let mut doc = diagrams::find(&pool, board, map).await.unwrap().unwrap().doc;
    doc.shapes[0].link = None;
    let at = version(&pool, board, map).await;
    let saved = diagrams::save(&pool, board, map, &at, &doc, fred.id).await.unwrap();
    assert!(matches!(saved, Some(Ok(Saved::Saved { .. }))), "{saved:?}");
    assert!(items::links_from(&pool, map).await.unwrap().is_empty());
}

#[sqlx::test]
async fn pointers_are_shown_to_everyone_else_until_they_leave(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let id = new_diagram(&pool, board, space, maya.id, "Architecture", &drawing()).await;

    diagrams::point(&pool, id, maya.id, 10.0, 20.0).await.unwrap();
    diagrams::point(&pool, id, maya.id, 30.0, 40.0).await.unwrap();
    // Jonah sees where Maya's is now; Maya doesn't see her own.
    assert_eq!(diagrams::cursors(&pool, id, jonah.id).await.unwrap(), [Cursor { user: maya.id, x: 30.0, y: 40.0 }]);
    assert!(diagrams::cursors(&pool, id, maya.id).await.unwrap().is_empty());

    // One that hasn't moved for a while is gone.
    sqlx::query("UPDATE diagram_cursors SET at = now() - interval '5 minutes'").execute(&pool).await.unwrap();
    assert!(diagrams::cursors(&pool, id, jonah.id).await.unwrap().is_empty());

    diagrams::point(&pool, id, maya.id, 1.0, 2.0).await.unwrap();
    diagrams::unpoint(&pool, id, maya.id).await.unwrap();
    assert!(diagrams::cursors(&pool, id, jonah.id).await.unwrap().is_empty());
}

/// A save nobody else changed anything since comes back plain `Saved`, as
/// sent: moving a shape leaves its arrows' ends where the app last drew
/// them.
#[sqlx::test]
async fn a_save_with_nobody_else_drawing_is_kept_as_sent(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let id = new_diagram(&pool, board, space, maya.id, "Flow", &drawing()).await;
    let mut doc = diagrams::find(&pool, board, id).await.unwrap().unwrap().doc;
    doc.shapes[0].x += 50.0;
    let version = diagrams::version(&pool, board, id).await.unwrap().unwrap();
    let saved = diagrams::save(&pool, board, id, &version, &doc, maya.id).await.unwrap().unwrap().unwrap();
    assert!(matches!(saved, Saved::Saved { .. }), "{saved:?}");
    assert_eq!(diagrams::find(&pool, board, id).await.unwrap().unwrap().doc, doc);
}
