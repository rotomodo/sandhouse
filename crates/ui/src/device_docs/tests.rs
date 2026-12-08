use loro::ExportMode;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Bin, Board, Held, index::Entry};
use models::{
    collab::Bytes,
    space_doc::{self, DocState, Kind},
    study::DECK,
    sync::{BoardDocs, DocMeta, DocPlace, NewDoc, OpenedDocs, Pushed},
};

fn deck(title: &str, fronts: &[&str]) -> Value {
    let cards: Vec<Value> = fronts.iter().map(|front| json!({ "front": front, "back": "b" })).collect();
    json!({ "title": title, "cards": cards })
}

fn meta(id: Uuid, space: Uuid, head: i64) -> DocMeta {
    DocMeta {
        id,
        space,
        parent: None,
        kind: DECK.name().to_owned(),
        title: "Verbs".into(),
        summary: json!({}),
        size: 0,
        position: 0,
        trashed_at: None,
        head,
        updated_at: chrono::Utc::now(),
        created_by: None,
        updated_by: None,
        trashed_by: None,
        others_edited: false,
        number: None,
    }
}

/// The server's copy of a deck, and its state as a pull brings it.
fn on_server(title: &str, fronts: &[&str], head: i64) -> (loro::LoroDoc, DocState) {
    let doc = space_doc::new_doc();
    let value = DECK.parse({
        let mut value = deck(title, fronts);
        space_doc::fill_ids(DECK.shape(), &mut value);
        value
    });
    space_doc::write(&doc, DECK.shape(), &value.unwrap()).unwrap();
    let snapshot = Bytes(doc.export(ExportMode::Snapshot).unwrap());
    (doc, DocState { snapshot: Some(snapshot), edits: Vec::new(), head })
}

fn new_deck(space: Uuid) -> NewDoc {
    NewDoc { space, parent: None, kind: DECK.name().to_owned() }
}

/// `value` with one more card, the others keeping their ids.
fn with_card(mut value: Value, front: &str) -> Value {
    value["cards"].as_array_mut().unwrap().push(json!({ "front": front, "back": "b" }));
    value
}

#[test]
fn a_document_made_here_goes_up_whole_then_only_whats_new() {
    let mut board = Board::default();
    let (space, id) = (Uuid::new_v4(), Uuid::new_v4());
    board.create(id, new_deck(space), &DECK, &deck("Verbs", &["a"])).unwrap();
    assert_eq!((board.metas[0].title.as_str(), board.metas[0].size), ("Verbs", 1));
    assert!(board.held[&id].unsent() && board.dirty);

    let out = board.outgoing();
    assert_eq!(out.len(), 1);
    assert!(out[0].0.new.is_some(), "says where it goes");
    let server = space_doc::new_doc();
    server.import(&out[0].0.edit.0).unwrap();
    assert_eq!(space_doc::read(&server), board.held[&id].value);
    board.pushed(&out, vec![Pushed::Kept { head: 0 }]);
    assert!(!board.held[&id].unsent());
    assert!(board.outgoing().is_empty());

    // Changed since: only that goes, and it lands on the server's copy.
    let value = with_card(board.held[&id].value.clone(), "b");
    board.write(id, &value).unwrap();
    assert!(board.held[&id].unsent());
    assert_eq!(board.metas[0].size, 2, "the list follows");
    let out = board.outgoing();
    assert!(out[0].0.new.is_none());
    server.import(&out[0].0.edit.0).unwrap();
    assert_eq!(space_doc::read(&server), board.held[&id].value);
    board.pushed(&out, vec![Pushed::Kept { head: 1 }]);
    assert!(!board.held[&id].unsent());
}

#[test]
fn writes_keep_to_the_kinds_rules() {
    let mut board = Board::default();
    let id = Uuid::new_v4();
    board.create(id, new_deck(Uuid::new_v4()), &DECK, &deck("Verbs", &[])).unwrap();
    let before = board.held[&id].value.clone();
    assert!(board.write(id, &deck(" ", &[])).is_err(), "a deck needs a title");
    assert!(board.write(id, &json!({ "title": "x", "colour": "red" })).is_err());
    assert_eq!(board.held[&id].value, before);
    assert!(board.write(Uuid::new_v4(), &before).is_err(), "not here");
}

