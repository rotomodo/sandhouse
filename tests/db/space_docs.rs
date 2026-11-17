//! `db::space_docs`: space documents saved as a snapshot and the edits
//! since. Apps' edits land (once, however often they're sent) or are
//! refused whole, whole documents written from an old version merge with
//! what changed since, catching up gives the same document, and folding
//! loses nothing.

use backend::db::{
    boards,
    space_docs::{self, FOLD_AFTER, Place, Saved, WriteOpts},
    spaces,
};
use loro::{ExportMode, LoroDoc};
use models::{
    space::SpaceKind,
    space_doc::{self, DocState, Kind},
    study::{DECK, QUIZ},
    sync::Pushed,
};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Uuid};

use crate::{trash::new_space, user};

struct Fixture {
    board: Uuid,
    space: Uuid,
    deck: Uuid,
    by: Uuid,
}

fn cells() -> Value {
    json!({
        "title": "Cells",
        "description": "",
        "cards": [
            { "id": "c1", "front": "What is ATP?", "back": "Energy" },
            { "id": "c2", "front": "Nucleus?", "back": "Holds DNA" },
        ],
    })
}

async fn fixture(pool: &PgPool) -> Fixture {
    let fred = user(pool, "fred").await;
    let board = boards::create(pool, fred.id, "SandHouse").await.unwrap();
    let space = new_space(pool, board, SpaceKind::Study, fred.id, false).await;
    let deck = Uuid::new_v4();
    let mut tx = pool.begin().await.unwrap();
    let value = DECK.parse(cells()).unwrap();
    space_docs::create(&mut tx, Place { board, space, parent: None }, deck, &DECK, &value, fred.id).await.unwrap();
    tx.commit().await.unwrap();
    Fixture { board, space, deck, by: fred.id }
}

/// The document as an app has it after opening it.
async fn app_copy(pool: &PgPool, f: &Fixture) -> (LoroDoc, i64) {
    let state = space_docs::state(pool, f.board, f.deck, None).await.unwrap().unwrap();
    (apply(space_doc::new_doc(), &state), state.head)
}

fn apply(doc: LoroDoc, state: &DocState) -> LoroDoc {
    if let Some(snapshot) = &state.snapshot {
        doc.import(&snapshot.0).unwrap();
    }
    for edit in &state.edits {
        doc.import(&edit.0).unwrap();
    }
    doc
}

/// Types `text` at the end of card `index`'s front, returning the edit.
fn type_front(doc: &LoroDoc, index: usize, text: &str) -> Vec<u8> {
    let from = doc.oplog_vv();
    let cards =
        doc.get_map(space_doc::ROOT).get("cards").unwrap().into_container().unwrap().into_movable_list().unwrap();
    let card = cards.get(index).unwrap().into_container().unwrap().into_map().unwrap();
    let front = card.get("front").unwrap().into_container().unwrap().into_text().unwrap();
    front.insert(front.len_unicode(), text).unwrap();
    doc.commit();
    doc.export(ExportMode::updates(&from)).unwrap()
}

async fn read(pool: &PgPool, f: &Fixture) -> Value {
    space_docs::read(pool, f.board, f.deck).await.unwrap().unwrap().value
}

async fn row(pool: &PgPool, id: Uuid) -> (String, String, i64) {
    let row =
        sqlx::query!("SELECT title, plain_text, head FROM space_docs WHERE id = $1", id).fetch_one(pool).await.unwrap();
    (row.title, row.plain_text, row.head)
}

#[sqlx::test]
async fn a_new_document_reads_as_made(pool: PgPool) {
    let f = fixture(&pool).await;
    let read = space_docs::read(&pool, f.board, f.deck).await.unwrap().unwrap();
    assert_eq!(read.value, DECK.parse(cells()).unwrap());
    assert_eq!(read.kind.name(), "deck");
    assert_eq!(read.space, f.space);
    assert!(read.live);
    let (title, text, head) = row(&pool, f.deck).await;
    assert_eq!((title.as_str(), head), ("Cells", 0));
    assert!(text.contains("Holds DNA"));
}

