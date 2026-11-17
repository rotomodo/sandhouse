//! `db::subitems` and `db::cycles`: a work item's checklists and their
//! sub-items (adding, ticking, reordering, moving between checklists and
//! to another item, becoming an item of its own), kept in the item's
//! document, and a todo board's cycles, each kept to its own board.

use backend::db::{
    boards,
    cycles::{self, Added},
    space_docs::{self, Changed},
    subitems::{self, Outcome},
    work_items,
};
use chrono::NaiveDate;
use models::{
    space::SpaceKind,
    work_item::{Checklist, CycleInput, SubItem, SubItemChange, WorkItemChange, WorkItemInput, WorkItemState},
};
use sqlx::{PgPool, types::Uuid};

use crate::{todo, trash::new_space, user};

async fn item(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, title: &str) -> i32 {
    let input = WorkItemInput::new(title.into(), WorkItemState::Todo);
    work_items::create(pool, board, space, by, &input).await.unwrap().unwrap()
}

async fn add(pool: &PgPool, board: Uuid, number: i32, by: Uuid, title: &str) -> SubItem {
    match subitems::add(pool, board, number, None, by, title).await.unwrap() {
        Outcome::Done(subitem) => subitem,
        other => panic!("{other:?}"),
    }
}

async fn titles(pool: &PgPool, board: Uuid, number: i32) -> Vec<String> {
    subitems::list(pool, board, number).await.unwrap().into_iter().map(|subitem| subitem.title).collect()
}

#[sqlx::test]
async fn subitems_go_in_order_tick_off_and_count(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let number = item(&pool, board, space, maya.id, "Title screen").await;

    let sketch = add(&pool, board, number, maya.id, "Sketch it").await;
    let pixels = add(&pool, board, number, maya.id, "Pixel it").await;
    let music = add(&pool, board, number, maya.id, "Music").await;
    assert_eq!(titles(&pool, board, number).await, ["Sketch it", "Pixel it", "Music"]);

    assert_eq!(
        subitems::change(&pool, board, number, sketch.id, &SubItemChange::Done(true), maya.id).await.unwrap(),
        Outcome::Done(())
    );
    assert_eq!(
        subitems::change(&pool, board, number, pixels.id, &SubItemChange::Title("Pixel art".into()), maya.id)
            .await
            .unwrap(),
        Outcome::Done(())
    );
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!((item.subitems.done, item.subitems.total), (1, 3));
    let listed = work_items::list(&pool, board, space).await.unwrap();
    assert_eq!((listed[0].subitems.done, listed[0].subitems.total), (1, 3));

    // Music to the top, then sketching last.
    assert_eq!(
        subitems::place(&pool, board, number, music.id, None, Some(sketch.id), maya.id).await.unwrap(),
        Outcome::Done(())
    );
    assert_eq!(subitems::place(&pool, board, number, sketch.id, None, None, maya.id).await.unwrap(), Outcome::Done(()));
    assert_eq!(titles(&pool, board, number).await, ["Music", "Pixel art", "Sketch it"]);

    assert_eq!(subitems::delete(&pool, board, number, music.id, maya.id).await.unwrap(), Outcome::Done(()));
    assert_eq!(subitems::delete(&pool, board, number, music.id, maya.id).await.unwrap(), Outcome::Gone);
    assert_eq!(titles(&pool, board, number).await, ["Pixel art", "Sketch it"]);
}

