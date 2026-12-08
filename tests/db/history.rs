//! Board history (`backend::history`, `db::history`): snapshots of a
//! board's spaces that build on each other, restoring one (and undoing
//! that), people and parents gone since, LaTeX files kept for snapshots,
//! which boards are due one, and pruning.

use std::{collections::BTreeMap, time::Duration};

use backend::{
    actions::{self, Actor},
    db::{self, latex::Contents, space_docs::Changed, stored_objects},
    history::{self, HistoryError, format::Rows, scope},
};
use models::{history::SnapshotKind, page::PAGE, space::SpaceKind, study::CardInput};
use models::{
    space_doc::{self, Kind},
    study::DECK,
};
use serde_json::Value;
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, signed_in, state},
    notes, space_of,
    study::{app, deck_file},
    todo, user,
};

/// The board's space rows as they are now.
async fn now(pool: &PgPool, board: Uuid) -> Rows {
    let mut conn = pool.acquire().await.unwrap();
    let shapes = scope::shapes(&mut conn).await.unwrap();
    scope::export(&mut conn, &shapes, board).await.unwrap()
}

/// `rows` without what a restore moves on rather than puts back: `version`
/// goes up, and `updated_at` is when it was written.
fn content(rows: &Rows) -> BTreeMap<String, Vec<Value>> {
    rows.iter()
        .map(|(table, rows)| {
            let rows = rows
                .iter()
                .map(|row| {
                    let mut value: Value = serde_json::from_str(&row.json).unwrap();
                    let object = value.as_object_mut().unwrap();
                    object.remove("version");
                    object.remove("updated_at");
                    value
                })
                .collect();
            (table.clone(), rows)
        })
        .collect()
}

async fn page(pool: &PgPool, board: Uuid, space: Uuid, parent: Option<Uuid>, title: &str, by: Uuid) -> Uuid {
    let body = format!("{title} body");
    db::pages::create(pool, board, space, parent, by, title, &body).await.unwrap().expect("a page")
}

async fn exec(pool: &PgPool, sql: &str, board: Uuid) {
    sqlx::query(sql).bind(board).execute(pool).await.unwrap();
}

async fn take(pool: &PgPool, board: Uuid, kind: SnapshotKind) -> Option<Uuid> {
    let state = state(pool);
    history::take(&state.files, pool, board, kind).await.unwrap()
}

#[sqlx::test]
async fn reading_a_boards_rows_is_a_few_queries_however_many_documents(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let pages = notes(&pool, board).await;
    let mut conn = pool.acquire().await.unwrap();
    let shapes = scope::shapes(&mut conn).await.unwrap();
    let mut made = Vec::new();
    let mut counts = Vec::new();
    for round in 0..2 {
        for n in 0..[2, 10][round] {
            let id = page(&pool, board, pages, None, &format!("Page {round}.{n}"), maya.id).await;
            // An edit past its snapshot, which the export must take in.
            assert!(
                crate::save_page(&pool, board, id, maya.id, "Edited", &format!("edited {round}.{n}")).await.unwrap()
            );
            made.push(id);
        }
        let (rows, statements) = crate::statements(scope::export(&mut conn, &shapes, board)).await;
        let rows = rows.unwrap();
        let docs = &rows["space_docs"];
        assert!(docs.len() >= made.len());
        let json = docs.iter().map(|row| row.json.as_str()).collect::<String>();
        assert!(json.contains(&format!("edited {round}.0")), "with its edits");
        counts.push(statements);
    }
    assert_eq!(counts[0], counts[1], "not a query per document");
}

