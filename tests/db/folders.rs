//! Folders (`models::folder`) in document spaces: what may go in one,
//! moving things in and out, and a folder going to the trash, coming back
//! and being restored from a board snapshot with what's in it.

use backend::{
    actions::{self, ActionError, Actor},
    db, history,
};
use models::{
    board::{Role, RoleRef},
    folder::FOLDER,
    history::SnapshotKind,
    page::PAGE,
    space::SpaceKind,
    study::{CardInput, DECK, QuizInput, QuizQuestion},
};
use serde_json::json;
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, forbidden, signed_in, state},
    space_of,
    study::app,
    user,
};

fn bad_request<T: std::fmt::Debug>(result: Result<T, ActionError>) -> String {
    match result {
        Err(ActionError::BadRequest(message)) => message,
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

async fn folder(actor: &Actor<'_>, board: Uuid, space: Uuid, parent: Option<Uuid>, title: &str) -> Uuid {
    actions::space_docs::create(actor, board, space, parent, &FOLDER, json!({ "title": title })).await.unwrap()
}

async fn page(actor: &Actor<'_>, board: Uuid, space: Uuid, parent: Option<Uuid>, title: &str) -> Uuid {
    actions::space_docs::create(actor, board, space, parent, &PAGE, json!({ "title": title, "body": "" }))
        .await
        .unwrap()
}

async fn parent(pool: &PgPool, board: Uuid, doc: Uuid) -> Option<Uuid> {
    db::space_docs::read(pool, board, doc).await.unwrap().unwrap().parent
}

async fn trashed(pool: &PgPool, board: Uuid, doc: Uuid) -> bool {
    db::space_docs::read(pool, board, doc).await.unwrap().unwrap().trashed_at.is_some()
}

fn quiz() -> QuizInput {
    let question = QuizQuestion {
        prompt: "Dog?".into(),
        choices: vec!["katt".into(), "hund".into()],
        answer: 1,
        ..QuizQuestion::default()
    };
    QuizInput { title: "Quick".into(), questions: vec![question] }
}

#[sqlx::test]
async fn folders_hold_files_and_folders_but_never_themselves(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[vic.id]).await;
    db::boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap();
    let (owner, viewer) = (Actor::app(&state, &signed_in(maya)), Actor::app(&state, &signed_in(vic)));
    let pages = space_of(&pool, board, SpaceKind::Pages).await;

    let plans = folder(&owner, board, pages, None, "Plans").await;
    let old = folder(&owner, board, pages, Some(plans), "Old").await;
    let spec = page(&owner, board, pages, Some(old), "Spec").await;
    let detail = page(&owner, board, pages, Some(spec), "Detail").await;
    let loose = page(&owner, board, pages, None, "Loose").await;
    forbidden(actions::space_docs::create(&viewer, board, pages, None, &FOLDER, json!({ "title": "X" })).await);
    bad_request(actions::space_docs::create(&owner, board, pages, None, &FOLDER, json!({ "title": " " })).await);
    // A folder doesn't go under a page.
    let under_page = actions::space_docs::create(&owner, board, pages, Some(spec), &FOLDER, json!({ "title": "X" }));
    bad_request(under_page.await);

    // Moved into a folder, before a folder there: one order across kinds.
    actions::space_docs::place(&owner, board, loose, Some(plans), Some(old)).await.unwrap();
    let listed = db::space_docs::listed(&pool, board, &[pages]).await.unwrap();
    let in_plans: Vec<Uuid> = listed.iter().filter(|doc| doc.parent == Some(plans)).map(|doc| doc.id).collect();
    assert_eq!(in_plans, [loose, old]);
    forbidden(actions::space_docs::place(&viewer, board, loose, None, None).await);
    // A page under a page, a folder in a folder, and out to the top.
    actions::space_docs::place(&owner, board, loose, Some(detail), None).await.unwrap();
    assert_eq!(parent(&pool, board, loose).await, Some(detail));
    actions::space_docs::place(&owner, board, old, None, None).await.unwrap();
    actions::space_docs::place(&owner, board, old, Some(plans), None).await.unwrap();
    assert_eq!(parent(&pool, board, old).await, Some(plans));
    // Never into itself or anything in it, nor under a page.
    bad_request(actions::space_docs::place(&owner, board, plans, Some(plans), None).await);
    bad_request(actions::space_docs::place(&owner, board, plans, Some(old), None).await);
    bad_request(actions::space_docs::place(&owner, board, old, Some(spec), None).await);
    actions::space_docs::place(&owner, board, spec, Some(plans), None).await.unwrap();
    assert_eq!(parent(&pool, board, spec).await, Some(plans));

    // Decks go in folders; quizzes stay in their deck; folders aren't copied.
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let shelf = folder(&owner, board, study, None, "Shelf").await;
    let cards = [CardInput::text("hund", "dog")];
    let deck = app::create_deck(&owner, board, study, "Words", "", &cards).await.unwrap();
    actions::space_docs::place(&owner, board, deck, Some(shelf), None).await.unwrap();
    assert_eq!(parent(&pool, board, deck).await, Some(shelf));
    let quiz = app::create_quiz(&owner, board, deck, quiz()).await.unwrap();
    bad_request(actions::space_docs::place(&owner, board, quiz, Some(shelf), None).await);
    let copy = actions::space_docs::duplicate(&owner, board, deck).await.unwrap();
    assert_eq!(parent(&pool, board, copy).await, Some(shelf), "a copy stays in its folder");
    bad_request(actions::space_docs::duplicate(&owner, board, shelf).await);
    // Not into another space's folder, nor a deck into a page space's.
    bad_request(actions::space_docs::place(&owner, board, deck, Some(plans), None).await);
    let made =
        actions::space_docs::create(&owner, board, study, Some(plans), &DECK, json!({ "title": "X", "cards": [] }));
    assert!(matches!(made.await, Err(ActionError::NotFound(_))));
    // A folder's name is changed like any title.
    crate::retitle(&owner, board, shelf, "Shelf 2").await.unwrap();
    assert_eq!(db::space_docs::read(&pool, board, shelf).await.unwrap().unwrap().value, json!({ "title": "Shelf 2" }));
}

#[sqlx::test]
async fn a_folder_goes_to_the_trash_and_back_with_whats_in_it(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let shelf = folder(&owner, board, study, None, "Shelf").await;
    let inner = folder(&owner, board, study, Some(shelf), "Inner").await;
    let note = page(&owner, board, study, Some(inner), "Note").await;
    let cards = [CardInput::text("hund", "dog")];
    let deck = app::create_deck(&owner, board, study, "Words", "", &cards).await.unwrap();
    actions::space_docs::place(&owner, board, deck, Some(shelf), None).await.unwrap();
    let quiz = app::create_quiz(&owner, board, deck, quiz()).await.unwrap();
    let early = app::create_deck(&owner, board, study, "Early", "", &cards).await.unwrap();
    actions::space_docs::place(&owner, board, early, Some(shelf), None).await.unwrap();
    // One in it went to the trash on its own before.
    actions::space_docs::trash(&owner, board, early).await.unwrap();

    actions::space_docs::trash(&owner, board, shelf).await.unwrap();
    for doc in [shelf, inner, note, deck, quiz] {
        assert!(trashed(&pool, board, doc).await);
    }
    assert!(db::study::space_records(&pool, board, study, maya.id).await.unwrap().decks.is_empty());
    assert!(db::space_docs::listed(&pool, board, &[study]).await.unwrap().is_empty());
    // Only the folder is listed in the trash: the rest went in with it.
    let folders = db::space_docs::trashed_folders(&pool, board, maya.id).await.unwrap();
    assert_eq!(folders.iter().map(|folder| folder.id).collect::<Vec<_>>(), [shelf]);
    assert!(db::study::trashed_decks(&pool, board, maya.id).await.unwrap().is_empty());
    assert!(db::pages::trashed(&pool, board, maya.id).await.unwrap().is_empty());

    actions::space_docs::restore(&owner, board, shelf).await.unwrap();
    for doc in [shelf, inner, note, deck, quiz] {
        assert!(!trashed(&pool, board, doc).await);
    }
    assert!(trashed(&pool, board, early).await, "what went in before stays");
    assert_eq!(parent(&pool, board, note).await, Some(inner));

    // One taken out alone while its folder is in the trash comes back at
    // the top; a quiz stays in its deck.
    actions::space_docs::trash(&owner, board, shelf).await.unwrap();
    actions::space_docs::restore(&owner, board, inner).await.unwrap();
    assert_eq!(parent(&pool, board, inner).await, None);
    assert_eq!(parent(&pool, board, note).await, Some(inner));
    assert!(!trashed(&pool, board, note).await);
    actions::space_docs::restore(&owner, board, quiz).await.unwrap();
    assert_eq!(parent(&pool, board, quiz).await, Some(deck));

    // Not deleted on its own while its folder is in the trash; the folder,
    // deleted for good, takes what's still in it along.
    assert!(matches!(actions::space_docs::delete(&owner, board, deck).await, Err(ActionError::NotFound(_))));
    actions::space_docs::delete(&owner, board, shelf).await.unwrap();
    for gone in [shelf, deck, quiz, early] {
        assert!(db::space_docs::read(&pool, board, gone).await.unwrap().is_none());
    }
    assert!(db::space_docs::read(&pool, board, inner).await.unwrap().is_some());
}

#[sqlx::test]
async fn nested_folders_come_back_from_a_snapshot(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let diagrams = space_of(&pool, board, SpaceKind::Diagram).await;
    let top = folder(&owner, board, diagrams, None, "Top").await;
    let mid = folder(&owner, board, diagrams, Some(top), "Mid").await;
    let low = folder(&owner, board, diagrams, Some(mid), "Low").await;
    let drawing = crate::diagrams::new_diagram(&pool, board, diagrams, maya.id, "Map", &Default::default()).await;
    actions::space_docs::place(&owner, board, drawing, Some(low), None).await.unwrap();
    let snapshot = history::take(&state.files, &pool, board, SnapshotKind::Daily).await.unwrap().unwrap();

    // Deleted for good, with everything in it.
    actions::space_docs::trash(&owner, board, top).await.unwrap();
    actions::space_docs::delete(&owner, board, top).await.unwrap();
    assert!(db::space_docs::read(&pool, board, drawing).await.unwrap().is_none());

    history::restore(&state.files, &pool, board, snapshot, maya.id).await.unwrap();
    assert_eq!(parent(&pool, board, mid).await, Some(top));
    assert_eq!(parent(&pool, board, low).await, Some(mid));
    assert_eq!(parent(&pool, board, drawing).await, Some(low));
    let listed = db::space_docs::of_kind(&pool, board, diagrams, &models::diagram::DIAGRAM).await.unwrap();
    assert_eq!(listed.iter().map(|diagram| diagram.parent).collect::<Vec<_>>(), [Some(low)]);
}
