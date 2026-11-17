use loro::{ExportMode, LoroDoc, LoroText};
use serde_json::{Value, json};

use super::*;

// A deck, roughly: live text, a list matched by id, an optional drawing
// holding a list of its own, and plain values.
static SHAPE_ITEM: Shape = Shape { fields: &[("text", Field::Text { max: 100 })] };
static DRAWING: Shape = Shape { fields: &[("shapes", Field::List { id: "id", max: 50, item: &SHAPE_ITEM })] };
static CARD: Shape = Shape {
    fields: &[
        ("front", Field::Text { max: 20 }),
        ("back", Field::Text { max: 20 }),
        ("drawing", Field::Object(&DRAWING)),
    ],
};
static DECK: Shape =
    Shape { fields: &[("title", Field::Text { max: 30 }), ("cards", Field::List { id: "id", max: 4, item: &CARD })] };

fn deck() -> Value {
    json!({
        "title": "Cells",
        "color": "green",
        "cards": [
            { "id": "c1", "front": "What is ATP?", "back": "Energy", "drawing": null },
            { "id": "c2", "front": "Nucleus?", "back": "Holds DNA",
              "drawing": { "shapes": [{ "id": "s1", "text": "DNA", "x": 1.5, "y": 2 }] } },
            { "id": "c3", "front": "Ribosome?", "back": "Makes proteins" },
        ],
    })
}

