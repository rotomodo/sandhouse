//! `db::docs`: work items' descriptions edited together as shared
//! documents (pages' bodies and LaTeX files are space documents now:
//! `space_docs.rs`, `pages.rs`, `latex.rs`). Edits from several editors
//! all land, the text follows them, text written some other way merges in
//! as edits, and folding loses nothing.

use backend::db::{
    boards,
    docs::{self, FOLD_AFTER, Owner, Push},
    work_items,
};
use models::{
    collab::{PageDoc, Pulled},
    work_item::{WorkItemChange, WorkItemInput, WorkItemState},
};
use sqlx::{PgPool, types::Uuid};

use crate::user;

struct Fixture {
    board: Uuid,
    number: i32,
    item: Uuid,
    by: Uuid,
}

impl Fixture {
    fn owner(&self) -> Owner {
        Owner::WorkItem { board: self.board, item: self.item }
    }
}

async fn fixture(pool: &PgPool, body: &str) -> Fixture {
    let fred = user(pool, "fred").await;
    let board = boards::create(pool, fred.id, "SandHouse").await.unwrap();
    let space = crate::todo(pool, board).await;
    let mut input = WorkItemInput::new("Plan".into(), WorkItemState::Todo);
    input.description = body.into();
    let number = work_items::create(pool, board, space, fred.id, &input).await.unwrap().unwrap();
    let item = work_items::id_of(pool, board, number).await.unwrap().unwrap();
    Fixture { board, number, item, by: fred.id }
}

/// An editor, opened on the description as the server has it.
async fn editor(pool: &PgPool, f: &Fixture) -> (PageDoc, i64) {
    let state = docs::state(pool, f.owner()).await.unwrap().unwrap();
    (PageDoc::from_state(&state.state.0).unwrap(), state.head)
}

async fn push(pool: &PgPool, f: &Fixture, edit: &[u8]) {
    let pushed = docs::push(pool, f.owner(), f.by, edit).await.unwrap();
    assert!(matches!(pushed, Push::Kept(_)), "{pushed:?}");
}

/// Takes in what's new since `head`; the new head.
async fn catch_up(pool: &PgPool, f: &Fixture, doc: &mut PageDoc, head: i64) -> i64 {
    match docs::pull(pool, f.owner(), head).await.unwrap().unwrap() {
        Pulled::Edits { edits, head } => {
            for edit in edits {
                doc.apply(&edit.0).unwrap();
            }
            head
        }
        Pulled::Whole(whole) => {
            doc.apply(&whole.state.0).unwrap();
            whole.head
        }
    }
}

async fn body(pool: &PgPool, f: &Fixture) -> String {
    work_items::find(pool, f.board, f.number).await.unwrap().unwrap().description
}

/// Writes the whole description some other way (an assistant, an older app).
async fn write_whole(pool: &PgPool, f: &Fixture, text: &str) {
    let mut whole = WorkItemInput::from_item(&work_items::find(pool, f.board, f.number).await.unwrap().unwrap());
    whole.description = text.into();
    assert!(work_items::update(pool, f.board, f.number, &whole).await.unwrap());
}

#[sqlx::test]
async fn two_editors_edits_both_land_in_the_body(pool: PgPool) {
    let f = fixture(&pool, "One\nTwo\n").await;
    let (mut a, head_a) = editor(&pool, &f).await;
    let (mut b, head_b) = editor(&pool, &f).await;
    assert_eq!(a.text(), "One\nTwo\n");

    push(&pool, &f, &a.edit_to("One, by A\nTwo\n").unwrap()).await;
    push(&pool, &f, &b.edit_to("One\nTwo, by B\n").unwrap()).await;
    assert_eq!(body(&pool, &f).await, "One, by A\nTwo, by B\n");

    // Each catches up to the same text.
    catch_up(&pool, &f, &mut a, head_a).await;
    let head = catch_up(&pool, &f, &mut b, head_b).await;
    assert_eq!((a.text(), b.text()), ("One, by A\nTwo, by B\n".to_owned(), "One, by A\nTwo, by B\n".to_owned()));
    assert_eq!(head, 2);
    // Sent again, an edit changes nothing.
    push(&pool, &f, &a.edit_to("One, by A\nTwo, by B\n!").unwrap()).await;
    let again = a.state();
    push(&pool, &f, &again).await;
    assert_eq!(body(&pool, &f).await, "One, by A\nTwo, by B\n!");
}