#[test]
fn a_pull_takes_in_contents_and_lists_and_says_when_nothing_changed() {
    let mut board = Board::default();
    let (space, id) = (Uuid::new_v4(), Uuid::new_v4());
    let (server, state) = on_server("Verbs", &["a"], 3);
    let listed = meta(id, space, 3);
    let pulled = BoardDocs { docs: vec![listed.clone()], states: vec![(id, state)], more: false };
    assert!(board.apply(pulled));
    assert!(board.listed);
    let held: &Held = &board.held[&id];
    assert_eq!(held.value, space_doc::read(&server));
    assert_eq!(held.head, Some(3));
    assert!(!held.unsent(), "what came from the server isn't unsent");

    let again = BoardDocs { docs: vec![listed], states: Vec::new(), more: false };
    assert!(!board.apply(again), "nothing new");

    // Edits since, taken in twice: no harm.
    let from = server.oplog_vv();
    let mut value = with_card(space_doc::read(&server), "b");
    space_doc::fill_ids(DECK.shape(), &mut value);
    space_doc::write(&server, DECK.shape(), &DECK.parse(value).unwrap()).unwrap();
    let edit = Bytes(server.export(ExportMode::updates(&from)).unwrap());
    for _ in 0..2 {
        let state = DocState { snapshot: None, edits: vec![edit.clone()], head: 4 };
        let pulled = BoardDocs { docs: vec![meta(id, space, 4)], states: vec![(id, state)], more: false };
        assert!(board.apply(pulled));
    }
    assert_eq!(board.held[&id].value, space_doc::read(&server));
}

#[test]
fn whats_gone_from_the_server_goes_but_whats_made_here_stays() {
    let mut board = Board::default();
    let (space, pulled_id, made) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (_, state) = on_server("Verbs", &["a"], 1);
    board.apply(BoardDocs { docs: vec![meta(pulled_id, space, 1)], states: vec![(pulled_id, state)], more: false });
    board.create(made, new_deck(space), &DECK, &deck("Mine", &[])).unwrap();

    assert!(board.apply(BoardDocs { docs: Vec::new(), states: Vec::new(), more: false }));
    assert!(!board.held.contains_key(&pulled_id));
    assert!(board.held.contains_key(&made));
    let listed: Vec<Uuid> = board.metas.iter().map(|meta| meta.id).collect();
    assert_eq!(listed, [made]);
}

#[test]
fn a_refused_document_is_dropped_and_loaded_again() {
    let mut board = Board::default();
    let (space, id, made) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (_, state) = on_server("Verbs", &["a"], 1);
    board.apply(BoardDocs { docs: vec![meta(id, space, 1)], states: vec![(id, state)], more: false });
    board.create(made, new_deck(space), &DECK, &deck("Mine", &[])).unwrap();
    let value = with_card(board.held[&id].value.clone(), "b");
    board.write(id, &value).unwrap();

    let mut out = board.outgoing();
    out.sort_by_key(|(doc, _, _)| doc.id != id);
    board.pushed(&out, vec![Pushed::Refused("no".into()), Pushed::Gone]);
    assert!(board.held.is_empty());
    assert!(board.relist, "the list pulled again at once");
    let listed: Vec<Uuid> = board.metas.iter().map(|meta| meta.id).collect();
    assert_eq!(listed, [id], "one made here and refused is gone from the list too");
}

