//! `backend::actions::sync`: a board's documents for an app keeping them on
//! the device, and its edits back, documents made there too.

use backend::actions::{self, Actor};
use loro::{ExportMode, LoroDoc};
use models::{
    board::{Role, RoleRef},
    collab::Bytes,
    space::SpaceKind,
    space_doc::{self, Kind},
    study::DECK,
    sync::{Known, NewDoc, PushDoc, Pushed},
};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, signed_in, state},
    space_of, user,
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
    let push = PushDoc { id, new: new.clone(), edit: all(&doc) };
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
    let kept = actions::sync::push(&app, board, &[PushDoc { id, new, edit }]).await.unwrap();
    assert!(matches!(kept[..], [Pushed::Kept { head } ] if head > 0), "{kept:?}");
    let value = actions::space_docs::read(&app, board, id).await.unwrap().value;
    assert_eq!(value, space_doc::read(&doc));

    // A pull lists it, and has its contents for an app that has none.
    let pulled = actions::sync::pull(&app, board, &[], true, &[]).await.unwrap();
    let meta = pulled.docs.iter().find(|meta| meta.id == id).expect("listed");
    assert_eq!((meta.title.as_str(), meta.kind.as_str(), meta.size), ("Verbs", "deck", 3));
    assert!(pulled.states.iter().any(|(state, _)| *state == id));
    // Not for one that's caught up.
    let caught_up = actions::sync::pull(&app, board, &[Known { id, head: meta.head }], true, &[]).await.unwrap();
    assert!(!caught_up.states.iter().any(|(state, _)| *state == id));
    // Nor, without `all`, for one not asked for.
    let open_only = actions::sync::pull(&app, board, &[], false, &[]).await.unwrap();
    assert!(open_only.states.is_empty());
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
    };
    let viewer = Actor::app(&state, &signed_in(vic));
    let pushed =
        actions::sync::push(&viewer, board, &[PushDoc { id: deck, new: None, edit: removes.clone() }]).await.unwrap();
    assert!(matches!(pushed[..], [Pushed::Refused(_)]), "{pushed:?}");
    let collaborator = Actor::app(&state, &signed_in(cole));
    let pushed = actions::sync::push(&collaborator, board, &[PushDoc { id: deck, new: None, edit: removes }, new])
        .await
        .unwrap();
    assert!(matches!(pushed[..], [Pushed::Refused(_), Pushed::Kept { .. }]), "{pushed:?}");

    // Something that isn't a deck isn't taken as one; nor one in a space
    // that's gone.
    let junk = PushDoc {
        id: Uuid::new_v4(),
        new: Some(NewDoc { space: study, parent: None, kind: "deck".into() }),
        edit: Bytes(vec![1, 2, 3]),
    };
    let nowhere = PushDoc {
        id: Uuid::new_v4(),
        new: Some(NewDoc { space: Uuid::new_v4(), parent: None, kind: "deck".into() }),
        edit: all(&deck_on_device("Lost", &[])),
    };
    let pushed = actions::sync::push(&owner, board, &[junk, nowhere]).await.unwrap();
    assert!(matches!(pushed[..], [Pushed::Refused(_), Pushed::Gone]), "{pushed:?}");
}