/// `deck()` as reading it back gives it: no null keys.
fn tidy(mut value: Value) -> Value {
    fn strip(value: &mut Value) {
        match value {
            Value::Object(object) => {
                object.retain(|_, value| !value.is_null());
                object.values_mut().for_each(strip);
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut value);
    value
}

fn written(value: &Value) -> LoroDoc {
    let doc = new_doc();
    check_value(&DECK, value).unwrap();
    write(&doc, &DECK, value).unwrap();
    doc
}

fn sync(a: &LoroDoc, b: &LoroDoc) {
    b.import(&a.export(ExportMode::updates(&b.oplog_vv())).unwrap()).unwrap();
    a.import(&b.export(ExportMode::updates(&a.oplog_vv())).unwrap()).unwrap();
}

fn card_text(doc: &LoroDoc, id: &str, side: &str) -> String {
    let cards = read(doc)["cards"].as_array().unwrap().clone();
    let card = cards.iter().find(|card| card["id"] == id).unwrap();
    card[side].as_str().unwrap().to_owned()
}

fn ids(doc: &LoroDoc) -> Vec<String> {
    read(doc)["cards"].as_array().unwrap().iter().map(|card| card["id"].as_str().unwrap().to_owned()).collect()
}

/// Edits the live text at a card's side, as someone typing in the app.
fn type_into(doc: &LoroDoc, index: usize, side: &str, at_end: &str) {
    let cards = doc.get_map(ROOT).get("cards").unwrap().into_container().unwrap().into_movable_list().unwrap();
    let card = cards.get(index).unwrap().into_container().unwrap().into_map().unwrap();
    let text = card.get(side).unwrap().into_container().unwrap().into_text().unwrap();
    text.insert(text.len_unicode(), at_end).unwrap();
    doc.commit();
}

#[test]
fn reads_back_what_was_written() {
    let doc = written(&deck());
    assert_eq!(read(&doc), tidy(deck()));
    check_shape(&doc, &DECK).unwrap();
}

#[test]
fn writing_the_same_again_changes_nothing() {
    let doc = written(&deck());
    let ops = doc.len_ops();
    write(&doc, &DECK, &deck()).unwrap();
    assert_eq!(doc.len_ops(), ops);
}

#[test]
fn a_text_change_is_an_edit_not_a_replacement() {
    let doc = written(&deck());
    let ops = doc.len_ops();
    let mut changed = deck();
    changed["cards"][0]["back"] = json!("Energy money");
    write(&doc, &DECK, &changed).unwrap();
    assert_eq!(card_text(&doc, "c1", "back"), "Energy money");
    // " money" typed in, not the whole text again.
    assert_eq!(doc.len_ops() - ops, " money".len());
}

#[test]
fn moves_adds_and_removes_by_id() {
    let doc = written(&deck());
    let mut changed = deck();
    let cards = changed["cards"].as_array_mut().unwrap();
    cards.remove(1);
    cards.reverse();
    cards.push(json!({ "id": "c4", "front": "Membrane?", "back": "Wall" }));
    write(&doc, &DECK, &changed).unwrap();
    assert_eq!(ids(&doc), ["c3", "c1", "c4"]);
    assert_eq!(read(&doc), tidy(changed));
}

#[test]
fn a_stale_write_keeps_what_others_changed_since() {
    let doc = written(&deck());
    // An agent reads...
    let base = parse_version(&version(&doc)).unwrap();
    let mut agents = deck();
    // ...Ana fixes a card in the app...
    type_into(&doc, 0, "back", " (ATP)");
    // ...and the agent writes back what it read, plus a card of its own.
    agents["cards"].as_array_mut().unwrap().push(json!({ "id": "c9", "front": "New", "back": "Card" }));
    write_at(&doc, &base, &DECK, &agents).unwrap();
    assert_eq!(card_text(&doc, "c1", "back"), "Energy (ATP)");
    assert_eq!(ids(&doc), ["c1", "c2", "c3", "c9"]);
}

#[test]
fn a_stale_write_and_a_live_edit_of_one_text_both_stay() {
    let doc = written(&deck());
    let base = parse_version(&version(&doc)).unwrap();
    type_into(&doc, 0, "front", " Explain.");
    let mut agents = deck();
    agents["cards"][0]["front"] = json!("Q: What is ATP?");
    write_at(&doc, &base, &DECK, &agents).unwrap();
    assert_eq!(card_text(&doc, "c1", "front"), "Q: What is ATP? Explain.");
}

#[test]
fn a_move_and_an_edit_made_apart_both_stay() {
    let ana = written(&deck());
    let ben = ana.fork();
    // Ana moves c3 to the top by writing the reordered deck.
    let mut moved = deck();
    let cards = moved["cards"].as_array_mut().unwrap();
    let last = cards.pop().unwrap();
    cards.insert(0, last);
    write(&ana, &DECK, &moved).unwrap();
    // Ben, offline, edits c3 where he has it.
    type_into(&ben, 2, "back", " in the cytoplasm");
    sync(&ana, &ben);
    assert_eq!(ids(&ana), ["c3", "c1", "c2"]);
    assert_eq!(card_text(&ana, "c3", "back"), "Makes proteins in the cytoplasm");
    assert_eq!(read(&ana), read(&ben));
}

#[test]
fn two_new_decks_made_apart_keep_both_sides_cards() {
    let ana = new_doc();
    let ben = new_doc();
    write(&ana, &DECK, &json!({ "title": "Cells", "cards": [{ "id": "a1", "front": "A", "back": "a" }] })).unwrap();
    write(&ben, &DECK, &json!({ "title": "Cells", "cards": [{ "id": "b1", "front": "B", "back": "b" }] })).unwrap();
    sync(&ana, &ben);
    let mut both = ids(&ana);
    both.sort();
    assert_eq!(both, ["a1", "b1"]);
    assert_eq!(read(&ana), read(&ben));
}

#[test]
fn deleting_beats_editing() {
    let ana = written(&deck());
    let ben = ana.fork();
    let mut fewer = deck();
    fewer["cards"].as_array_mut().unwrap().remove(1);
    write(&ana, &DECK, &fewer).unwrap();
    type_into(&ben, 1, "front", " edited");
    sync(&ana, &ben);
    assert_eq!(ids(&ana), ["c1", "c3"]);
}

#[test]
fn bad_values_are_refused_before_writing() {
    let no_id = json!({ "title": "x", "cards": [{ "front": "a", "back": "b" }] });
    let twice = json!({ "title": "x", "cards": [{ "id": "c", "front": "a" }, { "id": "c", "front": "b" }] });
    let number_text = json!({ "title": 5 });
    let deep = json!({ "cards": [{ "id": "c", "drawing": { "shapes": [{ "text": "no id" }] } }] });
    for bad in [no_id, twice, number_text, deep, json!([])] {
        assert!(check_value(&DECK, &bad).is_err(), "{bad}");
    }
}

#[test]
fn a_plain_value_where_live_text_belongs_is_refused() {
    let doc = written(&deck());
    doc.get_map(ROOT).insert("title", "not live text").unwrap();
    doc.commit();
    assert!(check_shape(&doc, &DECK).is_err());
}

#[test]
fn live_text_where_a_plain_value_belongs_is_refused() {
    let doc = written(&deck());
    doc.get_map(ROOT).insert_container("color", LoroText::new()).unwrap();
    doc.commit();
    assert!(check_shape(&doc, &DECK).is_err());
}

#[test]
fn limits_stop_growth_but_not_shrinking() {
    let long = "x".repeat(25);
    let longer = "x".repeat(26);
    let shorter = "x".repeat(22);
    let at = |front: &str| json!({ "cards": [{ "id": "c1", "front": front }] });
    // Going over: refused.
    assert!(check_limits(&DECK, Some(&at("ok")), &at(&long)).is_err());
    assert!(check_limits(&DECK, None, &at(&long)).is_err());
    // Already over (a merge did it): can't grow, can shrink.
    assert!(check_limits(&DECK, Some(&at(&long)), &at(&longer)).is_err());
    check_limits(&DECK, Some(&at(&long)), &at(&shorter)).unwrap();
    check_limits(&DECK, Some(&at(&long)), &at(&long)).unwrap();
    // Lists too: four is the most.
    let cards = |n: usize| json!({ "cards": (0..n).map(|i| json!({ "id": format!("c{i}") })).collect::<Vec<_>>() });
    check_limits(&DECK, Some(&cards(3)), &cards(4)).unwrap();
    assert!(check_limits(&DECK, Some(&cards(4)), &cards(5)).is_err());
    check_limits(&DECK, Some(&cards(6)), &cards(5)).unwrap();
}

#[test]
fn a_bad_version_is_refused() {
    let doc = written(&deck());
    assert!(parse_version("not a version!").is_err());
    let other = written(&deck());
    let elsewhere = parse_version(&version(&other)).unwrap();
    assert!(write_at(&doc, &elsewhere, &DECK, &deck()).is_err());
}

#[test]
fn saved_and_loaded_it_reads_the_same() {
    let doc = written(&deck());
    let loaded = load(&doc.export(ExportMode::Snapshot).unwrap()).unwrap();
    assert_eq!(read(&loaded), read(&doc));
    assert_ne!(loaded.peer_id(), doc.peer_id());
}

struct TestDeck;

impl Kind for TestDeck {
    fn name(&self) -> &'static str {
        "test_deck"
    }
    fn extension(&self) -> &'static str {
        "tdc"
    }
    fn spaces(&self) -> &'static [crate::space::SpaceKind] {
        &[crate::space::SpaceKind::Study]
    }
    fn shape(&self) -> &'static Shape {
        &DECK
    }
    fn parse(&self, value: Value) -> Result<Value, DocError> {
        Ok(value)
    }
    fn render(&self, value: &Value) -> String {
        value.to_string()
    }
    fn plain_text(&self, _: &Value) -> String {
        String::new()
    }
}

