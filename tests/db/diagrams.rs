//! `db::diagrams` and `actions::diagrams`: diagrams (space documents,
//! `db::space_docs`, written whole as the app writes them) in their
//! spaces, copies, the trash (with the shared `trash` tests), keeping each
//! board's diagrams to itself, shapes' links in `item_links`, and where
//! people's pointers are.

use backend::{
    actions::{self, ActionError, ActionResult, Actor},
    db::{boards, diagrams, items, space_docs, spaces},
};
use models::{
    diagram::{Cursor, DIAGRAM, DiagramDoc, DiagramFile, Edge, End, Shape, ShapeKind},
    item::{ItemKind, ItemRef},
    space::SpaceKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    ANYONE, space_of, statements,
    study::app_user,
    trash::{Kind, new_space, trash_contract},
    user,
};

/// A new diagram in `space` by `by`, drawn as `doc`, as the app makes one.
pub(crate) async fn new_diagram(
    pool: &PgPool,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    title: &str,
    doc: &DiagramDoc,
) -> Uuid {
    let (state, by) = app_user(pool, by).await;
    try_create(&Actor::app(&state, &by), board, space, title, doc).await.unwrap()
}

async fn try_create(actor: &Actor<'_>, board: Uuid, space: Uuid, title: &str, doc: &DiagramDoc) -> ActionResult<Uuid> {
    let file = DiagramFile { title: title.into(), doc: doc.clone() };
    actions::space_docs::create(actor, board, space, None, &DIAGRAM, serde_json::to_value(file).unwrap()).await
}

/// Diagram `id` as it is now.
async fn file(pool: &PgPool, board: Uuid, id: Uuid) -> Option<DiagramFile> {
    let read = space_docs::read(pool, board, id).await.unwrap()?;
    Some(serde_json::from_value(read.value).unwrap())
}

/// Writes diagram `id` whole, as the app sends what was drawn.
async fn write(actor: &Actor<'_>, board: Uuid, id: Uuid, title: &str, doc: &DiagramDoc) -> ActionResult<String> {
    let file = DiagramFile { title: title.into(), doc: doc.clone() };
    actions::space_docs::write(actor, board, id, None, serde_json::to_value(file).unwrap()).await
}

/// The diagrams in `space` out of the trash, in order.
async fn listed(pool: &PgPool, board: Uuid, space: Uuid) -> Vec<(Uuid, DiagramFile)> {
    let listed = space_docs::of_kind(pool, board, space, &DIAGRAM).await.unwrap();
    listed.into_iter().map(|doc| (doc.id, serde_json::from_value(doc.value).unwrap())).collect()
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
        let trashed = crate::trashed(pool, board, &DIAGRAM, viewer).await;
        trashed.into_iter().map(|d| (d.id, d.trashed_by.map(|by| by.id))).collect()
    }
    async fn listed(pool: &PgPool, board: Uuid, space: Uuid, _: Uuid) -> Vec<Uuid> {
        listed(pool, board, space).await.into_iter().map(|(id, _)| id).collect()
    }
    async fn opened(pool: &PgPool, board: Uuid, id: Uuid) -> Option<bool> {
        space_docs::read(pool, board, id).await.unwrap().map(|read| read.trashed_at.is_some())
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

#[sqlx::test]
async fn diagrams_are_written_whole_and_listed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;

    let id = new_diagram(&pool, board, space, maya.id, "Architecture", &DiagramDoc::default()).await;
    assert!(file(&pool, board, id).await.unwrap().doc.shapes.is_empty());

    // Moving a shape leaves its arrows' ends where the app drew them.
    let mut doc = drawing();
    write(&app, board, id, "Architecture", &doc).await.unwrap();
    doc.shapes[0].x += 50.0;
    write(&app, board, id, "Architecture", &doc).await.unwrap();
    let found = file(&pool, board, id).await.unwrap();
    assert_eq!((found.title.as_str(), &found.doc), ("Architecture", &doc));
    let read = space_docs::read(&pool, board, id).await.unwrap().unwrap();
    assert_eq!(read.updated_by.map(|by| by.id), Some(maya.id));

    // The list has it, drawing and all, and counts it on the space.
    let shown = listed(&pool, board, space).await;
    assert_eq!(shown.iter().map(|(id, file)| (*id, file.doc.shapes.len())).collect::<Vec<_>>(), [(id, 2)]);
    let counted = spaces::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(counted.iter().find(|s| s.id == space).unwrap().count, 1);
}