#[sqlx::test]
async fn an_apps_edit_lands_once_however_often_its_sent(pool: PgPool) {
    let f = fixture(&pool).await;
    let (app, _) = app_copy(&pool, &f).await;
    let edit = type_front(&app, 1, " Where?");
    for _ in 0..3 {
        assert!(matches!(
            crate::push_edit(&pool, f.board, f.deck, &edit, f.by).await.unwrap(),
            Pushed::Kept { head: 1 }
        ));
    }
    assert_eq!(read(&pool, &f).await["cards"][1]["front"], "Nucleus? Where?");
    assert!(row(&pool, f.deck).await.1.contains("Nucleus? Where?"));
}

#[sqlx::test]
async fn a_refused_edit_leaves_nothing(pool: PgPool) {
    let f = fixture(&pool).await;
    let (app, _) = app_copy(&pool, &f).await;
    let edit = type_front(&app, 0, &"x".repeat(models::study::MAX_FRONT));
    assert!(matches!(crate::push_edit(&pool, f.board, f.deck, &edit, f.by).await.unwrap(), Pushed::Refused(_)));
    assert!(matches!(crate::push_edit(&pool, f.board, f.deck, b"junk", f.by).await.unwrap(), Pushed::Refused(_)));
    assert_eq!(read(&pool, &f).await, DECK.parse(cells()).unwrap());
    assert_eq!(row(&pool, f.deck).await.2, 0);
}

#[sqlx::test]
async fn a_whole_write_from_an_old_version_keeps_edits_made_since(pool: PgPool) {
    let f = fixture(&pool).await;
    // An assistant reads the deck...
    let version = space_docs::read(&pool, f.board, f.deck).await.unwrap().unwrap().version;
    // ...someone types in the app...
    let (app, _) = app_copy(&pool, &f).await;
    let edit = type_front(&app, 0, " Explain.");
    crate::push_edit(&pool, f.board, f.deck, &edit, f.by).await.unwrap();
    // ...and the assistant writes back what it read, with a card added
    // (no id: it's given one) and a title change.
    let mut written = cells();
    written["title"] = json!("Cell biology");
    written["cards"].as_array_mut().unwrap().push(json!({ "front": "Membrane?", "back": "Wall" }));
    let saved = space_docs::write(&pool, f.board, f.deck, written, f.by, WriteOpts::at(Some(&version))).await.unwrap();
    assert!(matches!(saved, Saved::Kept { head: 2, .. }), "{saved:?}");
    let now = read(&pool, &f).await;
    assert_eq!(now["title"], "Cell biology");
    assert_eq!(now["cards"][0]["front"], "What is ATP? Explain.");
    assert_eq!(now["cards"].as_array().unwrap().len(), 3);
    assert_eq!(now["cards"][2]["id"].as_str().unwrap().len(), 8);
    assert_eq!(row(&pool, f.deck).await.0, "Cell biology");
}

#[sqlx::test]
async fn a_write_breaking_the_kinds_rules_is_refused(pool: PgPool) {
    let f = fixture(&pool).await;
    for bad in [json!({ "title": "" }), json!({ "title": "x", "extra": 1 }), json!("not a deck")] {
        let saved = space_docs::write(&pool, f.board, f.deck, bad, f.by, WriteOpts::at(None)).await.unwrap();
        assert!(matches!(saved, Saved::Refused(_)), "{saved:?}");
    }
    let saved =
        space_docs::write(&pool, f.board, f.deck, cells(), f.by, WriteOpts::at(Some("nonsense"))).await.unwrap();
    assert!(matches!(saved, Saved::Refused(_)));
    assert_eq!(row(&pool, f.deck).await.2, 0);
}