/// What `doc` has that `server` hasn't, as an app sends it.
fn edits_for(server: &LoroDoc, doc: &LoroDoc) -> Vec<u8> {
    doc.export(ExportMode::updates(&server.oplog_vv())).unwrap()
}

#[test]
fn an_apps_edit_is_taken() {
    let server = written(&deck());
    let app = server.fork();
    type_into(&app, 0, "front", "!");
    accept(&server, &TestDeck, &edits_for(&server, &app)).unwrap();
    assert_eq!(card_text(&server, "c1", "front"), "What is ATP?!");
}

#[test]
fn an_edit_taken_twice_changes_nothing() {
    let server = written(&deck());
    let app = server.fork();
    type_into(&app, 0, "front", "!");
    let edit = edits_for(&server, &app);
    accept(&server, &TestDeck, &edit).unwrap();
    accept(&server, &TestDeck, &edit).unwrap();
    assert_eq!(card_text(&server, "c1", "front"), "What is ATP?!");
}

#[test]
fn an_edit_going_over_a_limit_is_refused() {
    let server = written(&deck());
    let app = server.fork();
    type_into(&app, 0, "front", &"x".repeat(10));
    let error = accept(&server, &TestDeck, &edits_for(&server, &app)).unwrap_err();
    assert!(error.0.contains("longer than 20"), "{error}");
}

