//! `backend::actions::space_docs` for what MCP's file tools do to any kind
//! of document: putting back an old version, moving one, copying a page,
//! and a LaTeX document written whole (see actions.rs for the shared
//! setup).

use backend::{
    actions::{self, ActionError, Actor},
    db::{self, boards},
};
use models::{
    board::{Role, RoleRef},
    page::PAGE,
    space::SpaceKind,
    study::DECK,
};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, forbidden, signed_in, state},
    space_of, user,
};

/// A board by maya (owner) with collaborator cole and viewer vic.
async fn people(pool: &PgPool) -> (Uuid, models::user::User, models::user::User, models::user::User) {
    let maya = user(pool, "maya").await;
    let cole = user(pool, "cole").await;
    let vic = user(pool, "vic").await;
    let board = board_with(pool, maya.id, &[cole.id, vic.id]).await;
    assert!(boards::set_role(pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    (board, maya, cole, vic)
}

fn bad_request<T: std::fmt::Debug>(result: Result<T, ActionError>) -> String {
    match result {
        Err(ActionError::BadRequest(message)) => message,
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

async fn value(pool: &PgPool, board: Uuid, doc: Uuid) -> Value {
    db::space_docs::read(pool, board, doc).await.unwrap().unwrap().value
}

#[sqlx::test]
async fn an_old_version_comes_back_as_a_new_one(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, cole, vic) = people(&pool).await;
    let space = space_of(&pool, board, SpaceKind::Pages).await;
    let (owner, collaborator, viewer) = (
        Actor::app(&state, &signed_in(maya)),
        Actor::app(&state, &signed_in(cole)),
        Actor::app(&state, &signed_in(vic)),
    );
    let page =
        actions::space_docs::create(&owner, board, space, None, &PAGE, json!({ "title": "Plan", "body": "one" }))
            .await
            .unwrap();
    // Someone else's edit is a version of its own.
    actions::space_docs::write(
        &collaborator,
        board,
        page,
        None,
        json!({ "title": "Plan", "emoji": "📋", "body": "two" }),
    )
    .await
    .unwrap();
    let versions = actions::space_docs::versions(&viewer, board, page).await.unwrap();
    assert_eq!(versions.len(), 2);
    let first = versions[1].id;
    let (_, then, before) = actions::space_docs::at_version(&viewer, board, page, first).await.unwrap();
    assert_eq!((then["body"].as_str(), before), (Some("one"), None));

    forbidden(actions::space_docs::restore_version(&viewer, board, page, first).await);
    assert!(matches!(
        actions::space_docs::restore_version(&owner, board, page, Uuid::new_v4()).await,
        Err(ActionError::NotFound(_))
    ));
    actions::space_docs::restore_version(&collaborator, board, page, first).await.unwrap();
    let now = value(&pool, board, page).await;
    assert_eq!((now["body"].as_str(), now.get("emoji")), (Some("one"), None), "{now}");
    // The history after it stays, and the restore is the newest version.
    let versions = actions::space_docs::versions(&owner, board, page).await.unwrap();
    assert_eq!(versions.len(), 3);
    assert_eq!(versions[1].title, "Plan");

    // A version without what's there now takes Delete, as removing it would.
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let card = |front: &str| json!({ "front": front, "back": "b" });
    let deck = actions::space_docs::create(
        &owner,
        board,
        study,
        None,
        &DECK,
        json!({ "title": "Verbs", "cards": [card("a")] }),
    )
    .await
    .unwrap();
    let mut grown = value(&pool, board, deck).await;
    grown["cards"].as_array_mut().unwrap().push(card("c"));
    actions::space_docs::write(&collaborator, board, deck, None, grown).await.unwrap();
    let first = actions::space_docs::versions(&owner, board, deck).await.unwrap().last().unwrap().id;
    forbidden(actions::space_docs::restore_version(&collaborator, board, deck, first).await);
    actions::space_docs::restore_version(&owner, board, deck, first).await.unwrap();
    assert_eq!(value(&pool, board, deck).await["cards"].as_array().unwrap().len(), 1);
}

#[sqlx::test]
async fn files_move_within_their_space(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, cole, vic) = people(&pool).await;
    let space = space_of(&pool, board, SpaceKind::Pages).await;
    let (owner, collaborator, viewer) = (
        Actor::app(&state, &signed_in(maya)),
        Actor::app(&state, &signed_in(cole)),
        Actor::app(&state, &signed_in(vic)),
    );
    let page = |title: &str| json!({ "title": title, "body": "" });
    let a = actions::space_docs::create(&owner, board, space, None, &PAGE, page("A")).await.unwrap();
    let b = actions::space_docs::create(&owner, board, space, None, &PAGE, page("B")).await.unwrap();
    let c = actions::space_docs::create(&owner, board, space, Some(a), &PAGE, page("C")).await.unwrap();

    forbidden(actions::space_docs::place(&viewer, board, b, Some(a), None).await);
    actions::space_docs::place(&collaborator, board, b, Some(a), Some(c)).await.unwrap();
    let read = db::space_docs::read(&pool, board, b).await.unwrap().unwrap();
    assert_eq!(read.parent, Some(a));
    let listed = db::space_docs::listed(&pool, board, &[space]).await.unwrap();
    let under_a: Vec<Uuid> = listed.iter().filter(|doc| doc.parent == Some(a)).map(|doc| doc.id).collect();
    assert_eq!(under_a, [b, c]);
    // Not under itself, nor one under it.
    bad_request(actions::space_docs::place(&owner, board, a, Some(b), None).await);
    actions::space_docs::place(&owner, board, b, None, Some(a)).await.unwrap();
    assert_eq!(db::space_docs::read(&pool, board, b).await.unwrap().unwrap().parent, None);

    // Decks don't nest.
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let deck = |title: &str| json!({ "title": title, "cards": [] });
    let one = actions::space_docs::create(&owner, board, study, None, &DECK, deck("One")).await.unwrap();
    let two = actions::space_docs::create(&owner, board, study, None, &DECK, deck("Two")).await.unwrap();
    bad_request(actions::space_docs::place(&owner, board, two, Some(one), None).await);
    actions::space_docs::place(&owner, board, two, None, Some(one)).await.unwrap();
    let listed = db::space_docs::listed(&pool, board, &[study]).await.unwrap();
    assert_eq!(listed.iter().map(|doc| doc.id).collect::<Vec<_>>(), [two, one]);
}

#[sqlx::test]
async fn a_page_copied_as_a_file_takes_its_pages_along(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, ..) = people(&pool).await;
    let space = space_of(&pool, board, SpaceKind::Pages).await;
    let owner = Actor::app(&state, &signed_in(maya));
    let page = |title: &str| json!({ "title": title, "body": "" });
    let a = actions::space_docs::create(&owner, board, space, None, &PAGE, page("A")).await.unwrap();
    actions::space_docs::create(&owner, board, space, Some(a), &PAGE, page("Under A")).await.unwrap();
    actions::space_docs::create(&owner, board, space, None, &PAGE, page("B")).await.unwrap();

    let copy = actions::space_docs::duplicate(&owner, board, a).await.unwrap();
    let listed = db::space_docs::listed(&pool, board, &[space]).await.unwrap();
    let top: Vec<&str> = listed.iter().filter(|doc| doc.parent.is_none()).map(|doc| doc.title.as_str()).collect();
    assert_eq!(top[..2], ["A", "A (copy)"], "{top:?}");
    assert!(listed.iter().any(|doc| doc.parent == Some(copy) && doc.title == "Under A"));
}

#[sqlx::test]
async fn a_latex_text_file_cant_go_where_an_upload_is(pool: PgPool) {
    let state = state(&pool);
    let (board, maya, cole, _) = people(&pool).await;
    let space = space_of(&pool, board, SpaceKind::Latex).await;
    let owner = Actor::app(&state, &signed_in(maya));
    let doc = actions::latex::create(&owner, board, space, "Paper").await.unwrap().id;
    // Not UTF-8, so an upload, though .txt is a text file's extension.
    actions::latex::write_file(&owner, board, doc, "data.txt", vec![0xff, 0xfe]).await.unwrap();
    actions::latex::write_file(&owner, board, doc, "figures/plot.png", vec![1, 2, 3]).await.unwrap();
    let start = db::space_docs::read(&pool, board, doc).await.unwrap().unwrap();
    let with = |path: &str| {
        let mut value = start.value.clone();
        value["files"].as_array_mut().unwrap().push(json!({ "path": path, "body": "x" }));
        value
    };

    for clash in ["Data.txt", "figures", "figures/plot.png/notes.tex"] {
        let why = bad_request(actions::space_docs::write(&owner, board, doc, Some(&start.version), with(clash)).await);
        assert!(why.contains("uploaded"), "{clash}: {why}");
    }
    actions::space_docs::write(&owner, board, doc, Some(&start.version), with("figures/notes.tex")).await.unwrap();
    let paths: Vec<String> =
        value(&pool, board, doc).await["files"].as_array().unwrap().iter().map(|f| f["path"].to_string()).collect();
    assert_eq!(paths.len(), 2, "{paths:?}");

    // Nor by putting back a version from before the upload.
    let collaborator = Actor::app(&state, &signed_in(cole));
    actions::latex::write_file(&collaborator, board, doc, "notes.tex", b"Notes".to_vec()).await.unwrap();
    let with_notes = actions::space_docs::versions(&owner, board, doc).await.unwrap()[0].id;
    actions::latex::delete_file(&owner, board, doc, "notes.tex").await.unwrap();
    actions::latex::write_file(&owner, board, doc, "notes.tex", vec![0xff]).await.unwrap();
    let why = bad_request(actions::space_docs::restore_version(&owner, board, doc, with_notes).await);
    assert!(why.contains("uploaded"), "{why}");
}