#[sqlx::test]
async fn catching_up_gives_the_same_document(pool: PgPool) {
    let f = fixture(&pool).await;
    let (app, head) = app_copy(&pool, &f).await;
    let (other, _) = app_copy(&pool, &f).await;
    for word in ["one", "two", "three"] {
        let edit = type_front(&other, 0, word);
        crate::push_edit(&pool, f.board, f.deck, &edit, f.by).await.unwrap();
    }
    let missing = space_docs::state(&pool, f.board, f.deck, Some(head)).await.unwrap().unwrap();
    assert!(missing.snapshot.is_none());
    assert_eq!((missing.edits.len(), missing.head), (3, 3));
    let app = apply(app, &missing);
    assert_eq!(space_doc::read(&app), read(&pool, &f).await);
    // Up to date: nothing to send.
    let none = space_docs::state(&pool, f.board, f.deck, Some(3)).await.unwrap().unwrap();
    assert!(none.snapshot.is_none() && none.edits.is_empty());
}

#[sqlx::test]
async fn folding_loses_nothing(pool: PgPool) {
    let f = fixture(&pool).await;
    let (app, _) = app_copy(&pool, &f).await;
    let edits = usize::try_from(FOLD_AFTER).unwrap() + 5;
    for _ in 0..edits {
        let edit = type_front(&app, 0, "!");
        crate::push_edit(&pool, f.board, f.deck, &edit, f.by).await.unwrap();
    }
    assert_eq!(space_docs::fold(&pool).await.unwrap(), 1);
    let left = sqlx::query_scalar!("SELECT count(*) FROM space_doc_edits WHERE doc_id = $1", f.deck)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, Some(0));
    let expected = format!("What is ATP?{}", "!".repeat(edits));
    assert_eq!(read(&pool, &f).await["cards"][0]["front"], expected);
    // An app from before the fold gets the snapshot again.
    let state = space_docs::state(&pool, f.board, f.deck, Some(1)).await.unwrap().unwrap();
    assert!(state.snapshot.is_some());
    assert_eq!(space_doc::read(&apply(space_doc::new_doc(), &state))["cards"][0]["front"], expected);
    // And it keeps taking edits after.
    let edit = type_front(&app, 1, "?");
    assert!(matches!(crate::push_edit(&pool, f.board, f.deck, &edit, f.by).await.unwrap(), Pushed::Kept { .. }));
}

#[sqlx::test]
async fn nothing_lands_in_a_trashed_space_or_on_another_board(pool: PgPool) {
    let f = fixture(&pool).await;
    let (app, _) = app_copy(&pool, &f).await;
    let edit = type_front(&app, 0, "!");
    let elsewhere = boards::create(&pool, f.by, "Elsewhere").await.unwrap();
    assert_eq!(crate::push_edit(&pool, elsewhere, f.deck, &edit, f.by).await.unwrap(), Pushed::Gone);
    assert!(space_docs::read(&pool, elsewhere, f.deck).await.unwrap().is_none());
    assert!(spaces::trash(&pool, f.board, f.space, f.by).await.unwrap());
    assert_eq!(crate::push_edit(&pool, f.board, f.deck, &edit, f.by).await.unwrap(), Pushed::Gone);
    assert_eq!(
        space_docs::write(&pool, f.board, f.deck, cells(), f.by, WriteOpts::at(None)).await.unwrap(),
        Saved::Gone
    );
    assert!(!space_docs::read(&pool, f.board, f.deck).await.unwrap().unwrap().live);
}

mod actions {
    //! `actions::space_docs`: who may read and change documents, and making
    //! one, as the app and MCP's file tools do.

    use backend::actions::{self, ActionError, Actor};
    use backend::db::boards;
    use models::board::{Role, RoleRef};

    use super::*;
    use crate::actions::{board_with, forbidden, signed_in, state};

