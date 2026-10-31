//! `db::page_docs`: pages edited together as shared documents. Edits from
//! several editors all land, the body follows them, a body written some
//! other way merges in as edits, and folding loses nothing.

use backend::db::{
    boards,
    page_docs::{self, FOLD_AFTER, Push},
    pages,
};
use models::{
    collab::{PageDoc, Pulled},
    page::Page,
    space::SpaceKind,
};
use sqlx::{PgPool, types::Uuid};

use crate::{trash::new_space, user};

struct Fixture {
    board: Uuid,
    page: Uuid,
    by: Uuid,
}

async fn fixture(pool: &PgPool, body: &str) -> Fixture {
    let fred = user(pool, "fred").await;
    let board = boards::create(pool, fred.id, "SandHouse").await.unwrap();
    let space = new_space(pool, board, SpaceKind::Pages, fred.id, false).await;
    let page = pages::create(pool, board, space, None, fred.id, "Plan").await.unwrap().unwrap();
    if !body.is_empty() {
        assert!(pages::save(pool, board, page, fred.id, "Plan", body).await.unwrap());
    }
    Fixture { board, page, by: fred.id }
}

/// An editor, opened on the page as the server has it.
async fn editor(pool: &PgPool, f: &Fixture) -> (PageDoc, i64) {
    let state = page_docs::state(pool, f.board, f.page).await.unwrap().unwrap();
    (PageDoc::from_state(&state.state.0).unwrap(), state.head)
}

async fn push(pool: &PgPool, f: &Fixture, edit: &[u8]) {
    let pushed = page_docs::push(pool, f.board, f.page, f.by, edit).await.unwrap();
    assert!(matches!(pushed, Push::Kept(_)), "{pushed:?}");
}

/// Takes in what's new since `head`; the new head.
async fn catch_up(pool: &PgPool, f: &Fixture, doc: &mut PageDoc, head: i64) -> i64 {
    match page_docs::pull(pool, f.board, f.page, head).await.unwrap().unwrap() {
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
    pages::find(pool, f.board, f.page).await.unwrap().unwrap().body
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
    // And the history kept it.
    let history = pages::history(&pool, f.board, f.page).await.unwrap().unwrap();
    assert!(!history.is_empty());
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
    let state = page_docs::state(&pool, f.board, f.page).await.unwrap().unwrap();
    assert_eq!(state.head, head);
}

#[sqlx::test]
async fn a_body_written_some_other_way_merges_in_as_edits(pool: PgPool) {
    let f = fixture(&pool, "Intro\nMiddle\nEnd\n").await;
    let (mut a, head) = editor(&pool, &f).await;
    // An assistant (or a restored revision) writes the whole body...
    assert!(pages::save(&pool, f.board, f.page, f.by, "Plan", "Intro, rewritten\nMiddle\nEnd\n").await.unwrap());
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
    assert!(refused(page_docs::push(&pool, f.board, f.page, f.by, b"not an edit").await.unwrap()));
    let long = "y".repeat(Page::MAX_BODY + 1);
    assert!(refused(page_docs::push(&pool, f.board, f.page, f.by, &a.edit_to(&long).unwrap()).await.unwrap()));
    assert_eq!(body(&pool, &f).await, "x");
    // An edit of another page's document doesn't fit this one.
    let mut stranger = PageDoc::from_text("x");
    assert!(refused(page_docs::push(&pool, f.board, f.page, f.by, &stranger.edit_to("xyz").unwrap()).await.unwrap()));
    // In the trash, or on another board: gone.
    let (mut b, _) = editor(&pool, &f).await;
    let edit = b.edit_to("xb").unwrap();
    assert!(matches!(page_docs::push(&pool, Uuid::new_v4(), f.page, f.by, &edit).await.unwrap(), Push::Gone));
    assert!(pages::trash(&pool, f.board, f.page, f.by).await.unwrap());
    assert!(matches!(page_docs::push(&pool, f.board, f.page, f.by, &edit).await.unwrap(), Push::Gone));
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
    assert_eq!(page_docs::fold(&pool).await.unwrap(), 1);
    assert_eq!(page_docs::fold(&pool).await.unwrap(), 0, "nothing more to fold");
    assert_eq!(body(&pool, &f).await, text);
    // Far behind: the whole document, which brings it up to date.
    assert!(matches!(page_docs::pull(&pool, f.board, f.page, behind_head).await.unwrap().unwrap(), Pulled::Whole(_)));
    let head = catch_up(&pool, &f, &mut behind, behind_head).await;
    assert_eq!(behind.text(), text);
    // And editing on from there works as before.
    push(&pool, &f, &behind.edit_to(&format!("{text}last\n")).unwrap()).await;
    match page_docs::pull(&pool, f.board, f.page, head).await.unwrap().unwrap() {
        Pulled::Edits { edits, .. } => assert_eq!(edits.len(), 1),
        Pulled::Whole(_) => panic!("only one edit behind"),
    }
    assert!(body(&pool, &f).await.ends_with("last\n"));
}
