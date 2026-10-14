//! `db::work_items`: numbering, changes, and keeping each board's items to
//! itself.

use ant::{
    models::work_item::{Priority, WorkItemInput, WorkItemState},
    server::db::{boards, work_items},
};
use chrono::NaiveDate;
use sqlx::PgPool;

use crate::user;

#[sqlx::test]
async fn items_are_numbered_per_board_and_numbers_arent_reused(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let input = |title: &str| WorkItemInput::new(title.into(), WorkItemState::Todo);

    assert_eq!(work_items::create(&pool, puzzle, maya.id, &input("Title screen")).await.unwrap(), 1);
    assert_eq!(work_items::create(&pool, puzzle, maya.id, &input("Level 1")).await.unwrap(), 2);
    assert_eq!(work_items::create(&pool, zine, maya.id, &input("Cover")).await.unwrap(), 1);

    assert!(work_items::delete(&pool, puzzle, 2).await.unwrap());
    assert_eq!(work_items::create(&pool, puzzle, maya.id, &input("Level 2")).await.unwrap(), 3);

    let listed = work_items::list(&pool, puzzle).await.unwrap();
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
    let number = work_items::create(&pool, board, maya.id, &WorkItemInput::new("Title screen".into(), WorkItemState::Backlog))
        .await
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
    assert!(work_items::update(&pool, board, number, &change).await.unwrap());
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!(WorkItemInput::from_item(&item), change);
    assert_eq!(item.assignee.unwrap().id, maya.id);

    assert!(work_items::set_state(&pool, board, number, WorkItemState::Done).await.unwrap());
    let item = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!((item.state, item.priority), (WorkItemState::Done, Priority::High));
}

#[sqlx::test]
async fn one_boards_items_cant_be_reached_through_another(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let puzzle = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    let input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
    let number = work_items::create(&pool, puzzle, maya.id, &input).await.unwrap();

    assert!(work_items::find(&pool, zine, number).await.unwrap().is_none());
    assert!(!work_items::update(&pool, zine, number, &input).await.unwrap());
    assert!(!work_items::set_state(&pool, zine, number, WorkItemState::Done).await.unwrap());
    assert!(!work_items::delete(&pool, zine, number).await.unwrap());
    assert!(work_items::find(&pool, puzzle, number).await.unwrap().is_some());
}