#[test]
fn a_document_opened_alone_joins_the_list_without_the_rest() {
    let mut board = Board::default();
    let space = Uuid::new_v4();
    let (listed, opened) = (Uuid::new_v4(), Uuid::new_v4());
    board.apply(BoardDocs { docs: vec![meta(listed, space, 0)], states: Vec::new(), more: false });
    board.open(opened);

    let (_, state) = on_server("Opened", &["a"], 1);
    assert!(board.take_opened(OpenedDocs { docs: vec![meta(opened, space, 1)], states: vec![(opened, state)] }));
    let ids: Vec<Uuid> = board.metas.iter().map(|meta| meta.id).collect();
    assert_eq!(ids, [listed, opened], "beside what was listed, not in place of it");
    assert_eq!(board.held[&opened].value["title"], "Opened");
    assert_eq!(board.held[&opened].head, Some(1));
    // The next list has it in its place; nothing's lost.
    board.apply(BoardDocs {
        docs: vec![meta(opened, space, 1), meta(listed, space, 0)],
        states: Vec::new(),
        more: false,
    });
    assert!(board.held.contains_key(&opened));
}

#[test]
fn opening_a_document_not_here_asks_for_it() {
    let mut board = Board::default();
    let id = Uuid::new_v4();
    board.open(id);
    board.open(id);
    assert!(board.wanted);
    board.close(id);
    assert_eq!(board.open.get(&id), Some(&1));
    board.close(id);
    assert!(board.open.is_empty());
}

#[test]
fn a_page_made_in_a_new_folder_goes_up_after_it() {
    use models::{folder::FOLDER, page::PAGE};
    let mut board = Board::default();
    let (space, folder, page) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let new = |parent, kind: &dyn Kind| NewDoc { space, parent, kind: kind.name().to_owned() };
    board.create(folder, new(None, &FOLDER), &FOLDER, &json!({ "title": "Plans" })).unwrap();
    board.create(page, new(Some(folder), &PAGE), &PAGE, &json!({ "title": "Q1", "body": "" })).unwrap();

    // The server checks a new page's folder, so the folder goes first.
    let out = board.outgoing();
    assert_eq!(out.iter().map(|(doc, _, _)| doc.id).collect::<Vec<_>>(), [folder]);
    board.pushed(&out, vec![Pushed::Kept { head: 0 }]);
    let out = board.outgoing();
    assert_eq!(out.iter().map(|(doc, _, _)| doc.id).collect::<Vec<_>>(), [page]);
    assert_eq!(out[0].0.new.as_ref().and_then(|new| new.parent), Some(folder));
}

#[test]
fn edits_merged_in_from_a_fork_are_unsent_too() {
    use models::page::PAGE;
    let mut board = Board::default();
    let (space, id) = (Uuid::new_v4(), Uuid::new_v4());
    let new = NewDoc { space, parent: None, kind: PAGE.name().to_owned() };
    board.create(id, new, &PAGE, &json!({ "title": "T", "body": "One\n" })).unwrap();
    let out = board.outgoing();
    let server = space_doc::new_doc();
    server.import(&out[0].0.edit.0).unwrap();
    board.pushed(&out, vec![Pushed::Kept { head: 0 }]);
    assert!(!board.held[&id].unsent());

    // A text editor typing into an older version: a fork, another peer.
    let doc = &board.held[&id].doc;
    let fork = doc.fork();
    let from = fork.oplog_vv();
    let body = models::collab::find_text(&fork, models::collab::TextAt::Field("body")).unwrap();
    models::collab::edit_text(&body, "One\nTwo\n");
    fork.commit();
    doc.import(&fork.export(ExportMode::updates(&from)).unwrap()).unwrap();
    assert!(board.held[&id].unsent(), "the fork's peer isn't the server's");
    let out = board.outgoing();
    server.import(&out[0].0.edit.0).unwrap();
    assert_eq!(space_doc::read(&server)["body"], "One\nTwo\n");
}

/// Bytes as the website keeps them: in the entry.
fn inline(entry: &Entry) -> Option<Vec<u8>> {
    entry.doc.as_ref().map(|doc| doc.0.clone())
}