#[sqlx::test]
async fn many_subitems_go_in_together_or_not_at_all(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let number = item(&pool, board, space, maya.id, "Title screen").await;
    let strings = |list: &[&str]| list.iter().map(|title| title.to_string()).collect::<Vec<_>>();

    // Into its last checklist, made if it has none.
    let added = subitems::add_many(&pool, board, number, None, maya.id, &strings(&["Sketch", "Ink"])).await.unwrap();
    let Outcome::Done(added) = added else { panic!("not added") };
    assert_eq!(added.iter().map(|sub| sub.title.as_str()).collect::<Vec<_>>(), ["Sketch", "Ink"]);

    // Into the one by that title, whatever its case; made, last, if there's none.
    let art = strings(&["Colour"]);
    assert!(matches!(subitems::add_many(&pool, board, number, Some("art"), maya.id, &art).await, Ok(Outcome::Done(_))));
    let more = strings(&["Shade"]);
    assert!(matches!(
        subitems::add_many(&pool, board, number, Some("ART"), maya.id, &more).await,
        Ok(Outcome::Done(_))
    ));
    let lists = subitems::checklists(&pool, board, number).await.unwrap();
    let shape: Vec<(&str, Vec<&str>)> = lists
        .iter()
        .map(|list| (list.title.as_str(), list.items.iter().map(|sub| sub.title.as_str()).collect()))
        .collect();
    assert_eq!(shape, [(Checklist::DEFAULT_TITLE, vec!["Sketch", "Ink"]), ("art", vec!["Colour", "Shade"])]);

    // One too many: none go in.
    let many = vec!["More".to_string(); SubItem::MAX_PER_ITEM - 3];
    assert_eq!(subitems::add_many(&pool, board, number, None, maya.id, &many).await.unwrap(), Outcome::Full);
    assert_eq!(titles(&pool, board, number).await.len(), 4);

    // Not while it's in the trash.
    assert!(work_items::trash(&pool, board, number, maya.id).await.unwrap());
    assert_eq!(subitems::add_many(&pool, board, number, None, maya.id, &art).await.unwrap(), Outcome::Gone);
}

#[sqlx::test]
async fn subitems_move_between_items_on_the_same_board_only(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let from = item(&pool, board, space, maya.id, "Title screen").await;
    let to = item(&pool, board, space, maya.id, "Level 1").await;
    let existing = add(&pool, board, to, maya.id, "Layout").await;
    let moving = add(&pool, board, from, maya.id, "Enemies").await;
    assert_eq!(
        subitems::change(&pool, board, from, moving.id, &SubItemChange::Done(true), maya.id).await.unwrap(),
        Outcome::Done(())
    );

    // To another todo board on the same board too.
    let other_space = new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    let elsewhere = item(&pool, board, other_space, maya.id, "Art").await;

    assert_eq!(subitems::move_to(&pool, board, from, moving.id, to, maya.id).await.unwrap(), Outcome::Done(()));
    assert!(titles(&pool, board, from).await.is_empty());
    let there = subitems::list(&pool, board, to).await.unwrap();
    assert_eq!(there.iter().map(|subitem| subitem.id).collect::<Vec<_>>(), [existing.id, moving.id]);
    assert!(there[1].done, "it keeps its tick");
    assert_eq!(subitems::move_to(&pool, board, to, moving.id, elsewhere, maya.id).await.unwrap(), Outcome::Done(()));
    assert_eq!(titles(&pool, board, elsewhere).await, ["Enemies"]);

    // Not from an item it isn't on, nor through another board.
    assert_eq!(subitems::move_to(&pool, board, from, existing.id, elsewhere, maya.id).await.unwrap(), Outcome::Gone);
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let theirs = item(&pool, zine, todo(&pool, zine).await, maya.id, "Cover").await;
    assert_eq!(subitems::move_to(&pool, zine, elsewhere, moving.id, theirs, maya.id).await.unwrap(), Outcome::Gone);
    assert!(subitems::list(&pool, zine, elsewhere).await.unwrap().is_empty());
    assert_eq!(
        subitems::change(&pool, zine, elsewhere, moving.id, &SubItemChange::Done(false), maya.id).await.unwrap(),
        Outcome::Gone
    );
}