#[sqlx::test]
async fn restoring_brings_the_spaces_back_and_can_be_undone(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let pages = notes(&pool, board).await;
    let top = page(&pool, board, pages, None, "Plan", maya.id).await;
    page(&pool, board, pages, Some(top), "Details", maya.id).await;
    let work = todo(&pool, board).await;
    let input = models::work_item::WorkItemInput::new("Ship it".into(), models::work_item::WorkItemState::Todo);
    db::work_items::create(&pool, board, work, maya.id, &input).await.unwrap().unwrap();
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let cards = [CardInput::text("hund", "x"), CardInput::text("katt", "x")];
    app::create_deck(&owner, board, study, "Words", "", &cards).await.unwrap();
    let snapshot = take(&pool, board, SnapshotKind::Daily).await.expect("a first snapshot");
    let then = now(&pool, board).await;

    // Someone wrecks it: a page tree deleted for good, an item renamed, a
    // card gone, the study space deleted, a page added.
    exec(&pool, "DELETE FROM space_docs WHERE board_id = $1 AND kind = 'page' AND parent_id IS NULL", board).await;
    let lol = models::work_item::WorkItemChange::Title("lol".into());
    db::work_items::change(&pool, board, 1, &lol, maya.id).await.unwrap();
    exec(&pool, "DELETE FROM spaces WHERE board_id = $1 AND kind = 'study'", board).await;
    page(&pool, board, pages, None, "Spam", maya.id).await;
    let wrecked = now(&pool, board).await;
    assert_ne!(content(&wrecked), content(&then));

    let before = history::restore(&state.files, &pool, board, snapshot, maya.id).await.unwrap();
    assert_eq!(content(&now(&pool, board).await), content(&then), "back as it was");

    // What it replaced was saved first, and says so, at the top.
    let list = db::history::list(&pool, board, 7).await.unwrap();
    assert_eq!(list[0].id, before);
    assert_eq!(list[0].kind, SnapshotKind::BeforeRestore);
    assert_eq!(list[0].by.as_ref().map(|by| by.id), Some(maya.id));
    assert!(list[0].restored_to_at.is_some());

    // Restoring that undoes the restore.
    history::restore(&state.files, &pool, board, before, maya.id).await.unwrap();
    assert_eq!(content(&now(&pool, board).await), content(&wrecked));
}

/// A deck's content comes back as a new edit, so an app still holding the
/// version from before the restore merges with it rather than undoing it.
#[sqlx::test]
async fn a_restored_document_comes_back_as_an_edit(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let cards = [CardInput::text("hund", "dog"), CardInput::text("katt", "cat")];
    let deck = app::create_deck(&owner, board, study, "Words", "", &cards).await.unwrap();
    let snapshot = take(&pool, board, SnapshotKind::Daily).await.unwrap();

    let card = deck_file(&pool, board, deck).await.cards[1].id.clone();
    app::update_deck(&owner, board, deck, "Wrecked", "").await.unwrap();
    app::delete_card(&owner, board, deck, &card).await.unwrap();
    // An app's copy as it is now, before the restore.
    let held = db::space_docs::state(&pool, board, deck, None).await.unwrap().unwrap();
    let app = space_doc::new_doc();
    for bytes in held.snapshot.iter().chain(&held.edits) {
        app.import(&bytes.0).unwrap();
    }

    history::restore(&state.files, &pool, board, snapshot, maya.id).await.unwrap();
    let back = deck_file(&pool, board, deck).await;
    assert_eq!(back.title, "Words");
    assert_eq!(back.cards.iter().map(|card| card.front.as_str()).collect::<Vec<_>>(), ["hund", "katt"]);
    assert_eq!(back.cards[1].id, card, "the same card, with its id");

    // The app, not having seen the restore, changes the description.
    let from = app.oplog_vv();
    let mut value = space_doc::read(&app);
    value["description"] = "Swedish".into();
    space_doc::write(&app, DECK.shape(), &value).unwrap();
    let edit = app.export(loro::ExportMode::updates(&from)).unwrap();
    crate::push_edit(&pool, board, deck, &edit, maya.id).await.unwrap();
    let merged = deck_file(&pool, board, deck).await;
    assert_eq!((merged.title.as_str(), merged.description.as_str()), ("Words", "Swedish"));
    assert_eq!(merged.cards.len(), 2, "the restore holds");
}