/// The website keeps what's unsent in the browser's storage, and a tab
/// opened later sends it.
#[test]
fn whats_unsent_is_kept_and_sent_from_a_tab_opened_later() {
    let mut board = Board::default();
    let (space, pulled, clean, made) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (server, state) = on_server("Verbs", &["a"], 1);
    let (_, clean_state) = on_server("Nouns", &["a"], 1);
    let docs = vec![meta(pulled, space, 1), meta(clean, space, 1)];
    board.apply(BoardDocs { docs, states: vec![(pulled, state), (clean, clean_state)], more: false });
    board.write(pulled, &with_card(board.held[&pulled].value.clone(), "b")).unwrap();
    board.create(made, new_deck(space), &DECK, &deck("Mine", &["x"])).unwrap();

    let json = serde_json::to_string(&board.index(false)).unwrap();
    let mut ids: Vec<Uuid> = board.held.keys().copied().filter(|id| *id != clean).collect();
    ids.sort();
    assert!(!json.contains(&clean.to_string()), "only what's unsent");

    // The tab closed; another opens the board.
    let mut later = Board::default();
    later.restore(serde_json::from_str(&json).unwrap(), inline);
    assert_eq!(later.held[&pulled].value, board.held[&pulled].value);
    assert_eq!(later.held[&pulled].head, Some(1));
    assert!(later.metas.iter().any(|meta| meta.id == made), "made here, so listed here");
    let mut out = later.outgoing();
    out.sort_by_key(|(doc, _, _)| doc.id);
    assert_eq!(out.iter().map(|(doc, _, _)| doc.id).collect::<Vec<_>>(), ids);
    let edit = &out.iter().find(|(doc, _, _)| doc.id == pulled).unwrap().0.edit;
    server.import(&edit.0).unwrap();
    assert_eq!(space_doc::read(&server), board.held[&pulled].value, "only the edit goes, onto the server's");

    // Taken in again where it's here already: nothing changes.
    let before = later.held[&pulled].value.clone();
    later.restore(serde_json::from_str(&json).unwrap(), inline);
    assert_eq!(later.held[&pulled].value, before);
    assert_eq!(later.metas.iter().filter(|meta| meta.id == made).count(), 1);

    // Once it's all sent, nothing's left to keep.
    let out = later.outgoing();
    later.pushed(&out, vec![Pushed::Kept { head: 2 }; out.len()]);
    let left = later.index(false);
    assert!(left.held.is_empty() && left.pending.is_empty());
}

/// The apps keep everything, each document's bytes apart, and read it
/// back as it was.
#[test]
fn the_apps_keep_every_document_and_read_it_back() {
    use models::folder::FOLDER;
    let mut board = Board::default();
    let (space, pulled, folder, made) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (_, state) = on_server("Verbs", &["a"], 1);
    let mut shelf = meta(folder, space, 0);
    shelf.kind = FOLDER.name().to_owned();
    board.apply(BoardDocs { docs: vec![meta(pulled, space, 1), shelf], states: vec![(pulled, state)], more: false });
    board.create(made, new_deck(space), &DECK, &deck("Mine", &["x"])).unwrap();
    board.pend(pulled, |pending| pending.place = Some(DocPlace { space: None, parent: Some(folder), before: None }));

    let index = board.index(true);
    assert!(index.held.iter().all(|entry| entry.doc.is_none()), "bytes kept apart");
    let files: std::collections::HashMap<Uuid, Vec<u8>> =
        board.held.iter().map(|(id, held)| (*id, held.doc.export(ExportMode::Snapshot).unwrap())).collect();
    let json = serde_json::to_string(&index).unwrap();
    let mut back = Board::default();
    back.restore(serde_json::from_str(&json).unwrap(), |entry| files.get(&entry.id).cloned());
    assert_eq!(back.metas, board.metas, "every list entry, the move shown");
    assert_eq!(back.pending, board.pending);
    for (id, held) in &board.held {
        let kept = &back.held[id];
        assert_eq!((&kept.value, kept.head, kept.unsent()), (&held.value, held.head, held.unsent()));
    }
}