    #[sqlx::test]
    async fn members_edit_and_viewers_only_read(pool: PgPool) {
        let state = state(&pool);
        let maya = user(&pool, "maya").await;
        let vic = user(&pool, "vic").await;
        let board = board_with(&pool, maya.id, &[vic.id]).await;
        assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
        let space = new_space(&pool, board, SpaceKind::Study, maya.id, false).await;
        let (owner, viewer) = (Actor::app(&state, &signed_in(maya)), Actor::app(&state, &signed_in(vic)));

        let deck = actions::space_docs::create(&owner, board, space, None, &DECK, cells()).await.unwrap();
        let read = actions::space_docs::read(&viewer, board, deck).await.unwrap();
        assert_eq!(read.value["title"], "Cells");

        let mut renamed = cells();
        renamed["title"] = json!("Cell biology");
        forbidden(actions::space_docs::write(&viewer, board, deck, Some(&read.version), renamed.clone()).await);
        actions::space_docs::write(&owner, board, deck, Some(&read.version), renamed).await.unwrap();

        let state_now = crate::pull_doc(&viewer, board, deck, None).await.unwrap();
        let app = apply(space_doc::new_doc(), &state_now);
        let edit = type_front(&app, 0, "!");
        let refused = crate::push_doc(&viewer, board, deck, &edit).await.unwrap();
        assert!(matches!(refused, Pushed::Refused(_)), "{refused:?}");
        assert_eq!(crate::push_doc(&owner, board, deck, &edit).await.unwrap(), Pushed::Kept { head: 2 });
    }

    #[sqlx::test]
    async fn a_deck_goes_only_in_a_study_space_and_must_be_sound(pool: PgPool) {
        let state = state(&pool);
        let maya = user(&pool, "maya").await;
        let board = board_with(&pool, maya.id, &[]).await;
        let owner = Actor::app(&state, &signed_in(maya.clone()));
        let pages = new_space(&pool, board, SpaceKind::Pages, maya.id, false).await;
        let study = new_space(&pool, board, SpaceKind::Study, maya.id, false).await;
        let wrong_space = actions::space_docs::create(&owner, board, pages, None, &DECK, cells()).await;
        assert!(matches!(wrong_space, Err(ActionError::BadRequest(_))), "{wrong_space:?}");
        let untitled = actions::space_docs::create(&owner, board, study, None, &DECK, json!({ "title": " " })).await;
        assert!(matches!(untitled, Err(ActionError::BadRequest(_))), "{untitled:?}");
        // Cards without ids get them.
        let deck = actions::space_docs::create(
            &owner,
            board,
            study,
            None,
            &DECK,
            json!({ "title": "Cells", "cards": [{ "front": "q", "back": "a" }] }),
        )
        .await
        .unwrap();
        let read = actions::space_docs::read(&owner, board, deck).await.unwrap();
        assert_eq!(read.value["cards"][0]["id"].as_str().unwrap().len(), 8);
    }

    #[sqlx::test]
    async fn a_quiz_goes_in_a_deck_of_its_space_and_follows_it_to_the_trash(pool: PgPool) {
        let state = state(&pool);
        let maya = user(&pool, "maya").await;
        let board = board_with(&pool, maya.id, &[]).await;
        let owner = Actor::app(&state, &signed_in(maya.clone()));
        let study = new_space(&pool, board, SpaceKind::Study, maya.id, false).await;
        let other = new_space(&pool, board, SpaceKind::Study, maya.id, false).await;
        let deck = actions::space_docs::create(&owner, board, study, None, &DECK, cells()).await.unwrap();
        let quiz = || json!({ "title": "Check", "questions": [{ "prompt": "ATP?", "choices": ["Energy", "DNA"] }] });

        let loose = actions::space_docs::create(&owner, board, study, None, &QUIZ, quiz()).await;
        assert!(matches!(loose, Err(ActionError::BadRequest(_))), "{loose:?}");
        let elsewhere = actions::space_docs::create(&owner, board, other, Some(deck), &QUIZ, quiz()).await;
        assert!(matches!(elsewhere, Err(ActionError::NotFound(_))), "{elsewhere:?}");
        let in_quiz = actions::space_docs::create(&owner, board, study, Some(deck), &DECK, cells()).await;
        assert!(matches!(in_quiz, Err(ActionError::BadRequest(_))), "{in_quiz:?}");

        let made = actions::space_docs::create(&owner, board, study, Some(deck), &QUIZ, quiz()).await.unwrap();
        actions::space_docs::trash(&owner, board, deck).await.unwrap();
        let read = actions::space_docs::read(&owner, board, made).await.unwrap();
        assert!(!read.live, "in the trash with its deck");
        actions::space_docs::restore(&owner, board, deck).await.unwrap();
        assert!(actions::space_docs::read(&owner, board, made).await.unwrap().live);
    }