#[sqlx::test]
async fn snapshots_only_write_what_changed(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let pages = notes(&pool, board).await;
    let mut made = Vec::new();
    for title in ["One", "Two", "Three"] {
        made.push(page(&pool, board, pages, None, title, maya.id).await);
    }
    let first = take(&pool, board, SnapshotKind::Daily).await.unwrap();
    // Nothing changed: no new recent snapshot.
    assert_eq!(take(&pool, board, SnapshotKind::Recent).await, None);

    assert!(crate::save_page(&pool, board, made[1], maya.id, "Two", "changed").await.unwrap());
    let second = take(&pool, board, SnapshotKind::Recent).await.unwrap();
    let packs = |id: Uuid| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM board_snapshot_refs WHERE snapshot_id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(packs(first).await, 1);
    // Its own pack (the one page), and the first's for the rest.
    assert_eq!(packs(second).await, 2);
    let (first_bytes, second_bytes): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT added_bytes FROM board_snapshots WHERE id = $1), (SELECT added_bytes FROM board_snapshots WHERE id = $2)",
    )
    .bind(first)
    .bind(second)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(second_bytes < first_bytes, "{second_bytes} < {first_bytes}");

    // And it reads back whole.
    let key: String = sqlx::query_scalar("SELECT manifest_key FROM board_snapshots WHERE id = $1")
        .bind(second)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(key.starts_with(&format!("boards/{board}/snapshots/")), "{key}");
    let manifest = history::load_manifest(&state.files, &key).await.unwrap();
    assert_eq!(history::load(&state.files, &manifest).await.unwrap(), now(&pool, board).await);
}