#[sqlx::test]
async fn a_list_is_a_few_queries_however_many_diagrams(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let first = new_diagram(&pool, board, space, maya.id, "Flow 0", &DiagramDoc::default()).await;
    // Drawn after it was made, so its listing takes edits in.
    write(&app, board, first, "Flow 0", &drawing()).await.unwrap();
    // The first look at a type looks it up; not the list's round trip.
    listed(&pool, board, space).await;

    let (one, few) = statements(space_docs::of_kind(&pool, board, space, &DIAGRAM)).await;
    for n in 1..12 {
        let id = new_diagram(&pool, board, space, maya.id, &format!("Flow {n}"), &DiagramDoc::default()).await;
        write(&app, board, id, &format!("Flow {n}"), &drawing()).await.unwrap();
    }
    let (twelve, many) = statements(space_docs::of_kind(&pool, board, space, &DIAGRAM)).await;

    assert_eq!(one.unwrap().len(), 1);
    let twelve = twelve.unwrap();
    assert_eq!(twelve.len(), 12);
    for doc in twelve {
        let file: DiagramFile = serde_json::from_value(doc.value).unwrap();
        assert_eq!(file.doc.shapes.len(), 2, "{} has its edits", file.title);
    }
    assert!(few > 0, "counted");
    assert_eq!(many, few, "the list's queries don't grow with the diagrams");
}

#[sqlx::test]
async fn diagrams_only_go_in_live_diagram_spaces(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    let doc = DiagramDoc::default();
    let result = try_create(&app, board, pages, "Nope", &doc).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // Another board's space can't be reached through this one.
    let other = boards::create(&pool, maya.id, "Other").await.unwrap();
    let theirs = space_of(&pool, other, SpaceKind::Diagram).await;
    assert!(try_create(&app, board, theirs, "Nope", &doc).await.is_err());
    let id = new_diagram(&pool, other, theirs, maya.id, "Theirs", &doc).await;
    assert!(file(&pool, board, id).await.is_none());
    gone(write(&app, board, id, "Mine now", &drawing()).await);
    assert_eq!(file(&pool, other, id).await.unwrap().title, "Theirs");

    // A space in the trash takes its diagrams along: they can't be written
    // or added to until it's back.
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let id = new_diagram(&pool, board, space, maya.id, "Flow", &doc).await;
    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    gone(write(&app, board, id, "Flow", &drawing()).await);
    gone(try_create(&app, board, space, "More", &doc).await);
    assert!(spaces::restore(&pool, board, space).await.unwrap());
    write(&app, board, id, "Flow", &drawing()).await.unwrap();
}

#[sqlx::test]
async fn diagrams_copy_and_stay_put_in_the_trash(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (state, as_maya) = app_user(&pool, maya.id).await;
    let app = Actor::app(&state, &as_maya);
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let first = new_diagram(&pool, board, space, maya.id, "Flow", &drawing()).await;
    let last = new_diagram(&pool, board, space, maya.id, "Last", &DiagramDoc::default()).await;

    // The copy goes after the others.
    let copy = actions::space_docs::duplicate(&app, board, first, None).await.unwrap();
    let shown = listed(&pool, board, space).await;
    assert_eq!(shown.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [first, last, copy]);
    assert_eq!(shown[2].1.title, "Copy of Flow");
    assert_eq!(shown[2].1.doc, shown[0].1.doc);

    // In the trash: can't be written over.
    actions::space_docs::trash(&app, board, copy).await.unwrap();
    gone(write(&app, board, copy, "Nope", &DiagramDoc::default()).await);
    let trashed = crate::trashed(&pool, board, &DIAGRAM, ANYONE).await;
    assert_eq!(trashed.iter().map(|d| (d.id, d.title.as_str())).collect::<Vec<_>>(), [(copy, "Copy of Flow")]);
    assert_eq!(listed(&pool, board, space).await.len(), 2);
}

#[sqlx::test]
async fn shapes_links_to_board_items_are_item_links(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let (state, as_fred) = app_user(&pool, fred.id).await;
    let app = Actor::app(&state, &as_fred);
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
    write(&app, board, map, "Map", &doc).await.unwrap();
    assert_eq!(items::links_from(&pool, map).await.unwrap(), [(detail, false)]);

    // Taken off: gone.
    let mut doc = file(&pool, board, map).await.unwrap().doc;
    doc.shapes[0].link = None;
    write(&app, board, map, "Map", &doc).await.unwrap();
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
