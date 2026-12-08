//! `backend::actions::sync`: a board's documents for an app keeping them on
//! the device, and its changes back: edits, documents made there, moves
//! and the trash.

use backend::actions::{self, Actor};
use loro::{ExportMode, LoroDoc};
use models::{
    board::{Role, RoleRef},
    collab::Bytes,
    folder::FOLDER,
    page::PAGE,
    space::SpaceKind,
    space_doc::{self, Kind},
    study::DECK,
    sync::{DocPlace, Known, NewDoc, PushDoc, Pushed},
    work_item::{WorkItemInput, WorkItemState},
};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, signed_in, state},
    space_of, statements, user,
};

/// A deck made on a device: its document, as the app keeps it.
fn deck_on_device(title: &str, fronts: &[&str]) -> LoroDoc {
    let doc = space_doc::new_doc();
    doc.set_peer_id(7).unwrap();
    write(&doc, title, fronts);
    doc
}

fn write(doc: &LoroDoc, title: &str, fronts: &[&str]) {
    let mut value = json!({
        "title": title,
        "cards": fronts.iter().map(|front| json!({ "front": front, "back": "b" })).collect::<Vec<Value>>(),
    });
    // The ids it had stay; new cards get new ones.
    let before = space_doc::read(doc);
    for (at, card) in value["cards"].as_array_mut().unwrap().iter_mut().enumerate() {
        if let Some(id) = before["cards"].get(at).and_then(|card| card.get("id")) {
            card["id"] = id.clone();
        }
    }
    space_doc::fill_ids(DECK.shape(), &mut value);
    let value = DECK.parse(value).unwrap();
    space_doc::write(doc, DECK.shape(), &value).unwrap();
}

fn all(doc: &LoroDoc) -> Bytes {
    Bytes(doc.export(ExportMode::all_updates()).unwrap())
}

#[sqlx::test]
async fn a_document_made_on_a_device_is_taken_with_its_id_and_edits(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let app = Actor::app(&state, &signed_in(maya));

    let id = Uuid::new_v4();
    let doc = deck_on_device("Verbs", &["a", "b"]);
    let new = Some(NewDoc { space: study, parent: None, kind: "deck".into() });
    let push = PushDoc { id, new: new.clone(), edit: all(&doc), place: None, trash: None };
    assert_eq!(
        actions::sync::push(&app, board, std::slice::from_ref(&push)).await.unwrap(),
        [Pushed::Kept { head: 0 }]
    );
    // Sent again (no answer heard): nothing changes.
    let again = actions::sync::push(&app, board, &[push]).await.unwrap();
    assert!(matches!(again[..], [Pushed::Kept { .. }]), "{again:?}");

    // Edited on the device since: its edits apply to the server's copy,
    // which is the device's own document.
    let sent = doc.oplog_vv();
    write(&doc, "Verbs", &["a", "b", "c"]);
    let edit = Bytes(doc.export(ExportMode::updates(&sent)).unwrap());
    let kept = actions::sync::push(&app, board, &[PushDoc { id, new, edit, place: None, trash: None }]).await.unwrap();
    assert!(matches!(kept[..], [Pushed::Kept { head } ] if head > 0), "{kept:?}");
    let value = actions::space_docs::read(&app, board, id).await.unwrap().value;
    assert_eq!(value, space_doc::read(&doc));

    // A pull lists it, and has its contents for an app that has none.
    let pulled = actions::sync::pull(&app, board, &[], &[], true).await.unwrap();
    let meta = pulled.docs.iter().find(|meta| meta.id == id).expect("listed");
    assert_eq!((meta.title.as_str(), meta.kind.as_str(), meta.size), ("Verbs", "deck", 3));
    // Who made it, and changed it last.
    assert_eq!((meta.created_by, meta.updated_by), (Some(app.user), Some(app.user)));
    assert!(pulled.states.iter().any(|(state, _)| *state == id));
    // Not for one that's caught up.
    let caught_up = actions::sync::pull(&app, board, &[Known { id, head: meta.head }], &[], true).await.unwrap();
    assert!(!caught_up.states.iter().any(|(state, _)| *state == id));
}