#[test]
fn a_move_shows_at_once_stays_over_pulls_and_goes_with_the_next_push() {
    use models::folder::FOLDER;
    let mut board = Board::default();
    let (space, deck, folder) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (_, state) = on_server("Verbs", &["a"], 1);
    let mut shelf = meta(folder, space, 0);
    shelf.kind = FOLDER.name().to_owned();
    let listed = vec![meta(deck, space, 1), shelf];
    board.apply(BoardDocs { docs: listed.clone(), states: vec![(deck, state)], more: false });

    board.pend(deck, |pending| pending.place = Some(DocPlace { space: None, parent: Some(folder), before: None }));
    assert_eq!(board.metas[0].parent, Some(folder), "shown at once");
    assert!(board.dirty);
    // A pull from before the server had it doesn't put it back.
    board.apply(BoardDocs { docs: listed.clone(), states: Vec::new(), more: false });
    assert_eq!(board.metas.iter().find(|meta| meta.id == deck).unwrap().parent, Some(folder));

    let out = board.outgoing();
    assert_eq!(out.len(), 1);
    assert!(out[0].0.edit.0.is_empty(), "nothing else changed");
    assert_eq!(out[0].0.place, Some(DocPlace { space: None, parent: Some(folder), before: None }));
    board.pushed(&out, vec![Pushed::Kept { head: 1 }]);
    assert!(board.pending.is_empty());
    assert!(board.outgoing().is_empty());
}

#[test]
fn the_trash_goes_with_what_is_under_it_and_a_refused_one_comes_back() {
    use models::folder::FOLDER;
    let mut board = Board::default();
    let (space, folder, deck) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut shelf = meta(folder, space, 0);
    shelf.kind = FOLDER.name().to_owned();
    let mut inside = meta(deck, space, 0);
    inside.parent = Some(folder);
    let listed = vec![shelf, inside];
    board.apply(BoardDocs { docs: listed.clone(), states: Vec::new(), more: false });

    board.pend(folder, |pending| pending.bin = Some(Bin::Trashed(chrono::Utc::now())));
    assert!(board.metas.iter().all(|meta| meta.trashed_at.is_some()), "with what's in it");
    let out = board.outgoing();
    assert_eq!(out[0].0.trash, Some(true));
    board.pushed(&out, vec![Pushed::Unmoved { head: 0, why: "no".into() }]);
    assert!(board.pending.is_empty() && board.relist);
    board.apply(BoardDocs { docs: listed, states: Vec::new(), more: false });
    assert!(board.metas.iter().all(|meta| meta.trashed_at.is_none()), "as the server has it");
}

#[test]
fn putting_back_brings_what_went_in_with_it() {
    let mut board = Board::default();
    let (space, top, under, apart) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (then, before) = (chrono::Utc::now(), chrono::Utc::now() - chrono::Duration::hours(1));
    let mut docs = vec![meta(top, space, 0), meta(under, space, 0), meta(apart, space, 0)];
    docs[0].trashed_at = Some(then);
    docs[1].parent = Some(top);
    docs[1].trashed_at = Some(then);
    docs[2].parent = Some(top);
    docs[2].trashed_at = Some(before);
    board.apply(BoardDocs { docs, states: Vec::new(), more: false });

    board.pend(top, |pending| pending.bin = Some(Bin::Restored));
    let trashed: Vec<bool> = board.metas.iter().map(|meta| meta.trashed_at.is_some()).collect();
    assert_eq!(trashed, [false, false, true], "not what went in apart");
    assert_eq!(board.outgoing()[0].0.trash, Some(false));
}

