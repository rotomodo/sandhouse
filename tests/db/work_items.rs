//! `db::work_items`: numbering, changes, order, the trash (with the shared
//! `trash` tests), and keeping each board's items to itself.

use models::work_item::{Priority, WorkItemChange, WorkItemInput, WorkItemState};
use backend::db::{boards, space_docs::Changed, work_items};
use chrono::NaiveDate;
use models::space::SpaceKind;
use sqlx::{PgPool, types::Uuid};

use crate::{todo, trash::{Kind, new_space, trash_contract}, user, ANYONE};

struct WorkItems;

impl Kind for WorkItems {
    type Key = i32;

    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (i32, Uuid) {
        let space = new_space(pool, board, SpaceKind::Todo, by, private).await;
        let input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
        (work_items::create(pool, board, space, by, &input).await.unwrap().unwrap(), space)
    }
    async fn trash(pool: &PgPool, board: Uuid, number: i32, by: Uuid) -> bool {
        work_items::trash(pool, board, number, by).await.unwrap()
    }
    async fn restore(pool: &PgPool, board: Uuid, number: i32) -> bool {
        work_items::restore(pool, board, number).await.unwrap()
    }
    async fn delete(pool: &PgPool, board: Uuid, number: i32) -> bool {
        work_items::delete(pool, board, number).await.unwrap()
    }
    async fn trashed(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<(i32, Option<Uuid>)> {
        let trashed = work_items::trashed(pool, board, viewer).await.unwrap();
        trashed.into_iter().map(|w| (w.number, w.trashed_by.map(|by| by.id))).collect()
    }
    async fn listed(pool: &PgPool, board: Uuid, space: Uuid, _: Uuid) -> Vec<i32> {
        work_items::list(pool, board, space).await.unwrap().into_iter().map(|w| w.number).collect()
    }
    async fn opened(pool: &PgPool, board: Uuid, number: i32) -> Option<bool> {
        work_items::find(pool, board, number).await.unwrap().map(|w| w.trashed_at.is_some())
    }
}

trash_contract!(WorkItems in a space);

#[sqlx::test]
async fn items_are_numbered_per_board_and_numbers_arent_reused(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let input = |title: &str| WorkItemInput::new(title.into(), WorkItemState::Todo);

    assert_eq!(work_items::create(&pool, puzzle, todo(&pool, puzzle).await, maya.id, &input("Title screen")).await.unwrap().unwrap(), 1);
    assert_eq!(work_items::create(&pool, puzzle, todo(&pool, puzzle).await, maya.id, &input("Level 1")).await.unwrap().unwrap(), 2);
    assert_eq!(work_items::create(&pool, zine, todo(&pool, zine).await, maya.id, &input("Cover")).await.unwrap().unwrap(), 1);

    assert!(work_items::trash(&pool, puzzle, 2, maya.id).await.unwrap());
    assert!(work_items::delete(&pool, puzzle, 2).await.unwrap());
    assert_eq!(work_items::create(&pool, puzzle, todo(&pool, puzzle).await, maya.id, &input("Level 2")).await.unwrap().unwrap(), 3);

    let listed = work_items::list(&pool, puzzle, todo(&pool, puzzle).await).await.unwrap();
    assert_eq!(listed.iter().map(|item| item.number).collect::<Vec<_>>(), [3, 1]);
    let first = &listed[1];
    assert_eq!((first.title.as_str(), first.state, first.priority), ("Title screen", WorkItemState::Todo, Priority::None));
    assert_eq!(first.created_by.as_ref().map(|user| user.id), Some(maya.id));
    assert!(first.assignee.is_none());
}

#[sqlx::test]
async fn changes_save_the_whole_item(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let number = work_items::create(&pool, board, space, maya.id, &WorkItemInput::new("Title screen".into(), WorkItemState::Backlog))
        .await
        .unwrap()
        .unwrap();

    let due = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
    let change = WorkItemInput {
        title: "Draw the title screen".into(),
        description: "Pixel art, **two** players.".into(),
        state: WorkItemState::InProgress,
        priority: Priority::High,
        assignee_id: Some(maya.id),
        due_on: Some(due),
    };
    assert_eq!(work_items::update(&pool, board, number, &change, maya.id).await.unwrap(), Changed::Done(()));
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!(WorkItemInput::from_item(&item), change);
    assert_eq!(item.assignee.unwrap().id, maya.id);

    assert!(work_items::set_state(&pool, board, number, WorkItemState::Done).await.unwrap());
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!((item.state, item.priority), (WorkItemState::Done, Priority::High));
}

#[sqlx::test]
async fn a_change_touches_only_its_own_field(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let mut input = WorkItemInput::new("Title screen".into(), WorkItemState::Backlog);
    input.description = "Pixel art".into();
    let number = work_items::create(&pool, board, space, maya.id, &input).await.unwrap().unwrap();
    let due = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();

    for change in [
        WorkItemChange::Title("Draw the title screen".into()),
        WorkItemChange::Priority(Priority::High),
        WorkItemChange::Assignee(Some(maya.id)),
        WorkItemChange::Due(Some(due)),
        WorkItemChange::State(WorkItemState::InProgress),
    ] {
        assert_eq!(work_items::change(&pool, board, number, &change, maya.id).await.unwrap(), Changed::Done(()), "{change:?}");
    }
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!(
        (item.title.as_str(), item.description.as_str(), item.priority, item.due_on, item.state),
        ("Draw the title screen", "Pixel art", Priority::High, Some(due), WorkItemState::InProgress)
    );
    assert_eq!(item.assignee.map(|user| user.id), Some(maya.id));

    // Not through another board, nor in the trash.
    let elsewhere = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert_eq!(work_items::change(&pool, elsewhere, number, &WorkItemChange::Priority(Priority::Low), maya.id).await.unwrap(), Changed::Gone);
    assert!(work_items::trash(&pool, board, number, maya.id).await.unwrap());
    assert_eq!(work_items::change(&pool, board, number, &WorkItemChange::Priority(Priority::Low), maya.id).await.unwrap(), Changed::Gone);
}

#[sqlx::test]
async fn one_boards_items_cant_be_reached_through_another(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
    let number = work_items::create(&pool, puzzle, todo(&pool, puzzle).await, maya.id, &input).await.unwrap().unwrap();

    assert!(work_items::find(&pool, zine, number).await.unwrap().is_none());
    assert_eq!(work_items::update(&pool, zine, number, &input, maya.id).await.unwrap(), Changed::Gone);
    assert!(!work_items::set_state(&pool, zine, number, WorkItemState::Done).await.unwrap());
    assert!(!work_items::place(&pool, zine, number, WorkItemState::Done, None).await.unwrap());
    assert!(work_items::find(&pool, puzzle, number).await.unwrap().is_some());
}

/// The numbers in `state`, in the order the board shows them.
async fn order(pool: &PgPool, board: sqlx::types::Uuid, state: WorkItemState) -> Vec<i32> {
    let listed = work_items::list(pool, board, todo(pool, board).await).await.unwrap();
    listed.iter().filter(|item| item.state == state).map(|item| item.number).collect()
}

#[sqlx::test]
async fn items_keep_the_order_theyre_dragged_into(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    for title in ["One", "Two", "Three"] {
        let space = todo(&pool, board).await;
        work_items::create(&pool, board, space, maya.id, &WorkItemInput::new(title.into(), WorkItemState::Todo)).await.unwrap();
    }
    // New ones on top.
    assert_eq!(order(&pool, board, WorkItemState::Todo).await, [3, 2, 1]);
    let edited = work_items::find(&pool, board, 1).await.unwrap().unwrap().updated_at;

    // Up to the top, within Todo: reordering isn't editing.
    assert!(work_items::place(&pool, board, 1, WorkItemState::Todo, Some(3)).await.unwrap());
    assert_eq!(order(&pool, board, WorkItemState::Todo).await, [1, 3, 2]);
    assert_eq!(work_items::find(&pool, board, 1).await.unwrap().unwrap().updated_at, edited);

    // Into Done, last (it's empty), then another on top of it by its menu.
    assert!(work_items::place(&pool, board, 2, WorkItemState::Done, None).await.unwrap());
    assert!(work_items::set_state(&pool, board, 3, WorkItemState::Done).await.unwrap());
    assert_eq!(order(&pool, board, WorkItemState::Done).await, [3, 2]);
    assert_eq!(order(&pool, board, WorkItemState::Todo).await, [1]);

    // Just before an item that isn't there: last.
    assert!(work_items::place(&pool, board, 3, WorkItemState::Done, Some(99)).await.unwrap());
    assert_eq!(order(&pool, board, WorkItemState::Done).await, [2, 3]);

    // A new state from the item's page puts it on top too.
    let mut input = WorkItemInput::from_item(&work_items::find(&pool, board, 1).await.unwrap().unwrap());
    input.state = WorkItemState::Done;
    assert_eq!(work_items::update(&pool, board, 1, &input, maya.id).await.unwrap(), Changed::Done(()));
    assert_eq!(order(&pool, board, WorkItemState::Done).await, [1, 2, 3]);

    assert!(!work_items::place(&pool, board, 99, WorkItemState::Todo, None).await.unwrap());
}

#[sqlx::test]
async fn trashed_items_cant_change_and_come_back_on_top(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let input = |title: &str| WorkItemInput::new(title.into(), WorkItemState::Todo);
    work_items::create(&pool, board, todo(&pool, board).await, maya.id, &input("Title screen")).await.unwrap().unwrap();
    work_items::create(&pool, board, todo(&pool, board).await, maya.id, &input("Level 1")).await.unwrap().unwrap();

    assert!(work_items::trash(&pool, board, 1, maya.id).await.unwrap());
    assert_eq!(order(&pool, board, WorkItemState::Todo).await, [2]);

    // Can't be changed or moved.
    assert_eq!(work_items::update(&pool, board, 1, &input("Changed"), maya.id).await.unwrap(), Changed::Gone);
    assert!(!work_items::set_state(&pool, board, 1, WorkItemState::Done).await.unwrap());
    assert!(!work_items::place(&pool, board, 1, WorkItemState::Todo, None).await.unwrap());

    let trashed = work_items::trashed(&pool, board, ANYONE).await.unwrap();
    assert_eq!(trashed.iter().map(|w| (w.number, w.title.as_str())).collect::<Vec<_>>(), [(1, "Title screen")]);

    // Back on top of its state's.
    assert!(work_items::restore(&pool, board, 1).await.unwrap());
    assert_eq!(order(&pool, board, WorkItemState::Todo).await, [1, 2]);
}

#[sqlx::test]
async fn a_todo_boards_page_is_its_items_cycles_labels_and_layout_for_who_sees_it(pool: PgPool) {
    use backend::actions::{self, Actor};
    use models::{
        account::WorkItemsLayout,
        work_item::{CycleInput, LabelColor, LabelInput},
    };

    use crate::actions::{board_with, signed_in, state};

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let space = todo(&pool, board).await;
    let item = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
    work_items::create(&pool, board, space, maya.id, &item).await.unwrap().unwrap();
    let label = LabelInput { name: "Art".into(), color: LabelColor::Red };
    backend::db::labels::create(&pool, board, space, maya.id, &label).await.unwrap();
    let day = |d| NaiveDate::from_ymd_opt(2026, 11, d).unwrap();
    let cycle = CycleInput { name: "Sprint 1".into(), starts_on: day(2), ends_on: day(13) };
    backend::db::cycles::create(&pool, board, space, maya.id, &cycle).await.unwrap();
    backend::db::account::set_work_items_layout(&pool, maya.id, WorkItemsLayout::Kanban).await.unwrap();

    let page = actions::work_items::todo_page(&Actor::app(&state, &signed_in(maya.clone())), board, space).await.unwrap();
    assert_eq!(page.items, work_items::list(&pool, board, space).await.unwrap());
    assert_eq!((page.items.len(), page.cycles.len(), page.labels.len()), (1, 1, 1));
    assert_eq!(page.layout, WorkItemsLayout::Kanban);

    // Someone else's private todo board: not theirs to see.
    let private =
        backend::db::spaces::create(&pool, board, SpaceKind::Todo, "Mine", None, maya.id, true).await.unwrap().id;
    let jonah = Actor::app(&state, &signed_in(jonah));
    assert!(actions::work_items::todo_page(&jonah, board, private).await.is_err());
    assert!(actions::work_items::todo_page(&jonah, board, space).await.is_ok());
}