#[test]
fn an_edit_out_of_shape_is_refused() {
    let server = written(&deck());
    let app = server.fork();
    app.get_map(ROOT).insert("title", 7).unwrap();
    app.commit();
    let error = accept(&server, &TestDeck, &edits_for(&server, &app)).unwrap_err();
    assert!(error.0.contains("right type"), "{error}");
}

#[test]
fn an_edit_missing_what_it_builds_on_is_refused() {
    let server = written(&deck());
    let app = server.fork();
    type_into(&app, 0, "front", "1");
    let vv = app.oplog_vv();
    type_into(&app, 0, "front", "2");
    // The second edit, without the first.
    let second = app.export(ExportMode::updates(&vv)).unwrap();
    let error = accept(&server, &TestDeck, &second).unwrap_err();
    assert!(error.0.contains("hasn't got"), "{error}");
}

#[test]
fn something_that_isnt_an_edit_is_refused() {
    assert!(accept(&written(&deck()), &TestDeck, &[1, 2, 3]).is_err());
}

#[test]
fn two_fine_edits_merging_over_a_limit_are_both_kept() {
    // "What is ATP?" is 12 of the front's 20: two people add 6 each.
    let server = written(&deck());
    let ana = server.fork();
    let ben = server.fork();
    type_into(&ana, 0, "front", " Why?!");
    type_into(&ben, 0, "front", " How?!");
    accept(&server, &TestDeck, &edits_for(&server, &ana)).unwrap();
    accept(&server, &TestDeck, &edits_for(&server, &ben)).unwrap();
    assert_eq!(card_text(&server, "c1", "front").chars().count(), 24);
    // Now over: adding is refused, trimming is fine.
    let more = server.fork();
    type_into(&more, 0, "front", "?");
    let error = accept(&server.fork(), &TestDeck, &edits_for(&server, &more)).unwrap_err();
    assert!(error.0.contains("longer than 20"), "{error}");
    let trim = server.fork();
    let cards = trim.get_map(ROOT).get("cards").unwrap().into_container().unwrap().into_movable_list().unwrap();
    let card = cards.get(0).unwrap().into_container().unwrap().into_map().unwrap();
    card.get("front").unwrap().into_container().unwrap().into_text().unwrap().delete(12, 6).unwrap();
    trim.commit();
    accept(&server, &TestDeck, &edits_for(&server, &trim)).unwrap();
}

#[test]
fn items_without_ids_get_one() {
    let mut value = json!({
        "cards": [
            { "id": "keep", "front": "a" },
            { "front": "b", "drawing": { "shapes": [{ "text": "s" }] } },
        ],
    });
    fill_ids(&DECK, &mut value);
    assert_eq!(value["cards"][0]["id"], "keep");
    let new = value["cards"][1]["id"].as_str().unwrap();
    assert_eq!(new.len(), 8);
    assert!(new.chars().all(|c| c.is_ascii_lowercase() || ('2'..='7').contains(&c)));
    assert!(value["cards"][1]["drawing"]["shapes"][0]["id"].is_string());
    check_value(&DECK, &value).unwrap();
}