#[sqlx::test]
async fn deleting_alone_lands_and_others_hear_it(pool: PgPool) {
    let f = fixture(&pool, "One\nTwo, typo\n").await;
    let (mut a, _) = editor(&pool, &f).await;
    let (mut b, head_b) = editor(&pool, &f).await;
    // An edit that only deletes (Backspace, or undoing typing): nothing
    // new written, so only the text says it changed.
    push(&pool, &f, &a.edit_to("One\nTwo\n").unwrap()).await;
    assert_eq!(body(&pool, &f).await, "One\nTwo\n");
    let head = catch_up(&pool, &f, &mut b, head_b).await;
    assert_eq!((b.text().as_str(), head), ("One\nTwo\n", head_b + 1));
    // Sent again, it changes nothing.
    push(&pool, &f, &a.state()).await;
    let state = docs::state(&pool, f.owner()).await.unwrap().unwrap();
    assert_eq!(state.head, head);
}

#[sqlx::test]
async fn a_body_written_some_other_way_merges_in_as_edits(pool: PgPool) {
    let f = fixture(&pool, "Intro\nMiddle\nEnd\n").await;
    let (mut a, head) = editor(&pool, &f).await;
    // An assistant writes the whole body...
    write_whole(&pool, &f, "Intro, rewritten\nMiddle\nEnd\n").await;
    // ...while A, who hadn't heard, types at the end.
    push(&pool, &f, &a.edit_to("Intro\nMiddle\nEnd, by A\n").unwrap()).await;
    assert_eq!(body(&pool, &f).await, "Intro, rewritten\nMiddle\nEnd, by A\n");
    catch_up(&pool, &f, &mut a, head).await;
    assert_eq!(a.text(), "Intro, rewritten\nMiddle\nEnd, by A\n");
}

#[sqlx::test]
async fn edits_that_cant_be_taken_are_refused(pool: PgPool) {
    let f = fixture(&pool, "x").await;
    let (mut a, _) = editor(&pool, &f).await;
    let refused = |push: Push| matches!(push, Push::Refused(_));
    assert!(refused(docs::push(&pool, f.owner(), f.by, b"not an edit").await.unwrap()));
    let long = "y".repeat(WorkItemInput::MAX_DESCRIPTION + 1);
    assert!(refused(docs::push(&pool, f.owner(), f.by, &a.edit_to(&long).unwrap()).await.unwrap()));
    assert_eq!(body(&pool, &f).await, "x");
    // An edit of another document doesn't fit this one.
    let mut stranger = PageDoc::from_text("x");
    assert!(refused(docs::push(&pool, f.owner(), f.by, &stranger.edit_to("xyz").unwrap()).await.unwrap()));
    // In the trash, or on another board: gone.
    let (mut b, _) = editor(&pool, &f).await;
    let edit = b.edit_to("xb").unwrap();
    let elsewhere = Owner::WorkItem { board: Uuid::new_v4(), item: f.item };
    assert!(matches!(docs::push(&pool, elsewhere, f.by, &edit).await.unwrap(), Push::Gone));
    assert!(work_items::trash(&pool, f.board, f.number, f.by).await.unwrap());
    assert!(matches!(docs::push(&pool, f.owner(), f.by, &edit).await.unwrap(), Push::Gone));
}

#[sqlx::test]
async fn folding_keeps_everything_and_sends_the_far_behind_the_whole(pool: PgPool) {
    let f = fixture(&pool, "").await;
    let (mut a, _) = editor(&pool, &f).await;
    let (mut behind, behind_head) = editor(&pool, &f).await;
    let mut text = String::new();
    for i in 0..=FOLD_AFTER {
        text.push_str(&format!("line {i}\n"));
        push(&pool, &f, &a.edit_to(&text).unwrap()).await;
    }
    assert_eq!(docs::fold(&pool).await.unwrap(), 1);
    assert_eq!(docs::fold(&pool).await.unwrap(), 0, "nothing more to fold");
    assert_eq!(body(&pool, &f).await, text);
    // Far behind: the whole document, which brings it up to date.
    assert!(matches!(docs::pull(&pool, f.owner(), behind_head).await.unwrap().unwrap(), Pulled::Whole(_)));
    let head = catch_up(&pool, &f, &mut behind, behind_head).await;
    assert_eq!(behind.text(), text);
    // And editing on from there works as before.
    push(&pool, &f, &behind.edit_to(&format!("{text}last\n")).unwrap()).await;
    match docs::pull(&pool, f.owner(), head).await.unwrap().unwrap() {
        Pulled::Edits { edits, .. } => assert_eq!(edits.len(), 1),
        Pulled::Whole(_) => panic!("only one edit behind"),
    }
    assert!(body(&pool, &f).await.ends_with("last\n"));
}