#[sqlx::test]
async fn an_item_holds_so_many_and_none_while_trashed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let full = item(&pool, board, space, maya.id, "Big one").await;
    let other = item(&pool, board, space, maya.id, "Small one").await;
    for n in 0..SubItem::MAX_PER_ITEM {
        add(&pool, board, full, maya.id, &format!("Step {n}")).await;
    }
    assert_eq!(subitems::add(&pool, board, full, None, maya.id, "One more").await.unwrap(), Outcome::Full);
    let extra = add(&pool, board, other, maya.id, "Extra").await;
    assert_eq!(subitems::move_to(&pool, board, other, extra.id, full, maya.id).await.unwrap(), Outcome::Full);

    // In the trash: still listed, but can't be changed.
    assert!(work_items::trash(&pool, board, other, maya.id).await.unwrap());
    assert_eq!(titles(&pool, board, other).await, ["Extra"]);
    assert_eq!(subitems::add(&pool, board, other, None, maya.id, "Nope").await.unwrap(), Outcome::Gone);
    assert_eq!(
        subitems::change(&pool, board, other, extra.id, &SubItemChange::Done(true), maya.id).await.unwrap(),
        Outcome::Gone
    );
    assert_eq!(subitems::delete(&pool, board, other, extra.id, maya.id).await.unwrap(), Outcome::Gone);

    // Deleted for good, they go with it.
    assert!(work_items::delete(&pool, board, other).await.unwrap());
    assert!(titles(&pool, board, other).await.is_empty());
}

#[sqlx::test]
async fn a_subitem_becomes_an_item_in_the_same_cycle(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let number = item(&pool, board, space, maya.id, "Title screen").await;
    let sprint = cycle(&pool, board, space, maya.id, "Sprint 1").await;
    assert_eq!(
        work_items::change(&pool, board, number, &WorkItemChange::Cycle(Some(sprint)), maya.id).await.unwrap(),
        Changed::Done(())
    );
    let ticked = add(&pool, board, number, maya.id, "Logo").await;
    assert_eq!(
        subitems::change(&pool, board, number, ticked.id, &SubItemChange::Done(true), maya.id).await.unwrap(),
        Outcome::Done(())
    );

    let Outcome::Done(made) = subitems::promote(&pool, board, number, ticked.id, maya.id).await.unwrap() else {
        panic!("not made");
    };
    let made = work_items::find(&pool, board, made).await.unwrap().unwrap();
    assert_eq!(
        (made.title.as_str(), made.state, made.cycle_id, made.space_id),
        ("Logo", WorkItemState::Done, Some(sprint), space)
    );
    assert!(titles(&pool, board, number).await.is_empty());
    assert_eq!(subitems::promote(&pool, board, number, ticked.id, maya.id).await.unwrap(), Outcome::Gone);
}

#[sqlx::test]
async fn a_promoted_subitem_tells_the_other_members_as_it_is_made(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = crate::actions::board_with(&pool, maya.id, &[priya.id]).await;
    let space = todo(&pool, board).await;
    let number = item(&pool, board, space, maya.id, "Title screen").await;
    let logo = add(&pool, board, number, maya.id, "Logo").await;

    let Outcome::Done(made) = subitems::promote(&pool, board, number, logo.id, maya.id).await.unwrap() else {
        panic!("not made");
    };
    let theirs = backend::db::inbox::notices(&pool, priya.id, 10).await.unwrap();
    assert_eq!(theirs.len(), 1);
    assert_eq!(theirs[0].work_item, Some((made, "Logo".into())));
    assert!(backend::db::inbox::notices(&pool, maya.id, 10).await.unwrap().is_empty(), "not the one who made it");
}

async fn cycle(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, name: &str) -> Uuid {
    let input = CycleInput { name: name.into(), starts_on: day(2), ends_on: day(15) };
    match cycles::create(pool, board, space, by, &input).await.unwrap() {
        Added::Added(id) => id,
        other => panic!("{other:?}"),
    }
}

fn day(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, day).unwrap()
}

