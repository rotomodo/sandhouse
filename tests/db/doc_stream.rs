//! Documents' edits over the gateway (docs/plans/doc-stream.md): the
//! trigger announcing each (the `doc_edit_stream` migration), the bus
//! passing on those open here (`bus`), and a connection's open documents
//! (`doc_stream`).

use std::{collections::HashSet, time::Duration};

use backend::{
    actions::{self, Actor},
    bus::{self, Bus, Notice},
    db::{self, space_docs::Place},
    doc_stream::DocStream,
};
use loro::ExportMode;
use models::{
    collab::Bytes,
    gateway::{DocAt, EDIT_CHUNK_BYTES, FromGateway, SeqEdit, Topic},
    space::SpaceKind,
    space_doc::{self, Kind},
    study::DECK,
    sync::{PushDoc, Pushed},
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgListener, types::Uuid};

use crate::{
    actions::{board_with, signed_in, state},
    space_of, user,
};

/// A deck on `board`'s study space, with `cards` cards.
async fn deck(pool: &PgPool, board: Uuid, by: Uuid, cards: usize) -> Uuid {
    let space = space_of(pool, board, SpaceKind::Study).await;
    deck_in(pool, board, space, by, cards).await
}

async fn deck_in(pool: &PgPool, board: Uuid, space: Uuid, by: Uuid, cards: usize) -> Uuid {
    let id = Uuid::new_v4();
    let cards: Vec<Value> = (0..cards).map(|at| json!({ "front": format!("card {at}"), "back": "b" })).collect();
    let mut value = json!({ "title": "Verbs", "cards": cards });
    space_doc::fill_ids(DECK.shape(), &mut value);
    let value = DECK.parse(value).unwrap();
    let mut tx = pool.begin().await.unwrap();
    db::space_docs::create(&mut tx, Place { board, space, parent: None }, id, &DECK, &value, by).await.unwrap();
    tx.commit().await.unwrap();
    id
}

/// Changes deck `id` on the server as a device would (`change` on its
/// JSON), pushing the edit: the edit, and the edit number it got.
async fn edit(actor: &Actor<'_>, board: Uuid, id: Uuid, change: impl FnOnce(&mut Value)) -> (Vec<u8>, i64) {
    let on_server = crate::pull_doc(actor, board, id, None).await.unwrap();
    let copy = space_doc::load(&space_doc::whole(&on_server).unwrap()).unwrap();
    copy.set_peer_id(rand_peer()).unwrap();
    let before = copy.oplog_vv();
    let mut value = space_doc::read(&copy);
    change(&mut value);
    space_doc::fill_ids(DECK.shape(), &mut value);
    let value = DECK.parse(value).unwrap();
    space_doc::write(&copy, DECK.shape(), &value).unwrap();
    let edit = copy.export(ExportMode::updates(&before)).unwrap();
    let push = PushDoc { id, new: None, edit: Bytes(edit.clone()), place: None, trash: None };
    match actions::sync::push(actor, board, &[push]).await.unwrap().remove(0) {
        Pushed::Kept { head } => (edit, head),
        other => panic!("not kept: {other:?}"),
    }
}

fn rand_peer() -> u64 {
    u64::from(Uuid::new_v4().as_fields().0)
}

/// A card's front, as typing in it changes it: not its title or size.
fn retype(value: &mut Value, text: &str) {
    value["cards"][0]["front"] = json!(text);
}

/// Pasting a lot in: more than fits in a notice.
fn paste(value: &mut Value) {
    let cards = value["cards"].as_array_mut().unwrap();
    for at in 0..8 {
        cards.push(json!({ "front": format!("{at}{}", "x".repeat(1500)), "back": "b" }));
    }
}

/// Every message waiting to go out to the connection.
fn sent(stream: &mut DocStream) -> Vec<FromGateway> {
    std::iter::from_fn(|| stream.pop_outgoing()).collect()
}

/// The edits in `sent` of document `doc`, put together from their parts.
fn edits_of(sent: &[FromGateway], doc: Uuid) -> Vec<(i64, Vec<u8>)> {
    let mut edits: Vec<(i64, Vec<u8>)> = Vec::new();
    for msg in sent {
        match msg {
            FromGateway::Edits { doc: of, edits: these, .. } if *of == doc => {
                edits.extend(these.iter().map(|SeqEdit { seq, edit }| (*seq, edit.0.clone())));
            }
            FromGateway::EditChunk { doc: of, seq, part, bytes, .. } if *of == doc => {
                if *part == 0 {
                    edits.push((*seq, Vec::new()));
                }
                edits.last_mut().unwrap().1.extend(&bytes.0);
            }
            _ => {}
        }
    }
    edits
}

