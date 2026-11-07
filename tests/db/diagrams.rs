//! `db::diagrams`: diagrams in their spaces, saving over a version (and
//! being turned away when someone saved first), copies, the trash (with
//! the shared `trash` tests), keeping each board's diagrams to itself,
//! shapes' links in `item_links`, and where people's pointers are.

use models::{
    diagram::{Cursor, DiagramDoc, Edge, End, Saved, Shape, ShapeKind},
    item::{ItemKind, ItemRef},
    space::SpaceKind,
};
use backend::db::{boards, diagrams, items, spaces};
use sqlx::{PgPool, types::Uuid};

use crate::{space_of, trash::{Kind, new_space, trash_contract}, user, ANYONE};

struct Diagrams;

impl Kind for Diagrams {
    type Key = Uuid;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Uuid, Uuid) {
        let space = new_space(pool, board, SpaceKind::Diagram, by, private).await;
        (diagrams::create(pool, board, space, by, "Flow", &drawing()).await.unwrap().unwrap(), space)
    }
    async fn trash(pool: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> bool {
        diagrams::trash(pool, board, id, by).await.unwrap()
    }
    async fn restore(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        diagrams::restore(pool, board, id).await.unwrap()
    }
    async fn delete(pool: &PgPool, board: Uuid, id: Uuid) -> bool {
        diagrams::delete(pool, board, id).await.unwrap()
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

#[sqlx::test]
async fn diagrams_save_over_the_version_they_started_from(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;

    let id = diagrams::create(&pool, board, space, maya.id, "Architecture", &DiagramDoc::default()).await.unwrap().unwrap();
    let found = diagrams::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((found.version, found.doc.shapes.len(), found.trashed_at), (0, 0, None));

    // Saved over 0: version 1, with what was drawn.
    let doc = drawing();
    let saved = diagrams::save(&pool, board, id, 0, &doc, maya.id).await.unwrap().unwrap();
    assert_eq!(saved, Saved::Saved { version: 1 });
    let found = diagrams::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((found.doc, found.version), (doc.clone(), 1));
    assert_eq!(found.updated_by.map(|by| by.id), Some(maya.id));
    assert_eq!(diagrams::version(&pool, board, id).await.unwrap(), Some(1));

    // Someone still on 0 is turned away, with what's there now, and
    // nothing changes.
    let stale = DiagramDoc::default();
    match diagrams::save(&pool, board, id, 0, &stale, jonah.id).await.unwrap().unwrap() {
        Saved::Behind { latest } => assert_eq!((latest.version, latest.doc), (1, doc.clone())),
        other => panic!("expected Behind, got {other:?}"),
    }
    assert_eq!(diagrams::find(&pool, board, id).await.unwrap().unwrap().doc, doc);

    // The list has it, drawing and all, and counts it on the space.
    let listed = diagrams::list(&pool, board, space).await.unwrap();
    assert_eq!(listed.iter().map(|d| (d.id, d.doc.shapes.len())).collect::<Vec<_>>(), [(id, 2)]);
    let counted = spaces::list(&pool, board, ANYONE).await.unwrap();
    assert_eq!(counted.iter().find(|s| s.id == space).unwrap().count, 1);
}

#[sqlx::test]
async fn diagrams_only_go_in_live_diagram_spaces(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    let doc = DiagramDoc::default();
    assert_eq!(diagrams::create(&pool, board, pages, maya.id, "Nope", &doc).await.unwrap(), None);

    // Another board's space can't be reached through this one.
    let other = boards::create(&pool, maya.id, "Other").await.unwrap();
    let theirs = space_of(&pool, other, SpaceKind::Diagram).await;
    assert_eq!(diagrams::create(&pool, board, theirs, maya.id, "Nope", &doc).await.unwrap(), None);
    let id = diagrams::create(&pool, other, theirs, maya.id, "Theirs", &doc).await.unwrap().unwrap();
    assert!(diagrams::find(&pool, board, id).await.unwrap().is_none());
    assert_eq!(diagrams::save(&pool, board, id, 0, &drawing(), maya.id).await.unwrap(), None);
    assert!(!diagrams::rename(&pool, board, id, "Mine now").await.unwrap());

    // A space in the trash takes its diagrams along: they can't be saved
    // or added to until it's back.
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let id = diagrams::create(&pool, board, space, maya.id, "Flow", &doc).await.unwrap().unwrap();
    assert!(spaces::trash(&pool, board, space, maya.id).await.unwrap());
    assert_eq!(diagrams::save(&pool, board, id, 0, &drawing(), maya.id).await.unwrap(), None);
    assert_eq!(diagrams::create(&pool, board, space, maya.id, "More", &doc).await.unwrap(), None);
    assert!(spaces::restore(&pool, board, space).await.unwrap());
    assert!(matches!(diagrams::save(&pool, board, id, 0, &drawing(), maya.id).await.unwrap(), Some(Saved::Saved { version: 1 })));
}

#[sqlx::test]
async fn diagrams_copy_rename_and_stay_put_in_the_trash(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let first = diagrams::create(&pool, board, space, maya.id, "Flow", &drawing()).await.unwrap().unwrap();
    let last = diagrams::create(&pool, board, space, maya.id, "Last", &DiagramDoc::default()).await.unwrap().unwrap();

    // The copy goes just after what it copies.
    let copy = diagrams::duplicate(&pool, board, first, maya.id).await.unwrap().unwrap();
    let listed = diagrams::list(&pool, board, space).await.unwrap();
    assert_eq!(listed.iter().map(|d| d.id).collect::<Vec<_>>(), [first, copy, last]);
    assert_eq!(listed[1].title, "Copy of Flow");
    assert_eq!(listed[1].doc, listed[0].doc);

    assert!(diagrams::rename(&pool, board, copy, "Flow v2").await.unwrap());

    // In the trash: can't be saved over or renamed.
    assert!(diagrams::trash(&pool, board, copy, maya.id).await.unwrap());
    assert_eq!(diagrams::save(&pool, board, copy, 0, &DiagramDoc::default(), maya.id).await.unwrap(), None);
    assert!(!diagrams::rename(&pool, board, copy, "Nope").await.unwrap());
    let trashed = diagrams::trashed(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trashed.iter().map(|d| (d.id, d.title.as_str())).collect::<Vec<_>>(), [(copy, "Flow v2")]);
    assert_eq!(diagrams::list(&pool, board, space).await.unwrap().len(), 2);
}

#[sqlx::test]
async fn shapes_links_to_board_items_are_item_links(pool: PgPool) {
    let fred = user(&pool, "fred").await;
    let board = boards::create(&pool, fred.id, "SandHouse").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let map = diagrams::create(&pool, board, space, fred.id, "Map", &drawing()).await.unwrap().unwrap();
    let detail = diagrams::create(&pool, board, space, fred.id, "Detail", &drawing()).await.unwrap().unwrap();
    let detail = ItemRef::new(ItemKind::Diagram, detail);

    // One shape links to the other diagram, one to the web: only the first
    // is a link between things on the board.
    let mut doc = drawing();
    doc.shapes[0].link = Some(detail.href());
    doc.shapes[1].link = Some("https://example.com".into());
    assert!(matches!(diagrams::save(&pool, board, map, 0, &doc, fred.id).await.unwrap(), Some(Saved::Saved { .. })));
    assert_eq!(items::links_from(&pool, map).await.unwrap(), [(detail, false)]);

    // Taken off: gone.
    doc.shapes[0].link = None;
    assert!(matches!(diagrams::save(&pool, board, map, 1, &doc, fred.id).await.unwrap(), Some(Saved::Saved { .. })));
    assert!(items::links_from(&pool, map).await.unwrap().is_empty());
}

#[sqlx::test]
async fn pointers_are_shown_to_everyone_else_until_they_leave(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Platform team").await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Diagram).await;
    let id = diagrams::create(&pool, board, space, maya.id, "Architecture", &drawing()).await.unwrap().unwrap();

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