#[test]
fn a_real_deck_with_a_drawing_reads_back_as_written() {
    use crate::diagram::{DiagramDoc, Edge, End, Shape as Drawn, ShapeKind};
    use crate::study::{CardFile, DECK, DeckFile};

    let mut box_ = Drawn::new(ShapeKind::Rect, 10.0, 20.5, 100.0, 40.0);
    box_.text = "Mitochondria".into();
    let mut arrow = Edge::new(End::at(0.0, 0.0), End::at(5.0, 7.25));
    arrow.label = "makes ATP".into();
    let deck = DeckFile {
        title: "Cells".into(),
        description: "The parts of a cell".into(),
        cards: vec![
            CardFile {
                id: "c1".into(),
                front: "Powerhouse?".into(),
                back: "".into(),
                front_diagram: None,
                back_diagram: Some(DiagramDoc { shapes: vec![box_], edges: vec![arrow] }),
            },
            CardFile {
                id: "c2".into(),
                front: "Holds DNA?".into(),
                back: "Nucleus".into(),
                front_diagram: None,
                back_diagram: None,
            },
        ],
    };
    let value = DECK.parse(serde_json::to_value(&deck).unwrap()).unwrap();
    let doc = new_doc();
    check_value(DECK.shape(), &value).unwrap();
    write(&doc, DECK.shape(), &value).unwrap();
    check_shape(&doc, DECK.shape()).unwrap();
    // Read back, it parses to the same deck, and writing it again is no change.
    let back = DECK.parse(read(&doc)).unwrap();
    assert_eq!(back, value);
    assert_eq!(serde_json::from_value::<DeckFile>(back.clone()).unwrap(), deck);
    let ops = doc.len_ops();
    write(&doc, DECK.shape(), &back).unwrap();
    assert_eq!(doc.len_ops(), ops);
    assert_eq!(DECK.title(&back), "Cells");
    assert!(DECK.plain_text(&back).contains("Nucleus"));
    assert_eq!(kind("deck").map(|kind| kind.extension()), Some("sdek"));
}

#[test]
fn a_deck_breaking_its_rules_is_refused() {
    use crate::study::DECK;
    assert!(DECK.parse(json!({ "title": "" })).is_err());
    assert!(DECK.parse(json!({ "title": "x", "colour": "red" })).is_err());
    assert!(DECK.parse(json!({ "title": "x", "cards": [{ "id": "a", "front": "only a front" }] })).is_err());
    DECK.parse(json!({ "title": "x", "cards": [{ "id": "a", "front": "q", "back": "a" }] })).unwrap();
}

#[test]
fn a_deck_file_reads_title_first_and_parses_back() {
    use crate::study::DECK;
    let value = DECK.parse(json!({ "cards": [{ "id": "a", "front": "q", "back": "a" }], "title": "Cells" })).unwrap();
    let text = DECK.render(&value);
    assert!(text.find("\"title\"").unwrap() < text.find("\"cards\"").unwrap(), "{text}");
    assert_eq!(DECK.parse(DECK.unrender(&text).unwrap()).unwrap(), value);
    assert!(DECK.unrender("{ not json").is_err());
}

#[test]
fn file_names_are_titles_made_unique() {
    let mut taken = std::collections::HashSet::new();
    assert_eq!(file_name("Cells", "sdek", &mut taken), "Cells.sdek");
    assert_eq!(file_name("cells", "sdek", &mut taken), "cells (2).sdek");
    assert_eq!(file_name("Cells", "", &mut taken), "Cells");
    assert_eq!(file_name("Cells", "", &mut taken), "Cells (2)");
    assert_eq!(file_name("A/B", "sdek", &mut taken), "A-B.sdek");
    assert_eq!(file_name("  ", "sdek", &mut taken), "Untitled.sdek");
}

#[test]
fn plain_text_skips_empty_texts_and_sizes_count_lists() {
    assert_eq!(join_texts([Some("a"), None, Some(""), Some("b")].into_iter().flatten()), "a\n\nb");
    assert_eq!(join_texts(Vec::<String>::new()), "");
    assert_eq!(list_len(&json!({ "cards": [1, 2] }), "cards"), 2);
    assert_eq!(list_len(&json!({ "cards": "no" }), "cards"), 0);
    assert_eq!(TestDeck.title(&json!({ "title": "Cells" })), "Cells");
}