#[sqlx::test]
async fn each_edit_is_announced_with_itself_when_it_fits(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let id = deck(&pool, board, maya.id, 1).await;
    let mut listener = PgListener::connect_with(&pool).await.unwrap();
    listener.listen(bus::EDITS_CHANNEL).await.unwrap();

    let (typed, seq) = edit(&app, board, id, |value| retype(value, "hola")).await;
    let notice: Value = serde_json::from_str(listener.recv().await.unwrap().payload()).unwrap();
    assert_eq!(notice["doc"], json!(id));
    assert_eq!(notice["seq"], json!(seq));
    assert_eq!(Bytes::from_base64(notice["edit"].as_str().unwrap()).unwrap().0, typed);

    // Too big for a notice: it says which, and the bus reads it.
    let (_, seq) = edit(&app, board, id, paste).await;
    let notice: Value = serde_json::from_str(listener.recv().await.unwrap().payload()).unwrap();
    assert_eq!(notice["seq"], json!(seq));
    assert_eq!(notice["edit"], Value::Null);
}

#[sqlx::test]
async fn typing_isnt_a_change_to_the_boards_list_but_renaming_is(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let id = deck(&pool, board, maya.id, 1).await;
    let mut listener = PgListener::connect_with(&pool).await.unwrap();
    listener.listen(bus::CHANNEL).await.unwrap();
    let mut heard = async || {
        let mut topics = HashSet::new();
        while let Ok(Ok(notice)) = tokio::time::timeout(Duration::from_millis(300), listener.recv()).await {
            topics.insert(serde_json::from_str::<Topic>(notice.payload()).unwrap());
        }
        topics
    };

    edit(&app, board, id, |value| retype(value, "hola")).await;
    let topics = heard().await;
    // Apps from before still pull on every edit.
    assert!(topics.contains(&Topic::BoardDocs(board)), "{topics:?}");
    assert!(!topics.contains(&Topic::BoardList(board)), "{topics:?}");

    edit(&app, board, id, |value| value["title"] = json!("Verbos")).await;
    assert!(heard().await.contains(&Topic::BoardList(board)));
    // A card more is a size the lists show.
    edit(&app, board, id, |value| value["cards"].as_array_mut().unwrap().push(json!({ "front": "c", "back": "d" })))
        .await;
    assert!(heard().await.contains(&Topic::BoardList(board)));
}

#[sqlx::test]
async fn the_bus_passes_on_edits_of_documents_open_here_alone(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let open = deck(&pool, board, maya.id, 1).await;
    let closed = deck(&pool, board, maya.id, 1).await;
    let bus = Bus::start(pool.clone());
    let mut notices = bus.subscribe();
    let next = async |notices: &mut tokio::sync::broadcast::Receiver<Notice>| loop {
        match tokio::time::timeout(Duration::from_secs(5), notices.recv()).await.unwrap().unwrap() {
            Notice::Changed(_) => continue,
            notice => return notice,
        }
    };
    assert_eq!(next(&mut notices).await, Notice::Resync);
    bus.open_doc(open);

    edit(&app, board, closed, |value| retype(value, "nadie")).await;
    let (typed, seq) = edit(&app, board, open, |value| retype(value, "hola")).await;
    // The closed one's never came: the next is the open one's.
    assert_eq!(next(&mut notices).await, Notice::Edit { doc: open, seq, edit: typed.into() });

    // One too big for its notice is read, once.
    let (pasted, seq) = edit(&app, board, open, paste).await;
    assert!(pasted.len() > 5000);
    assert_eq!(next(&mut notices).await, Notice::Edit { doc: open, seq, edit: pasted.into() });

    bus.close_doc(open);
    assert!(!bus.is_open(open));
}

