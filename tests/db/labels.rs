//! `db::labels`: a todo board's labels, one of each name whatever its
//! case, and which items carry them (only their own todo board's).

use backend::db::{
    boards,
    labels::{self, Saved},
    space_docs::Changed,
    work_items,
};
use models::{
    space::SpaceKind,
    work_item::{LabelColor, LabelInput, WorkItemChange, WorkItemInput, WorkItemState},
};
use sqlx::{PgPool, types::Uuid};

use crate::{todo, trash::new_space, user};

fn input(name: &str, color: LabelColor) -> LabelInput {
    LabelInput { name: name.into(), color }
}

async fn label(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, name: &str) -> Uuid {
    match labels::create(pool, board, space, by, &input(name, LabelColor::Red)).await.unwrap() {
        Saved::Saved(label) => label.id,
        other => panic!("{other:?}"),
    }
}

async fn item(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, title: &str) -> i32 {
    let input = WorkItemInput::new(title.into(), WorkItemState::Todo);
    work_items::create(pool, board, space, by, &input).await.unwrap().unwrap()
}

#[sqlx::test]
async fn labels_are_named_once_per_todo_board(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let bug = label(&pool, board, space, maya.id, "Bug").await;
    label(&pool, board, space, maya.id, "art").await;
    let names: Vec<String> = labels::list(&pool, board, space).await.unwrap().into_iter().map(|l| l.name).collect();
    assert_eq!(names, ["art", "Bug"], "by name, whatever the case");

    // The same name in another case is taken; on another todo board it isn't.
    let again = labels::create(&pool, board, space, maya.id, &input("BUG", LabelColor::Blue)).await.unwrap();
    assert_eq!(again, Saved::Taken);
    let other = new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    label(&pool, board, other, maya.id, "Bug").await;
    assert_eq!(labels::update(&pool, board, bug, &input("Art", LabelColor::Blue)).await.unwrap(), Saved::Taken);

    let Saved::Saved(changed) = labels::update(&pool, board, bug, &input("Defect", LabelColor::Blue)).await.unwrap()
    else {
        panic!("not saved");
    };
    assert_eq!((changed.name.as_str(), changed.color, changed.space_id), ("Defect", LabelColor::Blue, space));
    assert_eq!(labels::space_of(&pool, board, bug).await.unwrap(), Some(space));

    // Not on a space that isn't a todo board, nor through another board.
    let notes = new_space(&pool, board, SpaceKind::Pages, maya.id, false).await;
    assert_eq!(labels::create(&pool, board, notes, maya.id, &input("x", LabelColor::Red)).await.unwrap(), Saved::Gone);
    let zine = boards::create(&pool, maya.id, "Zine").await.unwrap();
    assert_eq!(labels::space_of(&pool, zine, bug).await.unwrap(), None);
    assert_eq!(labels::update(&pool, zine, bug, &input("x", LabelColor::Red)).await.unwrap(), Saved::Gone);
    assert!(!labels::delete(&pool, zine, bug).await.unwrap());
}

#[sqlx::test]
async fn items_carry_their_own_todo_boards_labels(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let bug = label(&pool, board, space, maya.id, "Bug").await;
    let art = label(&pool, board, space, maya.id, "Art").await;
    let other = new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    let theirs = label(&pool, board, other, maya.id, "Theirs").await;
    let number = item(&pool, board, space, maya.id, "Title screen").await;

    let change = WorkItemChange::Labels(vec![bug, art, theirs]);
    assert_eq!(work_items::change(&pool, board, number, &change, maya.id).await.unwrap(), Changed::Done(()));
    let mut carried = work_items::find(&pool, board, number).await.unwrap().unwrap().labels;
    carried.sort();
    let mut mine = vec![bug, art];
    mine.sort();
    assert_eq!(carried, mine, "not another todo board's");
    let listed = work_items::list(&pool, board, space).await.unwrap();
    assert_eq!(listed[0].labels.len(), 2);

    // Set again: exactly those.
    assert_eq!(
        work_items::change(&pool, board, number, &WorkItemChange::Labels(vec![art]), maya.id).await.unwrap(),
        Changed::Done(())
    );
    assert_eq!(work_items::find(&pool, board, number).await.unwrap().unwrap().labels, [art]);

    // A label deleted comes off.
    assert!(labels::delete(&pool, board, art).await.unwrap());
    assert!(work_items::find(&pool, board, number).await.unwrap().unwrap().labels.is_empty());

    // Not while it's in the trash.
    assert!(work_items::trash(&pool, board, number, maya.id).await.unwrap());
    assert_eq!(
        work_items::change(&pool, board, number, &WorkItemChange::Labels(vec![bug]), maya.id).await.unwrap(),
        Changed::Gone
    );
}

#[sqlx::test]
async fn a_whole_item_saved_with_labels_gets_exactly_those(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = todo(&pool, board).await;
    let bug = label(&pool, board, space, maya.id, "Bug").await;
    let art = label(&pool, board, space, maya.id, "Art").await;
    let other = new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    let theirs = label(&pool, board, other, maya.id, "Theirs").await;
    let number = item(&pool, board, space, maya.id, "Title screen").await;

    let mut input = WorkItemInput::new("Title screen, animated".into(), WorkItemState::InProgress);
    let saved = work_items::update_labelled(&pool, board, number, &input, Some(&[bug, theirs]), maya.id).await;
    assert_eq!(saved.unwrap(), Changed::Done(()));
    let found = work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!((found.title.as_str(), found.labels), ("Title screen, animated", vec![bug]), "not another's");

    // `None` leaves them be; `Some` gives it exactly those, `[]` none.
    input.title = "Title screen".into();
    let saved = work_items::update_labelled(&pool, board, number, &input, None, maya.id).await.unwrap();
    assert_eq!(saved, Changed::Done(()));
    assert_eq!(work_items::find(&pool, board, number).await.unwrap().unwrap().labels, [bug]);
    let saved = work_items::update_labelled(&pool, board, number, &input, Some(&[art]), maya.id).await.unwrap();
    assert_eq!(saved, Changed::Done(()));
    assert_eq!(work_items::find(&pool, board, number).await.unwrap().unwrap().labels, [art]);
    let saved = work_items::update_labelled(&pool, board, number, &input, Some(&[]), maya.id).await.unwrap();
    assert_eq!(saved, Changed::Done(()));
    assert!(work_items::find(&pool, board, number).await.unwrap().unwrap().labels.is_empty());

    // Nothing at all while it's in the trash.
    assert!(work_items::trash(&pool, board, number, maya.id).await.unwrap());
    let saved = work_items::update_labelled(&pool, board, number, &input, Some(&[bug]), maya.id).await.unwrap();
    assert_eq!(saved, Changed::Gone);
    assert!(work_items::find(&pool, board, number).await.unwrap().unwrap().labels.is_empty());
}
