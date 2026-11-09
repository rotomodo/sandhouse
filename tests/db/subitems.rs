//! `db::subitems` and `db::cycles`: a work item's checklists and their
//! sub-items (adding, ticking, reordering, moving between checklists and
//! to another item, becoming an item of its own) and a todo board's cycles, each kept to its own board.

use backend::db::{
    boards,
    cycles::{self, Added},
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

    assert!(subitems::change(&pool, board, number, sketch.id, &SubItemChange::Done(true)).await.unwrap());
    assert!(
        subitems::change(&pool, board, number, pixels.id, &SubItemChange::Title("Pixel art".into())).await.unwrap()
    );
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!((item.subitems.done, item.subitems.total), (1, 3));
    let listed = work_items::list(&pool, board, space).await.unwrap();
    assert_eq!((listed[0].subitems.done, listed[0].subitems.total), (1, 3));

    // Music to the top, then sketching last.
    assert!(subitems::place(&pool, board, number, music.id, None, Some(sketch.id)).await.unwrap());
    assert!(subitems::place(&pool, board, number, sketch.id, None, None).await.unwrap());
    assert_eq!(titles(&pool, board, number).await, ["Music", "Pixel art", "Sketch it"]);

    assert!(subitems::delete(&pool, board, number, music.id).await.unwrap());
    assert!(!subitems::delete(&pool, board, number, music.id).await.unwrap());
    assert_eq!(titles(&pool, board, number).await, ["Pixel art", "Sketch it"]);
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
    assert!(subitems::change(&pool, board, from, moving.id, &SubItemChange::Done(true)).await.unwrap());

    // To another todo board on the same board too.
    let other_space = new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    let elsewhere = item(&pool, board, other_space, maya.id, "Art").await;

    assert_eq!(subitems::move_to(&pool, board, from, moving.id, to).await.unwrap(), Outcome::Done(()));
    assert!(titles(&pool, board, from).await.is_empty());
    let there = subitems::list(&pool, board, to).await.unwrap();
    assert_eq!(there.iter().map(|subitem| subitem.id).collect::<Vec<_>>(), [existing.id, moving.id]);
    assert!(there[1].done, "it keeps its tick");
    assert_eq!(subitems::move_to(&pool, board, to, moving.id, elsewhere).await.unwrap(), Outcome::Done(()));
    assert_eq!(titles(&pool, board, elsewhere).await, ["Enemies"]);

    // Not from an item it isn't on, nor through another board.
    assert_eq!(subitems::move_to(&pool, board, from, existing.id, elsewhere).await.unwrap(), Outcome::Gone);
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let theirs = item(&pool, zine, todo(&pool, zine).await, maya.id, "Cover").await;
    assert_eq!(subitems::move_to(&pool, zine, elsewhere, moving.id, theirs).await.unwrap(), Outcome::Gone);
    assert!(subitems::list(&pool, zine, elsewhere).await.unwrap().is_empty());
    assert!(!subitems::change(&pool, zine, elsewhere, moving.id, &SubItemChange::Done(false)).await.unwrap());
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
    assert_eq!(subitems::move_to(&pool, board, other, extra.id, full).await.unwrap(), Outcome::Full);

    // In the trash: still listed, but can't be changed.
    assert!(work_items::trash(&pool, board, other, maya.id).await.unwrap());
    assert_eq!(titles(&pool, board, other).await, ["Extra"]);
    assert_eq!(subitems::add(&pool, board, other, None, maya.id, "Nope").await.unwrap(), Outcome::Gone);
    assert!(!subitems::change(&pool, board, other, extra.id, &SubItemChange::Done(true)).await.unwrap());
    assert!(!subitems::delete(&pool, board, other, extra.id).await.unwrap());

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
    assert!(work_items::change(&pool, board, number, &WorkItemChange::Cycle(Some(sprint))).await.unwrap());
    let ticked = add(&pool, board, number, maya.id, "Logo").await;
    assert!(subitems::change(&pool, board, number, ticked.id, &SubItemChange::Done(true)).await.unwrap());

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
        assert!(work_items::change(&pool, board, number, &WorkItemChange::Cycle(Some(sprint))).await.unwrap());
    }
    assert!(work_items::set_state(&pool, board, a, WorkItemState::Done).await.unwrap());
    let listed = cycles::list(&pool, board, space).await.unwrap();
    assert_eq!((listed[0].name.as_str(), listed[0].items, listed[0].closed), ("Sprint 1", 2, 1));
    assert_eq!(cycles::space_of(&pool, board, sprint).await.unwrap(), Some(space));

    // An item can't go in another todo board's cycle, nor one on another
    // board.
    let other_space = new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    let theirs = cycle(&pool, board, other_space, maya.id, "Art sprint").await;
    assert!(!work_items::change(&pool, board, b, &WorkItemChange::Cycle(Some(theirs))).await.unwrap());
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

    assert!(subitems::rename_checklist(&pool, board, number, qa, "Testing").await.unwrap());
    assert!(!subitems::rename_checklist(&pool, board, other, qa, "Nope").await.unwrap());
    assert_eq!(lists(&pool, board, number).await[1].0, "Testing");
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
    assert!(subitems::place(&pool, board, number, ink.id, Some(qa), Some(play.id)).await.unwrap());
    assert!(subitems::place(&pool, board, number, sketch.id, Some(qa), None).await.unwrap());
    assert_eq!(lists(&pool, board, number).await, [named("Art", &[]), named("QA", &["Ink", "Play", "Sketch"])]);
    // Not into another item's checklist.
    let other = item(&pool, board, space, maya.id, "Level 1").await;
    let theirs = checklist(&pool, board, other, maya.id, "Theirs").await;
    assert!(!subitems::place(&pool, board, number, ink.id, Some(theirs), None).await.unwrap());

    // Moved to another item: into its last checklist.
    assert_eq!(subitems::move_to(&pool, board, number, play.id, other).await.unwrap(), Outcome::Done(()));
    assert_eq!(lists(&pool, board, other).await, [named("Theirs", &["Play"])]);

    // A checklist deleted takes its sub-items.
    assert!(subitems::delete_checklist(&pool, board, number, qa).await.unwrap());
    assert!(!subitems::delete_checklist(&pool, board, number, qa).await.unwrap());
    assert_eq!(lists(&pool, board, number).await, [named("Art", &[])]);
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!(item.subitems.total, 0);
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
    let list = checklist(&pool, board, other, maya.id, "Steps").await;
    assert!(work_items::trash(&pool, board, other, maya.id).await.unwrap());
    assert_eq!(subitems::add_checklist(&pool, board, other, maya.id, "Nope").await.unwrap(), Outcome::Gone);
    assert!(!subitems::rename_checklist(&pool, board, other, list, "Nope").await.unwrap());
    assert!(!subitems::delete_checklist(&pool, board, other, list).await.unwrap());
    assert_eq!(lists(&pool, board, other).await, [named("Steps", &[])]);
}