#[sqlx::test]
async fn pushes_are_checked_one_document_at_a_time(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let vic = user(&pool, "vic").await;
    let cole = user(&pool, "cole").await;
    let board = board_with(&pool, maya.id, &[vic.id, cole.id]).await;
    assert!(backend::db::boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    assert!(backend::db::boards::set_role(&pool, board, cole.id, RoleRef::Builtin(Role::Collaborator)).await.unwrap());
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let owner = Actor::app(&state, &signed_in(maya));
    let deck = actions::space_docs::create(
        &owner,
        board,
        study,
        None,
        &DECK,
        json!({ "title": "Verbs", "cards": [{ "front": "a", "back": "b" }] }),
    )
    .await
    .unwrap();
    let on_server = crate::pull_doc(&owner, board, deck, None).await.unwrap();
    let copy = space_doc::load(&space_doc::whole(&on_server).unwrap()).unwrap();
    copy.set_peer_id(9).unwrap();
    let before = copy.oplog_vv();
    write(&copy, "Verbs", &[]);
    let removes = Bytes(copy.export(ExportMode::updates(&before)).unwrap());

    // A viewer can't write, a collaborator can't take cards out; a good
    // new one beside them is still taken.
    let new = PushDoc {
        id: Uuid::new_v4(),
        new: Some(NewDoc { space: study, parent: None, kind: "deck".into() }),
        edit: all(&deck_on_device("Nouns", &[])),
        place: None,
        trash: None,
    };
    let viewer = Actor::app(&state, &signed_in(vic));
    let pushed = actions::sync::push(
        &viewer,
        board,
        &[PushDoc { id: deck, new: None, edit: removes.clone(), place: None, trash: None }],
    )
    .await
    .unwrap();
    assert!(matches!(pushed[..], [Pushed::Refused(_)]), "{pushed:?}");
    let collaborator = Actor::app(&state, &signed_in(cole));
    let pushed = actions::sync::push(
        &collaborator,
        board,
        &[PushDoc { id: deck, new: None, edit: removes, place: None, trash: None }, new],
    )
    .await
    .unwrap();
    assert!(matches!(pushed[..], [Pushed::Refused(_), Pushed::Kept { .. }]), "{pushed:?}");

    // Something that isn't a deck isn't taken as one; nor one in a space
    // that's gone.
    let junk = PushDoc {
        id: Uuid::new_v4(),
        new: Some(NewDoc { space: study, parent: None, kind: "deck".into() }),
        edit: Bytes(vec![1, 2, 3]),
        place: None,
        trash: None,
    };
    let nowhere = PushDoc {
        id: Uuid::new_v4(),
        new: Some(NewDoc { space: Uuid::new_v4(), parent: None, kind: "deck".into() }),
        edit: all(&deck_on_device("Lost", &[])),
        place: None,
        trash: None,
    };
    let pushed = actions::sync::push(&owner, board, &[junk, nowhere]).await.unwrap();
    assert!(matches!(pushed[..], [Pushed::Refused(_), Pushed::Gone]), "{pushed:?}");
}

/// Pushes `doc`'s change as `actor`'s app does: its `edit` (maybe none), a
/// move and the trash.
async fn push_one(
    actor: &Actor<'_>,
    board: Uuid,
    id: Uuid,
    edit: Bytes,
    place: Option<DocPlace>,
    trash: Option<bool>,
) -> Pushed {
    actions::sync::push(actor, board, &[PushDoc { id, new: None, edit, place, trash }]).await.unwrap().remove(0)
}

/// What a copy of the server's deck `id` adds when a card's put on it.
async fn card_added(actor: &Actor<'_>, board: Uuid, id: Uuid, front: &str) -> Bytes {
    let on_server = crate::pull_doc(actor, board, id, None).await.unwrap();
    let copy = space_doc::load(&space_doc::whole(&on_server).unwrap()).unwrap();
    copy.set_peer_id(11).unwrap();
    let before = copy.oplog_vv();
    let mut fronts: Vec<String> = space_doc::read(&copy)["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|card| card["front"].as_str().unwrap().to_owned())
        .collect();
    fronts.push(front.to_owned());
    write(&copy, "Verbs", &fronts.iter().map(String::as_str).collect::<Vec<_>>());
    Bytes(copy.export(ExportMode::updates(&before)).unwrap())
}

#[sqlx::test]
async fn moves_and_the_trash_go_with_a_push(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let vic = user(&pool, "vic").await;
    let cole = user(&pool, "cole").await;
    let board = board_with(&pool, maya.id, &[vic.id, cole.id]).await;
    assert!(backend::db::boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    assert!(backend::db::boards::set_role(&pool, board, cole.id, RoleRef::Builtin(Role::Collaborator)).await.unwrap());
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let collaborator = Actor::app(&state, &signed_in(cole));
    let viewer = Actor::app(&state, &signed_in(vic));
    let shelf =
        actions::space_docs::create(&owner, board, study, None, &FOLDER, json!({ "title": "Shelf" })).await.unwrap();
    let deck = actions::space_docs::create(
        &owner,
        board,
        study,
        None,
        &DECK,
        json!({ "title": "Verbs", "cards": [{ "front": "a", "back": "b" }] }),
    )
    .await
    .unwrap();
    let read = async |id| backend::db::space_docs::read(&pool, board, id).await.unwrap().unwrap();
    let fronts = async |id| read(id).await.value["cards"].as_array().unwrap().len();
    let into = |parent| Some(DocPlace { space: None, parent: Some(parent), before: None });

    // A move with an edit beside it: both land.
    let edit = card_added(&collaborator, board, deck, "b").await;
    let pushed = push_one(&collaborator, board, deck, edit, into(shelf), None).await;
    assert!(matches!(pushed, Pushed::Kept { .. }), "{pushed:?}");
    assert_eq!((read(deck).await.parent, fronts(deck).await), (Some(shelf), 2));

    // Into itself, or by a viewer: not moved, but the edit stays.
    let edit = card_added(&collaborator, board, deck, "c").await;
    let pushed = push_one(&collaborator, board, deck, edit, into(deck), None).await;
    assert!(matches!(pushed, Pushed::Unmoved { head, .. } if head > 0), "{pushed:?}");
    assert_eq!((read(deck).await.parent, fronts(deck).await), (Some(shelf), 3));
    let top = Some(DocPlace { space: None, parent: None, before: None });
    let pushed = push_one(&viewer, board, deck, Bytes::default(), top, None).await;
    assert!(matches!(pushed, Pushed::Unmoved { .. }), "{pushed:?}");
    assert_eq!(read(deck).await.parent, Some(shelf));

    // The trash takes an editor or up; twice is no harm.
    let pushed = push_one(&collaborator, board, shelf, Bytes::default(), None, Some(true)).await;
    assert!(matches!(pushed, Pushed::Unmoved { .. }), "{pushed:?}");
    assert!(read(shelf).await.trashed_at.is_none());
    for _ in 0..2 {
        let pushed = push_one(&owner, board, shelf, Bytes::default(), None, Some(true)).await;
        assert!(matches!(pushed, Pushed::Kept { .. }), "{pushed:?}");
    }
    let metas = backend::db::sync::metas(&pool, board, &[study], None).await.unwrap();
    let trashed: Vec<_> = metas.iter().map(|meta| (meta.id, meta.trashed_at.is_some(), meta.trashed_by)).collect();
    assert!(trashed.contains(&(shelf, true, Some(maya.id))));
    assert!(trashed.contains(&(deck, true, Some(maya.id))), "with what's in it");

    // An edit to what's in the trash is gone; with a restore first, it's
    // taken.
    let edit = card_added(&owner, board, deck, "d").await;
    let pushed = push_one(&owner, board, deck, edit.clone(), None, None).await;
    assert!(matches!(pushed, Pushed::Gone), "{pushed:?}");
    let pushed = push_one(&owner, board, shelf, Bytes::default(), None, Some(false)).await;
    assert!(matches!(pushed, Pushed::Kept { .. }), "{pushed:?}");
    assert!(read(deck).await.trashed_at.is_none(), "back with its folder");
    let pushed = push_one(&owner, board, deck, Bytes::default(), None, Some(true)).await;
    assert!(matches!(pushed, Pushed::Kept { .. }), "{pushed:?}");
    let pushed = push_one(&owner, board, deck, edit, None, Some(false)).await;
    assert!(matches!(pushed, Pushed::Kept { .. }), "{pushed:?}");
    assert!(read(deck).await.live);
    assert_eq!(fronts(deck).await, 4);
}

/// `n` decks made in `space`; every third with a card added after, so
/// it has edits past its snapshot as well.
async fn decks(pool: &PgPool, actor: &Actor<'_>, board: Uuid, space: Uuid, n: usize) -> Vec<Uuid> {
    let mut made = Vec::with_capacity(n);
    for at in 0..n {
        let id = Uuid::new_v4();
        let value = DECK.parse(json!({ "title": format!("Deck {at}"), "cards": [] })).unwrap();
        let place = backend::db::space_docs::Place { board, space, parent: None };
        let mut tx = pool.begin().await.unwrap();
        backend::db::space_docs::create(&mut tx, place, id, &DECK, &value, actor.user).await.unwrap();
        tx.commit().await.unwrap();
        if at % 3 == 0 {
            let edit = card_added(actor, board, id, "a").await;
            assert!(matches!(push_one(actor, board, id, edit, None, None).await, Pushed::Kept { .. }));
        }
        made.push(id);
    }
    made
}

#[sqlx::test]
async fn a_pull_is_a_few_queries_however_many_documents_it_brings(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let setup = Actor::app(&state, &signed_in(maya.clone()));
    let mut made = decks(&pool, &setup, board, study, 3).await;
    // A fresh actor each time, as each request has; the first pull also
    // warms the connection (its first use of a type looks the type up).
    let app = || Actor::app(&state, &signed_in(maya.clone()));
    actions::sync::pull(&app(), board, &[], &[], true).await.unwrap();
    let (few, small) = statements(async { actions::sync::pull(&app(), board, &[], &[], true).await.unwrap() }).await;
    assert_eq!((few.states.len(), few.more), (3, false));

    // More than a pull used to bring (50), each read one by one.
    made.extend(decks(&pool, &setup, board, study, 70).await);
    let open = *made.last().unwrap();
    let (many, large) =
        statements(async { actions::sync::pull(&app(), board, &[], &[open], true).await.unwrap() }).await;
    assert_eq!((many.states.len(), many.more), (73, false));
    assert_eq!(many.states[0].0, open, "what's open comes first");
    let edited = many.states.iter().filter(|(_, state)| !state.edits.is_empty()).count();
    assert_eq!(edited, 25, "edits past the snapshot come with it");
    assert_eq!(large, small, "a pull's queries don't grow with its documents");
    assert!((1..=4).contains(&small), "a pull sent {small} statements");
}

#[sqlx::test]
async fn opening_documents_brings_those_alone_in_a_few_queries(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let setup = Actor::app(&state, &signed_in(maya.clone()));
    let mut made = decks(&pool, &setup, board, study, 3).await;
    // Maya's own private space: not jonah's to open.
    let hers = crate::trash::new_space(&pool, board, SpaceKind::Study, maya.id, true).await;
    let private = decks(&pool, &setup, board, hers, 1).await[0];
    let app = || Actor::app(&state, &signed_in(jonah.clone()));
    actions::sync::open(&app(), board, &[made[0]]).await.unwrap();

    let (one, small) = statements(async { actions::sync::open(&app(), board, &[made[1]]).await.unwrap() }).await;
    assert_eq!(one.docs.iter().map(|meta| meta.id).collect::<Vec<_>>(), [made[1]], "that one, not the board");
    assert_eq!(one.states.len(), 1);
    assert!(one.states[0].1.snapshot.is_some(), "whole, as the device has none of it");

    made.extend(decks(&pool, &setup, board, study, 40).await);
    let asked = [made[2], made[42], private];
    let (some, large) = statements(async { actions::sync::open(&app(), board, &asked).await.unwrap() }).await;
    let mut ids: Vec<Uuid> = some.docs.iter().map(|meta| meta.id).collect();
    ids.sort();
    let mut seen = vec![made[2], made[42]];
    seen.sort();
    assert_eq!(ids, seen, "what they see of what they asked for, and nothing else");
    assert_eq!(some.states.len(), 2);
    assert_eq!(large, small, "opening's queries don't grow with the board");
    assert!((1..=4).contains(&small), "opening sent {small} statements");
}

#[sqlx::test]
async fn a_websites_pull_brings_contents_only_of_what_it_has_or_opened(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let made = decks(&pool, &app, board, study, 6).await;
    // Deck 0 has a card added after its snapshot (`decks`): head 1.
    let had = Known { id: made[0], head: 0 };

    let pulled = actions::sync::pull(&app, board, &[had], &[made[1]], false).await.unwrap();
    assert_eq!(pulled.docs.len(), 6, "the whole list");
    let mut sent: Vec<Uuid> = pulled.states.iter().map(|(id, _)| *id).collect();
    sent.sort();
    let mut expected = vec![made[0], made[1]];
    expected.sort();
    assert_eq!(sent, expected, "what it has that changed, and what's open; not the rest");
    // The apps' pull brings the rest too.
    let everything = actions::sync::pull(&app, board, &[had], &[], true).await.unwrap();
    assert_eq!(everything.states.len(), 6);
}

#[sqlx::test]
async fn a_boards_mark_moves_with_its_list_and_its_edits_in_one_query(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let theirs = board_with(&pool, jonah.id, &[]).await;
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let mark = async || {
        let (marks, sent) = statements(actions::sync::marks(&app, &[board, theirs])).await;
        let marks = marks.unwrap();
        assert_eq!(sent, 1, "one query however many boards");
        // Not on it: left out.
        assert_eq!(marks.len(), 1, "{marks:?}");
        marks[0].1
    };

    let empty = mark().await;
    let id = decks(&pool, &app, board, study, 1).await[0];
    let made = mark().await;
    assert_ne!(made, empty, "a document added");

    // An edit that changes nothing lists show: the edits move, the list
    // doesn't.
    let doc = crate::pull_doc(&app, board, id, None).await.unwrap();
    let copy = space_doc::load(&space_doc::whole(&doc).unwrap()).unwrap();
    copy.set_peer_id(21).unwrap();
    let before = copy.oplog_vv();
    let mut value = space_doc::read(&copy);
    value["cards"][0]["back"] = json!("changed");
    space_doc::write(&copy, DECK.shape(), &DECK.parse(value).unwrap()).unwrap();
    let edit = Bytes(copy.export(ExportMode::updates(&before)).unwrap());
    assert!(matches!(push_one(&app, board, id, edit, None, None).await, Pushed::Kept { .. }));
    let typed = mark().await;
    assert_eq!(typed.list, made.list);
    assert!(typed.edits > made.edits);

    // Trashed: the list moves.
    assert!(matches!(push_one(&app, board, id, Bytes(Vec::new()), None, Some(true)).await, Pushed::Kept { .. }));
    assert!(mark().await.list > typed.list);
}

#[sqlx::test]
async fn a_push_that_waited_on_another_keeps_what_that_one_saved(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let id = decks(&pool, &app, board, study, 1).await[0];
    let card = card_added(&app, board, id, "A new card").await;

    // A rename holds the document's row...
    let mut tx = pool.begin().await.unwrap();
    let mut open = backend::db::space_docs::open(&mut tx, board, id).await.unwrap().unwrap();
    let fronts: Vec<String> = space_doc::read(&open.doc)["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|card| card["front"].as_str().unwrap().to_owned())
        .collect();
    write(&open.doc, "Renamed", &fronts.iter().map(String::as_str).collect::<Vec<_>>());
    // ...while a card's push waits for it.
    let pushing = tokio::spawn({
        let (state, maya) = (state.clone(), maya.clone());
        async move { push_one(&Actor::app(&state, &signed_in(maya)), board, id, card, None, None).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    backend::db::space_docs::save(&mut tx, &mut open, maya.id).await.unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(pushing.await.unwrap(), Pushed::Kept { .. }));

    // The card's push took the rename in before saving: the title it
    // wrote is the new one, and the document has both.
    let title: String =
        sqlx::query_scalar("SELECT title FROM space_docs WHERE id = $1").bind(id).fetch_one(&pool).await.unwrap();
    assert_eq!(title, "Renamed");
    let doc = crate::pull_doc(&app, board, id, None).await.unwrap();
    let value = space_doc::read(&space_doc::load(&space_doc::whole(&doc).unwrap()).unwrap());
    assert_eq!(value["title"], "Renamed");
    assert!(value["cards"].as_array().unwrap().iter().any(|card| card["front"] == "A new card"));
}

#[sqlx::test]
async fn an_edit_is_pushed_in_a_few_queries(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let app = || Actor::app(&state, &signed_in(maya.clone()));
    let ids = decks(&pool, &app(), board, study, 3).await;
    let push = async |ids: &[Uuid], front: &str| {
        let mut docs = Vec::new();
        for id in ids {
            let edit = card_added(&app(), board, *id, front).await;
            docs.push(PushDoc { id: *id, new: None, edit, place: None, trash: None });
        }
        let (pushed, sent) = statements(actions::sync::push(&app(), board, &docs)).await;
        assert!(pushed.unwrap().iter().all(|pushed| matches!(pushed, Pushed::Kept { .. })));
        sent
    };
    // Every device typing sends one of these every few hundred
    // milliseconds: who it is, may they, the document, the write.
    push(&ids[..1], "warm").await;
    assert!(push(&ids[..1], "one").await <= 5);
    // Each more document: may they, it, its write.
    assert!(push(&ids, "three").await <= 5 + 2 * 3);
}

#[sqlx::test]
async fn a_work_items_list_entry_carries_its_number(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let todo = space_of(&pool, board, SpaceKind::Todo).await;
    let notes = space_of(&pool, board, SpaceKind::Pages).await;
    let owner = Actor::app(&state, &signed_in(maya));
    let item =
        actions::work_items::create(&owner, board, todo, WorkItemInput::new("Fix it".into(), WorkItemState::Todo))
            .await
            .unwrap();
    let page =
        actions::space_docs::create(&owner, board, notes, None, &PAGE, json!({ "title": "Notes" })).await.unwrap();

    // So a link to it can go to `#<number>` from what's on the device.
    let metas = backend::db::sync::metas(&pool, board, &[todo, notes], None).await.unwrap();
    let number = |id: Uuid| metas.iter().find(|meta| meta.id == id).map(|meta| meta.number);
    assert_eq!(number(item.id), Some(Some(item.number)));
    assert_eq!(number(page), Some(None), "a page has none");
}