#[sqlx::test]
async fn cycles_count_their_items_and_stay_on_their_todo_board(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let sprint = cycle(&pool, board, space, maya.id, "Sprint 1").await;
    let a = item(&pool, board, space, maya.id, "Title screen").await;
    let b = item(&pool, board, space, maya.id, "Level 1").await;
    item(&pool, board, space, maya.id, "Unplanned").await;
    for number in [a, b] {
        assert_eq!(
            work_items::change(&pool, board, number, &WorkItemChange::Cycle(Some(sprint)), maya.id).await.unwrap(),
            Changed::Done(())
        );
    }
    assert!(work_items::set_state(&pool, board, a, WorkItemState::Done).await.unwrap());
    let listed = cycles::list(&pool, board, space).await.unwrap();
    assert_eq!((listed[0].name.as_str(), listed[0].items, listed[0].closed), ("Sprint 1", 2, 1));
    assert_eq!(cycles::space_of(&pool, board, sprint).await.unwrap(), Some(space));

    // An item can't go in another todo board's cycle, nor one on another
    // board.
    let other_space = new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    let theirs = cycle(&pool, board, other_space, maya.id, "Art sprint").await;
    assert_eq!(
        work_items::change(&pool, board, b, &WorkItemChange::Cycle(Some(theirs)), maya.id).await.unwrap(),
        Changed::Gone
    );
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert_eq!(cycles::space_of(&pool, zine, sprint).await.unwrap(), None);
    assert!(!cycles::delete(&pool, zine, sprint).await.unwrap());
    // Nor are cycles made on a space that isn't a todo board.
    let notes = new_space(&pool, board, SpaceKind::Pages, maya.id, false).await;
    let input = CycleInput { name: "Notes".into(), starts_on: day(2), ends_on: day(3) };
    assert_eq!(cycles::create(&pool, board, notes, maya.id, &input).await.unwrap(), Added::NoSpace);

    let renamed = CycleInput { name: "Sprint one".into(), starts_on: day(3), ends_on: day(16) };
    assert!(cycles::update(&pool, board, sprint, &renamed).await.unwrap());
    assert_eq!(cycles::list(&pool, board, space).await.unwrap()[0].ends_on, day(16));

    // Deleting it leaves its items, out of any cycle.
    assert!(cycles::delete(&pool, board, sprint).await.unwrap());
    assert!(cycles::list(&pool, board, space).await.unwrap().is_empty());
    assert_eq!(work_items::find(&pool, board, a).await.unwrap().unwrap().cycle_id, None);
}

async fn checklist(pool: &PgPool, board: Uuid, number: i32, by: Uuid, title: &str) -> Uuid {
    match subitems::add_checklist(pool, board, number, by, title).await.unwrap() {
        Outcome::Done(list) => list.id,
        other => panic!("{other:?}"),
    }
}

async fn add_to(pool: &PgPool, board: Uuid, number: i32, list: Uuid, by: Uuid, title: &str) -> SubItem {
    match subitems::add(pool, board, number, Some(list), by, title).await.unwrap() {
        Outcome::Done(subitem) => subitem,
        other => panic!("{other:?}"),
    }
}

/// Each checklist's title and its sub-items' titles, in order.
async fn lists(pool: &PgPool, board: Uuid, number: i32) -> Vec<(String, Vec<String>)> {
    subitems::checklists(pool, board, number)
        .await
        .unwrap()
        .into_iter()
        .map(|list| (list.title, list.items.into_iter().map(|item| item.title).collect()))
        .collect()
}

fn named(title: &str, items: &[&str]) -> (String, Vec<String>) {
    (title.into(), items.iter().map(|item| item.to_string()).collect())
}

#[sqlx::test]
async fn subitems_go_in_the_checklist_named_or_the_last_one(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let number = item(&pool, board, space, maya.id, "Title screen").await;

    // None yet: one called "Checklist" is made for it.
    add(&pool, board, number, maya.id, "Sketch it").await;
    assert_eq!(lists(&pool, board, number).await, [named(Checklist::DEFAULT_TITLE, &["Sketch it"])]);

    let qa = checklist(&pool, board, number, maya.id, "QA").await;
    // Without one named, into the last.
    add(&pool, board, number, maya.id, "Play it").await;
    let first = subitems::checklists(&pool, board, number).await.unwrap()[0].id;
    add_to(&pool, board, number, first, maya.id, "Ink it").await;
    assert_eq!(
        lists(&pool, board, number).await,
        [named("Checklist", &["Sketch it", "Ink it"]), named("QA", &["Play it"])]
    );
    // The flat list is every checklist's, in order.
    let flat: Vec<String> = subitems::list(&pool, board, number).await.unwrap().into_iter().map(|s| s.title).collect();
    assert_eq!(flat, ["Sketch it", "Ink it", "Play it"]);

    // Not into another item's checklist.
    let other = item(&pool, board, space, maya.id, "Level 1").await;
    assert_eq!(subitems::add(&pool, board, other, Some(qa), maya.id, "Nope").await.unwrap(), Outcome::Gone);
}