#[sqlx::test]
async fn people_who_left_are_cleared_and_their_private_spaces_stay_gone(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let pages = notes(&pool, board).await;
    let shared = page(&pool, board, pages, None, "Shared", jonah.id).await;
    let private: Uuid = sqlx::query_scalar(
        "INSERT INTO spaces (board_id, kind, title, private_to, created_by) VALUES ($1, 'pages', 'Mine', $2, $2) RETURNING id",
    )
    .bind(board)
    .bind(jonah.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    page(&pool, board, private, None, "Diary", jonah.id).await;
    let snapshot = take(&pool, board, SnapshotKind::Daily).await.unwrap();

    exec(&pool, "DELETE FROM space_docs WHERE board_id = $1 AND kind = 'page'", board).await;
    sqlx::query("DELETE FROM users WHERE id = $1").bind(jonah.id).execute(&pool).await.unwrap();
    history::restore(&state.files, &pool, board, snapshot, maya.id).await.unwrap();

    let back: Vec<(Uuid, Option<Uuid>)> =
        sqlx::query_as("SELECT id, created_by FROM space_docs WHERE board_id = $1 AND kind = 'page'")
            .bind(board)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(back, [(shared, None)], "the shared page, its author cleared; not the private space's");
    let spaces: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM spaces WHERE board_id = $1").bind(board).fetch_all(&pool).await.unwrap();
    assert!(!spaces.contains(&private));
}

#[sqlx::test]
async fn latex_files_stay_while_a_snapshot_needs_them(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let space = space_of(&pool, board, SpaceKind::Latex).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let doc = crate::latex_doc(&owner, board, space, "Paper").await.unwrap();
    actions::latex::write_file(&owner, board, doc.id, "fig.png", vec![1, 2, 3]).await.unwrap();
    let snapshot = take(&pool, board, SnapshotKind::Daily).await.unwrap();

    actions::latex::delete_file(&owner, board, doc.id, "fig.png").await.unwrap();
    // Queued to go, but a snapshot needs it: it stays, and leaves the queue.
    assert_eq!(state.files.clear_gone(Duration::ZERO).await.unwrap(), 0);
    assert!(stored_objects::gone(&pool, 10).await.unwrap().is_empty());

    history::restore(&state.files, &pool, board, snapshot, maya.id).await.unwrap();
    assert_eq!(crate::latex_file(&owner, board, doc.id, "fig.png").await.unwrap(), Contents::Bytes(vec![1, 2, 3]));

    // Once neither the file nor any snapshot has it, it goes.
    let key: String = sqlx::query_scalar("SELECT object_key FROM latex_uploads WHERE path = 'fig.png'")
        .fetch_one(&pool)
        .await
        .unwrap();
    exec(&pool, "DELETE FROM board_snapshots WHERE board_id = $1", board).await;
    actions::latex::delete_file(&owner, board, doc.id, "fig.png").await.unwrap();
    state.files.clear_gone(Duration::ZERO).await.unwrap();
    assert_eq!(state.files.get(&key).await.unwrap(), None);
}

#[sqlx::test]
async fn changed_boards_are_due_and_old_recent_snapshots_go(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let pages = notes(&pool, board).await;
    page(&pool, board, pages, None, "One", maya.id).await;
    let due = db::history::due(&pool, 10).await.unwrap();
    assert!(due.iter().any(|due| due.board_id == board && due.daily), "changed, and no daily one yet");

    take(&pool, board, SnapshotKind::Daily).await.unwrap();
    assert!(!db::history::due(&pool, 10).await.unwrap().iter().any(|due| due.board_id == board));

    exec(&pool, "UPDATE board_history_state SET last_taken_at = now() - interval '1 hour' WHERE board_id = $1", board)
        .await;
    page(&pool, board, pages, None, "Two", maya.id).await;
    let due = db::history::due(&pool, 10).await.unwrap();
    assert!(due.iter().any(|due| due.board_id == board && !due.daily), "changed again, the daily one taken");
    let recent = take(&pool, board, SnapshotKind::Recent).await.unwrap();

    // Two weeks on, the recent one and the pack only it read go; the
    // daily one stays.
    sqlx::query("UPDATE board_snapshots SET taken_at = now() - interval '15 days' WHERE id = $1")
        .bind(recent)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(db::history::prune(&pool, history::RECENT_DAYS).await.unwrap(), (1, 1));
    assert_eq!(db::history::list(&pool, board, 30).await.unwrap().len(), 1);
    // Its manifest and pack are queued to go from the store.
    let gone = stored_objects::gone(&pool, 10).await.unwrap();
    assert_eq!(gone.len(), 2, "{gone:?}");
    assert_eq!(state.files.clear_gone(Duration::ZERO).await.unwrap(), 2);

    // Too old to see is too old to restore.
    let daily: Uuid = sqlx::query_scalar("SELECT id FROM board_snapshots WHERE board_id = $1")
        .bind(board)
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE board_snapshots SET taken_at = now() - interval '8 days' WHERE id = $1")
        .bind(daily)
        .execute(&pool)
        .await
        .unwrap();
    assert!(db::history::list(&pool, board, models::history::HISTORY_DAYS).await.unwrap().is_empty());
    assert!(matches!(history::restore(&state.files, &pool, board, daily, maya.id).await, Err(HistoryError::NotFound)));
}

#[sqlx::test]
async fn restoring_brings_back_checklists_and_labels(pool: PgPool) {
    use db::{labels, subitems};
    use models::work_item::{LabelColor, LabelInput, WorkItemChange, WorkItemInput, WorkItemState};

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let work = todo(&pool, board).await;
    let input = WorkItemInput::new("Ship it".into(), WorkItemState::Todo);
    let number = db::work_items::create(&pool, board, work, maya.id, &input).await.unwrap().unwrap();
    let subitems::Outcome::Done(qa) = subitems::add_checklist(&pool, board, number, maya.id, "QA").await.unwrap()
    else {
        panic!("no checklist");
    };
    let subitems::Outcome::Done(play) =
        subitems::add(&pool, board, number, Some(qa.id), maya.id, "Play it").await.unwrap()
    else {
        panic!("no sub-item");
    };
    let label = LabelInput { name: "Bug".into(), color: LabelColor::Red };
    let labels::Saved::Saved(bug) = labels::create(&pool, board, work, maya.id, &label).await.unwrap() else {
        panic!("no label");
    };
    let change = WorkItemChange::Labels(vec![bug.id]);
    assert_eq!(db::work_items::change(&pool, board, number, &change, maya.id).await.unwrap(), Changed::Done(()));
    let gone =
        db::work_items::create(&pool, board, work, maya.id, &WorkItemInput::new("Gone".into(), WorkItemState::Todo))
            .await
            .unwrap()
            .unwrap();
    let snapshot = take(&pool, board, SnapshotKind::Daily).await.expect("a first snapshot");
    let then = now(&pool, board).await;
    for table in ["work_item_labels", "work_item_label_links"] {
        assert_eq!(then.get(table).map(Vec::len), Some(1), "{table}");
    }
    // The checklists are in the item's document.
    assert!(!then.contains_key("work_item_checklists") && !then.contains_key("work_item_subitems"));
    let bodies = then[scope::DOCS].iter().filter(|row| row.json.contains("\"kind\":\"work-item\"")).count();
    assert_eq!(bodies, 2);

    // The sub-item and the label deleted, the item renamed, another item
    // deleted for good.
    let deleted = subitems::delete(&pool, board, number, play.id, maya.id).await.unwrap();
    assert_eq!(deleted, subitems::Outcome::Done(()));
    assert!(labels::delete(&pool, board, bug.id).await.unwrap());
    let renamed = WorkItemChange::Title("Wrecked".into());
    assert_eq!(db::work_items::change(&pool, board, number, &renamed, maya.id).await.unwrap(), Changed::Done(()));
    assert!(db::work_items::trash(&pool, board, gone, maya.id).await.unwrap());
    assert!(db::work_items::delete(&pool, board, gone).await.unwrap());

    history::restore(&state.files, &pool, board, snapshot, maya.id).await.unwrap();
    assert_eq!(content(&now(&pool, board).await), content(&then), "back as it was");
    let lists = subitems::checklists(&pool, board, number).await.unwrap();
    assert_eq!((lists[0].title.as_str(), lists[0].items.len()), ("QA", 1));
    let item = db::work_items::find(&pool, board, number).await.unwrap().unwrap();
    assert_eq!((item.title.as_str(), item.labels.as_slice()), ("Ship it", [bug.id].as_slice()));
    assert_eq!((item.subitems.done, item.subitems.total), (0, 1));
    // The one deleted is back, row and document, and can be changed.
    let back = db::work_items::find(&pool, board, gone).await.unwrap().expect("its row back");
    assert_eq!(back.title, "Gone");
    let added = subitems::add(&pool, board, gone, None, maya.id, "Again").await.unwrap();
    assert!(matches!(added, subitems::Outcome::Done(_)), "{added:?}");
}

/// Pages are documents: a page tree deleted since comes back where it was,
/// in its order, and a wiki's home page with it.
#[sqlx::test]
async fn restoring_brings_back_pages_in_their_place_and_a_wikis_home(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let wiki = space_of(&pool, board, SpaceKind::Wiki).await;
    let home = page(&pool, board, wiki, None, "Home", maya.id).await;
    let rules = page(&pool, board, wiki, None, "Rules", maya.id).await;
    let setup = page(&pool, board, wiki, Some(rules), "Setup", maya.id).await;
    assert!(db::space_docs::place(&pool, board, rules, &PAGE, None, None, Some(home)).await.unwrap());
    assert!(db::spaces::set_home(&pool, board, wiki, Some(home)).await.unwrap());
    let snapshot = take(&pool, board, SnapshotKind::Daily).await.unwrap();
    let then = now(&pool, board).await;

    assert!(db::space_docs::trash(&pool, board, home, &PAGE, maya.id).await.unwrap());
    assert!(db::space_docs::delete(&pool, board, home, &PAGE).await.unwrap());
    assert!(crate::save_page(&pool, board, setup, maya.id, "Setup", "wrecked").await.unwrap());

    history::restore(&state.files, &pool, board, snapshot, maya.id).await.unwrap();
    assert_eq!(content(&now(&pool, board).await), content(&then), "back as it was");
    let tree = db::pages::in_space(&pool, wiki).await.unwrap();
    let top: Vec<&str> = tree.iter().filter(|page| page.parent_id.is_none()).map(|page| page.title.as_str()).collect();
    assert_eq!(top, ["Rules", "Home"], "in their order");
    assert_eq!(db::pages::find(&pool, board, setup).await.unwrap().unwrap().body, "Setup body");
    let (space, _) = db::spaces::find(&pool, board, wiki).await.unwrap().unwrap();
    assert_eq!(space.home_page, Some(home));
}