#[test]
fn a_move_of_one_made_here_waits_for_it_to_go_up() {
    use models::folder::FOLDER;
    let mut board = Board::default();
    let (space, folder, deck) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let new = |kind: &dyn Kind| NewDoc { space, parent: None, kind: kind.name().to_owned() };
    board.create(folder, new(&FOLDER), &FOLDER, &json!({ "title": "Shelf" })).unwrap();
    board.create(deck, new(&DECK), &DECK, &deck_value()).unwrap();
    board.pend(deck, |pending| pending.place = Some(DocPlace { space: None, parent: Some(folder), before: None }));

    let out = board.outgoing();
    assert_eq!(out.len(), 2);
    assert!(out.iter().all(|(doc, _, _)| doc.place.is_none()), "made first");
    board.pushed(&out, vec![Pushed::Kept { head: 0 }, Pushed::Kept { head: 0 }]);
    let out = board.outgoing();
    assert_eq!(
        out.iter().map(|(doc, _, _)| (doc.id, doc.place.map(|to| to.parent))).collect::<Vec<_>>(),
        [(deck, Some(Some(folder)))]
    );
}

fn deck_value() -> Value {
    deck("Verbs", &["a"])
}

/// A tab takes in what a closed tab kept on the same board: its edits to
/// a document open here too, its new ones, and its moves, but not over
/// one made here.
#[test]
fn a_tab_takes_in_what_a_closed_tab_kept() {
    let (space, both, made, mine) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (_, state) = on_server("Verbs", &["a"], 1);
    let (_, mine_state) = on_server("Nouns", &["a"], 1);
    let tab = || {
        let mut board = Board::default();
        let states = vec![(both, state.clone()), (mine, mine_state.clone())];
        board.apply(BoardDocs { docs: vec![meta(both, space, 1), meta(mine, space, 1)], states, more: false });
        board
    };
    let (mut closed, mut open) = (tab(), tab());
    // The closed tab changed the shared deck, made one, and put both in the
    // trash; this one put one back out of it meanwhile.
    closed.write(both, &with_card(closed.held[&both].value.clone(), "b")).unwrap();
    closed.create(made, new_deck(space), &DECK, &deck("Mine", &["x"])).unwrap();
    closed.pend(both, |pending| pending.bin = Some(Bin::Trashed(chrono::Utc::now())));
    closed.pend(mine, |pending| pending.bin = Some(Bin::Trashed(chrono::Utc::now())));
    open.pend(mine, |pending| pending.bin = Some(Bin::Restored));
    let json = serde_json::to_string(&closed.index(false)).unwrap();

    open.restore(serde_json::from_str(&json).unwrap(), inline);
    assert_eq!(open.held[&both].value, closed.held[&both].value, "its edit taken in");
    assert_eq!(open.metas.iter().find(|meta| meta.id == both).unwrap().size, 2, "and listed");
    assert!(open.held.contains_key(&made));
    assert!(open.metas.iter().find(|meta| meta.id == both).unwrap().trashed_at.is_some(), "its trash shown");
    assert_eq!(open.pending[&mine].bin, Some(Bin::Restored), "not over this tab's own");

    // All of it goes from here.
    let out = open.outgoing();
    assert!(out.iter().any(|(doc, _, _)| doc.id == both && doc.trash == Some(true) && !doc.edit.0.is_empty()));
    assert!(out.iter().any(|(doc, _, _)| doc.id == made && doc.new.is_some()));
    assert!(out.iter().any(|(doc, _, _)| doc.id == mine && doc.trash == Some(false)));
}

/// What the server's copy adds when a card's put on it, as edit `seq`:
/// what the gateway would bring.
fn server_adds(server: &loro::LoroDoc, front: &str, seq: i64) -> models::gateway::SeqEdit {
    let before = server.oplog_vv();
    let mut value = with_card(space_doc::read(server), front);
    space_doc::fill_ids(DECK.shape(), &mut value);
    space_doc::write(server, DECK.shape(), &DECK.parse(value).unwrap()).unwrap();
    models::gateway::SeqEdit { seq, edit: Bytes(server.export(ExportMode::updates(&before)).unwrap()) }
}