#[sqlx::test]
async fn subitems_move_between_checklists_and_go_with_theirs(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let number = item(&pool, board, space, maya.id, "Title screen").await;
    let art = checklist(&pool, board, number, maya.id, "Art").await;
    let qa = checklist(&pool, board, number, maya.id, "QA").await;
    let sketch = add_to(&pool, board, number, art, maya.id, "Sketch").await;
    let ink = add_to(&pool, board, number, art, maya.id, "Ink").await;
    let play = add_to(&pool, board, number, qa, maya.id, "Play").await;

    // Ink to QA, before Play; Sketch to the end of QA.
    assert_eq!(
        subitems::place(&pool, board, number, ink.id, Some(qa), Some(play.id), maya.id).await.unwrap(),
        Outcome::Done(())
    );
    assert_eq!(
        subitems::place(&pool, board, number, sketch.id, Some(qa), None, maya.id).await.unwrap(),
        Outcome::Done(())
    );
    assert_eq!(lists(&pool, board, number).await, [named("Art", &[]), named("QA", &["Ink", "Play", "Sketch"])]);
    // Not into another item's checklist.
    let other = item(&pool, board, space, maya.id, "Level 1").await;
    let theirs = checklist(&pool, board, other, maya.id, "Theirs").await;
    assert_eq!(
        subitems::place(&pool, board, number, ink.id, Some(theirs), None, maya.id).await.unwrap(),
        Outcome::Gone
    );

    // Moved to another item: into its last checklist.
    assert_eq!(subitems::move_to(&pool, board, number, play.id, other, maya.id).await.unwrap(), Outcome::Done(()));
    assert_eq!(lists(&pool, board, other).await, [named("Theirs", &["Play"])]);
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!(item.subitems.total, 2);
}

#[sqlx::test]
async fn an_item_holds_so_many_checklists_and_none_while_trashed(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let number = item(&pool, board, space, maya.id, "Title screen").await;
    for n in 0..Checklist::MAX_PER_ITEM {
        checklist(&pool, board, number, maya.id, &format!("List {n}")).await;
    }
    assert_eq!(subitems::add_checklist(&pool, board, number, maya.id, "One more").await.unwrap(), Outcome::Full);

    let other = item(&pool, board, space, maya.id, "Level 1").await;
    checklist(&pool, board, other, maya.id, "Steps").await;
    assert!(work_items::trash(&pool, board, other, maya.id).await.unwrap());
    assert_eq!(subitems::add_checklist(&pool, board, other, maya.id, "Nope").await.unwrap(), Outcome::Gone);
    assert_eq!(lists(&pool, board, other).await, [named("Steps", &[])]);
}