    /// Taking cards out needs Delete, as deleting one in the app does;
    /// changing them needs only Edit.
    #[sqlx::test]
    async fn a_collaborator_edits_cards_but_cant_take_them_out(pool: PgPool) {
        let state = state(&pool);
        let maya = user(&pool, "maya").await;
        let cole = user(&pool, "cole").await;
        let board = board_with(&pool, maya.id, &[cole.id]).await;
        assert!(boards::set_role(&pool, board, cole.id, RoleRef::Builtin(Role::Collaborator)).await.unwrap());
        let space = new_space(&pool, board, SpaceKind::Study, maya.id, false).await;
        let (owner, collaborator) = (Actor::app(&state, &signed_in(maya)), Actor::app(&state, &signed_in(cole)));
        let deck = actions::space_docs::create(&owner, board, space, None, &DECK, cells()).await.unwrap();

        let read = actions::space_docs::read(&collaborator, board, deck).await.unwrap();
        let mut edited = read.value.clone();
        edited["cards"][0]["back"] = json!("Energy currency");
        actions::space_docs::write(&collaborator, board, deck, Some(&read.version), edited).await.unwrap();

        let read = actions::space_docs::read(&collaborator, board, deck).await.unwrap();
        let mut fewer = read.value.clone();
        fewer["cards"].as_array_mut().unwrap().pop();
        forbidden(actions::space_docs::write(&collaborator, board, deck, Some(&read.version), fewer.clone()).await);
        assert_eq!(read_value(&pool, board, deck).await["cards"].as_array().unwrap().len(), 2);
        actions::space_docs::write(&owner, board, deck, Some(&read.version), fewer).await.unwrap();
        assert_eq!(read_value(&pool, board, deck).await["cards"].as_array().unwrap().len(), 1);
    }

    async fn read_value(pool: &PgPool, board: Uuid, deck: Uuid) -> Value {
        space_docs::read(pool, board, deck).await.unwrap().unwrap().value
    }
}

#[sqlx::test]
async fn states_stop_at_their_budget_but_always_send_one(pool: PgPool) {
    let f = fixture(&pool).await;
    let other = Uuid::new_v4();
    let mut tx = pool.begin().await.unwrap();
    let place = Place { board: f.board, space: f.space, parent: None };
    space_docs::create(&mut tx, place, other, &DECK, &DECK.parse(cells()).unwrap(), f.by).await.unwrap();
    tx.commit().await.unwrap();
    let elsewhere = boards::create(&pool, f.by, "Elsewhere").await.unwrap();

    // In the order asked.
    let asked = [(other, None), (f.deck, None)];
    let (states, more) = space_docs::states(&pool, f.board, &asked, i64::MAX).await.unwrap();
    assert_eq!(states.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [other, f.deck]);
    assert!(!more && states.iter().all(|(_, state)| state.snapshot.is_some()));
    // Over the budget: the first, and word of the rest.
    let (states, more) = space_docs::states(&pool, f.board, &asked, 1).await.unwrap();
    assert_eq!((states.len(), states[0].0, more), (1, other, true));
    // Not on the board asked about: not there.
    let (states, more) = space_docs::states(&pool, elsewhere, &asked, i64::MAX).await.unwrap();
    assert!(states.is_empty() && !more);
}