/// A todo board's item with `description`, and its document's owner.
async fn work_item(pool: &PgPool, description: &str) -> (Uuid, i32, Owner, Uuid) {
    let maya = user(pool, "maya").await;
    let board = boards::create(pool, maya.id, "Co-op puzzle game").await.unwrap();
    let space = crate::todo(pool, board).await;
    let mut input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
    input.description = description.into();
    let number = work_items::create(pool, board, space, maya.id, &input).await.unwrap().unwrap();
    let item = work_items::id_of(pool, board, number).await.unwrap().unwrap();
    (board, number, Owner::WorkItem { board, item }, maya.id)
}

async fn description(pool: &PgPool, board: Uuid, number: i32) -> String {
    work_items::find(pool, board, number).await.unwrap().unwrap().description
}

async fn open(pool: &PgPool, owner: Owner) -> PageDoc {
    PageDoc::from_state(&docs::state(pool, owner).await.unwrap().unwrap().state.0).unwrap()
}

#[sqlx::test]
async fn work_items_descriptions_are_edited_together(pool: PgPool) {
    let (board, number, owner, maya) = work_item(&pool, "Pixel art\nTwo players\n").await;
    let mut a = open(&pool, owner).await;
    let mut b = open(&pool, owner).await;
    let kept = |push: Push| matches!(push, Push::Kept(_));
    assert!(kept(
        docs::push(&pool, owner, maya, &a.edit_to("Pixel art, 16 colours\nTwo players\n").unwrap()).await.unwrap()
    ));
    assert!(kept(
        docs::push(&pool, owner, maya, &b.edit_to("Pixel art\nTwo players, co-op\n").unwrap()).await.unwrap()
    ));
    assert_eq!(description(&pool, board, number).await, "Pixel art, 16 colours\nTwo players, co-op\n");

    // A space typed at the end stays: nothing trims it.
    let mut c = open(&pool, owner).await;
    assert!(kept(
        docs::push(&pool, owner, maya, &c.edit_to("Pixel art, 16 colours\nTwo players, co-op\n ").unwrap())
            .await
            .unwrap()
    ));
    assert!(description(&pool, board, number).await.ends_with("co-op\n "));

    // Changing another field leaves it alone...
    assert!(
        work_items::change(&pool, board, number, &WorkItemChange::Title("Draw the title screen".into())).await.unwrap()
    );
    assert!(description(&pool, board, number).await.ends_with("co-op\n "));
    // ...and a whole item saved some other way (an assistant, an older
    // app) merges in with what's being typed.
    let mut whole = WorkItemInput::from_item(&work_items::find(&pool, board, number).await.unwrap().unwrap());
    whole.description = "Intro\nPixel art, 16 colours\nTwo players, co-op\n ".into();
    assert!(work_items::update(&pool, board, number, &whole).await.unwrap());
    assert!(kept(
        docs::push(&pool, owner, maya, &c.edit_to("Pixel art, 16 colours\nTwo players, co-op\nOutro").unwrap())
            .await
            .unwrap()
    ));
    assert_eq!(description(&pool, board, number).await, "Intro\nPixel art, 16 colours\nTwo players, co-op\nOutro");
}

#[sqlx::test]
async fn work_items_descriptions_keep_their_limits_and_boards(pool: PgPool) {
    let (board, number, owner, maya) = work_item(&pool, "x").await;
    let mut a = open(&pool, owner).await;
    let long = "y".repeat(WorkItemInput::MAX_DESCRIPTION + 1);
    assert!(matches!(docs::push(&pool, owner, maya, &a.edit_to(&long).unwrap()).await.unwrap(), Push::Refused(_)));
    assert_eq!(description(&pool, board, number).await, "x");

    // Not through another board.
    let Owner::WorkItem { item, .. } = owner;
    let elsewhere = Owner::WorkItem { board: Uuid::new_v4(), item };
    assert!(docs::state(&pool, elsewhere).await.unwrap().is_none());
    // In the trash: gone. Deleted: its document goes with it.
    let mut b = open(&pool, owner).await;
    assert!(work_items::trash(&pool, board, number, maya).await.unwrap());
    assert!(matches!(docs::push(&pool, owner, maya, &b.edit_to("xb").unwrap()).await.unwrap(), Push::Gone));
    assert!(work_items::delete(&pool, board, number).await.unwrap());
    let left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM docs WHERE owner = $1").bind(item).fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0);
}