/// A move or a promotion changes both items, or neither.
#[sqlx::test]
async fn moving_and_promoting_change_both_or_neither(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let from = item(&pool, board, space, maya.id, "Title screen").await;
    let full = item(&pool, board, space, maya.id, "Big one").await;
    for n in 0..SubItem::MAX_PER_ITEM {
        add(&pool, board, full, maya.id, &format!("Step {n}")).await;
    }
    let logo = add(&pool, board, from, maya.id, "Logo").await;

    // Refused: it stays where it was.
    assert_eq!(subitems::move_to(&pool, board, from, logo.id, full, maya.id).await.unwrap(), Outcome::Full);
    assert_eq!(titles(&pool, board, from).await, ["Logo"]);
    let trashed = item(&pool, board, space, maya.id, "Trashed").await;
    assert!(work_items::trash(&pool, board, trashed, maya.id).await.unwrap());
    assert_eq!(subitems::move_to(&pool, board, from, logo.id, trashed, maya.id).await.unwrap(), Outcome::Gone);
    assert_eq!(titles(&pool, board, from).await, ["Logo"]);
    assert!(titles(&pool, board, trashed).await.is_empty());

    // Moves the other way round at once both go through, neither waiting
    // on the other for good.
    let to = item(&pool, board, space, maya.id, "Level 1").await;
    let enemies = add(&pool, board, to, maya.id, "Enemies").await;
    let (there, back) = tokio::join!(
        subitems::move_to(&pool, board, from, logo.id, to, maya.id),
        subitems::move_to(&pool, board, to, enemies.id, from, maya.id),
    );
    assert_eq!((there.unwrap(), back.unwrap()), (Outcome::Done(()), Outcome::Done(())));
    assert_eq!(titles(&pool, board, from).await, ["Enemies"]);
    assert_eq!(titles(&pool, board, to).await, ["Logo"]);

    // Promoted twice at once: one new item, and the sub-item gone.
    let before = work_items::list(&pool, board, space).await.unwrap().len();
    let (a, b) = tokio::join!(
        subitems::promote(&pool, board, to, logo.id, maya.id),
        subitems::promote(&pool, board, to, logo.id, maya.id),
    );
    let made: Vec<i32> = [a.unwrap(), b.unwrap()]
        .into_iter()
        .filter_map(|outcome| match outcome {
            Outcome::Done(number) => Some(number),
            _ => None,
        })
        .collect();
    assert_eq!(made.len(), 1, "only once");
    assert_eq!(work_items::list(&pool, board, space).await.unwrap().len(), before + 1);
    assert!(titles(&pool, board, to).await.is_empty());
    // The new item has its document, which takes changes.
    let made = work_items::find(&pool, board, made[0]).await.unwrap().unwrap();
    let body = space_docs::read(&pool, board, made.id).await.unwrap().expect("its document");
    assert_eq!((body.kind.name(), body.value["title"].as_str()), ("work-item", Some("Logo")));
    add(&pool, board, made.number, maya.id, "Redraw").await;
    assert_eq!(work_items::find(&pool, board, made.number).await.unwrap().unwrap().subitems.total, 1);
}

/// A work item's title, description and checklists are its document; the
/// row keeps a copy of the title and description, written with it.
#[sqlx::test]
async fn an_items_body_is_its_document(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let mut input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
    input.description = "Pixel art".into();
    let number = work_items::create(&pool, board, space, maya.id, &input).await.unwrap().unwrap();
    let sketch = add(&pool, board, number, maya.id, "Sketch").await;
    let id = work_items::id_of(&pool, board, number).await.unwrap().unwrap();

    let read = space_docs::read(&pool, board, id).await.unwrap().unwrap();
    assert_eq!(read.space, space);
    assert_eq!(read.value["description"], "Pixel art");
    assert_eq!(read.value["checklists"][0]["items"][0]["id"], sketch.id.to_string());

    // Renamed: the document, then the row's copy.
    let renamed = WorkItemChange::Title("Draw the title screen".into());
    assert_eq!(work_items::change(&pool, board, number, &renamed, maya.id).await.unwrap(), Changed::Done(()));
    let read = space_docs::read(&pool, board, id).await.unwrap().unwrap();
    assert_eq!(read.value["title"], "Draw the title screen");
    assert_eq!(work_items::find(&pool, board, number).await.unwrap().unwrap().title, "Draw the title screen");

    // Trashed, back and deleted with it.
    assert!(work_items::trash(&pool, board, number, maya.id).await.unwrap());
    let read = space_docs::read(&pool, board, id).await.unwrap().unwrap();
    assert!(!read.live && read.trashed_at.is_some());
    assert!(work_items::restore(&pool, board, number).await.unwrap());
    assert!(space_docs::read(&pool, board, id).await.unwrap().unwrap().live);
    assert!(work_items::trash(&pool, board, number, maya.id).await.unwrap());
    assert!(work_items::delete(&pool, board, number).await.unwrap());
    assert!(space_docs::read(&pool, board, id).await.unwrap().is_none());
}