#[sqlx::test]
async fn a_connection_gets_what_it_missed_then_each_edit_once(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let id = deck(&pool, board, maya.id, 1).await;
    let (first, one) = edit(&app, board, id, |value| retype(value, "a")).await;
    let (second, two) = edit(&app, board, id, |value| retype(value, "ab")).await;

    let mut stream = DocStream::new(state.clone(), maya.id);
    // The device has the first edit.
    let opened = stream.set(vec![DocAt { board, id, head: one }]).await;
    assert_eq!(opened, FromGateway::Opened { docs: vec![id] });
    assert!(state.bus.is_open(id));
    assert_eq!(edits_of(&sent(&mut stream), id), [(two, second.clone())]);

    // The next as it's made; one heard again (or from before) goes once.
    let (third, three) = edit(&app, board, id, |value| retype(value, "abc")).await;
    assert!(stream.heard(&Notice::Edit { doc: id, seq: three, edit: third.clone().into() }).await);
    assert!(stream.heard(&Notice::Edit { doc: id, seq: two, edit: second.into() }).await);
    assert!(stream.heard(&Notice::Edit { doc: id, seq: three, edit: third.clone().into() }).await);
    assert_eq!(edits_of(&sent(&mut stream), id), [(three, third)]);
    let _ = first;

    // Asked again, already open: it goes on from where it is, not again.
    stream.set(vec![DocAt { board, id, head: one }]).await;
    assert!(sent(&mut stream).is_empty());

    // Closed: no more, and off the bus once nobody here has it.
    assert_eq!(stream.set(vec![]).await, FromGateway::Opened { docs: vec![] });
    assert!(!state.bus.is_open(id));
    assert!(stream.heard(&Notice::Edit { doc: id, seq: three + 1, edit: vec![1].into() }).await);
    assert!(sent(&mut stream).is_empty());
}

#[sqlx::test]
async fn a_document_you_dont_see_isnt_opened(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let ana = user(&pool, "ana").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let shared = deck(&pool, board, maya.id, 1).await;
    let diary = db::spaces::create(&pool, board, SpaceKind::Study, "Diary", None, maya.id, true).await.unwrap().id;
    let private = deck_in(&pool, board, diary, maya.id, 1).await;
    let elsewhere = board_with(&pool, ana.id, &[]).await;
    let theirs = deck(&pool, elsewhere, ana.id, 1).await;

    let mut stream = DocStream::new(state.clone(), jonah.id);
    let opened = stream
        .set(vec![
            DocAt { board, id: shared, head: 0 },
            DocAt { board, id: private, head: 0 },
            // Named under a board it's not on, or one they're not on.
            DocAt { board, id: theirs, head: 0 },
            DocAt { board: elsewhere, id: theirs, head: 0 },
        ])
        .await;
    assert_eq!(opened, FromGateway::Opened { docs: vec![shared] });
    assert!(!state.bus.is_open(private) && !state.bus.is_open(theirs));
}

#[sqlx::test]
async fn a_big_edit_goes_in_parts_and_one_folded_away_says_fetch_it(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let id = deck(&pool, board, maya.id, 1).await;

    let mut stream = DocStream::new(state.clone(), maya.id);
    stream.set(vec![DocAt { board, id, head: 0 }]).await;
    let pasted = vec![7u8; EDIT_CHUNK_BYTES * 2 + 10];
    assert!(stream.heard(&Notice::Edit { doc: id, seq: 1, edit: pasted.clone().into() }).await);
    let out = sent(&mut stream);
    assert_eq!(out.len(), 3);
    assert!(matches!(out[2], FromGateway::EditChunk { part: 2, parts: 3, .. }));
    assert_eq!(edits_of(&out, id), [(1, pasted)]);

    // Its edits folded into the snapshot since the device's: fetched as
    // before.
    let mut late = DocStream::new(state.clone(), maya.id);
    edit(&app, board, id, |value| retype(value, "a")).await;
    edit(&app, board, id, |value| retype(value, "ab")).await;
    sqlx::query!("UPDATE space_docs SET folded = head WHERE id = $1", id).execute(&pool).await.unwrap();
    sqlx::query!("DELETE FROM space_doc_edits WHERE doc_id = $1", id).execute(&pool).await.unwrap();
    late.set(vec![DocAt { board, id, head: 0 }]).await;
    assert_eq!(sent(&mut late), [FromGateway::Behind { board, doc: id }]);

    // An edit the bus couldn't read: the same.
    assert!(late.heard(&Notice::Missed { doc: id }).await);
    assert_eq!(sent(&mut late), [FromGateway::Behind { board, doc: id }]);
}