#[test]
fn others_edits_from_the_gateway_go_in_in_order_and_a_gap_fetches_it() {
    let mut board = Board::default();
    let (space, id) = (Uuid::new_v4(), Uuid::new_v4());
    let (server, state) = on_server("Verbs", &["a"], 4);
    board.apply(BoardDocs { docs: vec![meta(id, space, 4)], states: vec![(id, state)], more: false });
    board.open(id);
    let fronts = |board: &Board| board.held[&id].value["cards"].as_array().unwrap().len();

    // The next edit: in, and its list entry with it, with nothing to send.
    let fifth = server_adds(&server, "b", 5);
    assert!(board.take_edits(id, vec![fifth.clone()]));
    assert_eq!((board.held[&id].head, fronts(&board), board.metas[0].size), (Some(5), 2, 2));
    assert!(!board.held[&id].unsent() && !board.dirty);

    // Heard again (or already pulled): skipped.
    assert!(!board.take_edits(id, vec![fifth]));
    assert_eq!(fronts(&board), 2);

    // One missed: what came after isn't taken; it's fetched instead.
    let _sixth = server_adds(&server, "c", 6);
    let seventh = server_adds(&server, "d", 7);
    assert!(!board.take_edits(id, vec![seventh]));
    assert_eq!((board.held[&id].head, fronts(&board)), (Some(5), 2));
    assert!(board.behind.contains(&id) && board.wanted);

    // Not open, or not here: nothing (it comes whole when opened).
    let other = Uuid::new_v4();
    assert!(!board.take_edits(other, vec![server_adds(&server, "e", 8)]));
}

#[test]
fn a_move_into_another_space_takes_what_is_under_it() {
    let mut board = Board::default();
    let (here, there) = (Uuid::new_v4(), Uuid::new_v4());
    let (top, under, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut docs = vec![meta(top, here, 0), meta(under, here, 0), meta(other, there, 0)];
    docs[1].parent = Some(top);
    board.apply(BoardDocs { docs, states: Vec::new(), more: false });

    board.pend(top, |pending| pending.place = Some(DocPlace { space: Some(there), parent: None, before: Some(other) }));
    let at = |id| board.metas.iter().find(|meta| meta.id == id).map(|meta| (meta.space, meta.parent, meta.position));
    assert_eq!(at(top), Some((there, None, 0)));
    assert_eq!(at(other), Some((there, None, 1)));
    assert_eq!(at(under), Some((there, Some(top), 0)), "with it");
    assert_eq!(board.outgoing()[0].0.place.and_then(|to| to.space), Some(there));
}

#[test]
fn a_move_into_another_space_and_what_is_made_under_it_take_turns() {
    let mut board = Board::default();
    let (here, there) = (Uuid::new_v4(), Uuid::new_v4());
    let (top, made_before, made_after) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    board.apply(BoardDocs { docs: vec![meta(top, here, 1)], states: Vec::new(), more: false });
    let new = |space| NewDoc { space, parent: Some(top), kind: DECK.name().to_owned() };
    board.create(made_before, new(here), &DECK, &deck_value()).unwrap();
    board.pend(top, |pending| pending.place = Some(DocPlace { space: Some(there), parent: None, before: None }));
    board.create(made_after, new(there), &DECK, &deck_value()).unwrap();
    let sent = |out: &[(models::sync::PushDoc, loro::VersionVector, super::Pending)]| {
        out.iter().map(|(doc, _, _)| (doc.id, doc.place.and_then(|to| to.space))).collect::<Vec<_>>()
    };

    // Made before the move, where the server has its parent: made first.
    let out = board.outgoing();
    assert_eq!(sent(&out), [(made_before, None)]);
    board.pushed(&out, vec![Pushed::Kept { head: 0 }]);
    // Then the move, which takes it along.
    let out = board.outgoing();
    assert_eq!(sent(&out), [(top, Some(there))]);
    board.pushed(&out, vec![Pushed::Kept { head: 1 }]);
    // Made after it, in the space it went to: once it's there.
    let out = board.outgoing();
    assert_eq!(sent(&out), [(made_after, None)]);
}
