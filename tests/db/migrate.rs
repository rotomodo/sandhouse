//! `backend::migrate`: data moves in Rust. Study rows in the old tables
//! become decks and quizzes (documents), with everyone's progress and
//! scores; diagrams and presentations become documents with their ids,
//! drawings and slides; pages, with their revisions as versions (limited
//! ones in spaces of their own); work items' bodies, with their checklists
//! and sub-items. Each once, however often it's run; a new database has
//! nothing to move.

use backend::{Pools, db, migrate};
use models::{
    diagram::{Head, Shape, ShapeKind},
    slides::{Slide, SlideDoc, SlideLayout, SlideTheme},
    space::SpaceKind,
};
use serde_json::json;
use sqlx::{PgPool, types::Uuid};

use crate::{actions::board_with, space_of, user};

async fn exec(pool: &PgPool, sql: &str) {
    sqlx::query(sql).execute(pool).await.unwrap();
}

#[sqlx::test]
async fn study_rows_move_to_documents_once(pool: PgPool) {
    let pools = Pools { db: pool.clone(), direct: pool.clone() };
    assert!(migrate::pending(&pool).await.unwrap().is_empty(), "nothing to move on a new database");

    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let study = space_of(&pool, board, SpaceKind::Study).await;
    let deck = Uuid::new_v4();
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    let quiz = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO study_decks (id, board_id, space_id, title, description, created_by, trashed_at)
         VALUES ($1, $2, $3, 'Words', 'Swedish', $4, NULL)",
    )
    .bind(deck)
    .bind(board)
    .bind(study)
    .bind(maya.id)
    .execute(&pool)
    .await
    .unwrap();
    for (id, front, position) in [(second, "katt", 2), (first, "hund", 1)] {
        sqlx::query("INSERT INTO study_cards (id, deck_id, front, back, position) VALUES ($1, $2, $3, 'x', $4)")
            .bind(id)
            .bind(deck)
            .bind(front)
            .bind(position)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO study_progress (user_id, card_id, box, due_at) VALUES ($1, $2, 3, now() + interval '1 day')",
    )
    .bind(maya.id)
    .bind(second)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"INSERT INTO study_quizzes (id, board_id, deck_id, title, questions)
           VALUES ($1, $2, $3, 'Check', '[{"prompt": "hund?", "choices": ["dog", "cat"], "answer": 0}]')"#,
    )
    .bind(quiz)
    .bind(board)
    .bind(deck)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO study_quiz_attempts (deck_id, quiz_id, user_id, correct, total) VALUES ($1, $2, $3, 1, 1)",
    )
    .bind(deck)
    .bind(quiz)
    .bind(maya.id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(migrate::pending(&pool).await.unwrap().len(), 1);

    migrate::run(&pools).await.unwrap();
    assert!(migrate::pending(&pool).await.unwrap().is_empty());
    let moved = db::study::deck(&pool, board, deck, maya.id).await.unwrap().expect("the deck, by its old id");
    assert_eq!((moved.title.as_str(), moved.description.as_str()), ("Words", "Swedish"));
    let fronts: Vec<&str> = moved.cards.iter().map(|card| card.front.as_str()).collect();
    assert_eq!(fronts, ["hund", "katt"], "in their order");
    assert_eq!(moved.cards[1].id, migrate::card_id(second));
    assert_eq!(moved.cards[1].progress.map(|progress| progress.box_), Some(3), "progress follows the card");
    assert_eq!(moved.created_by.map(|by| by.id), Some(maya.id));
    let quizzes = db::study::quizzes(&pool, board, deck, maya.id).await.unwrap();
    assert_eq!(quizzes.len(), 1);
    assert_eq!((quizzes[0].id, quizzes[0].last_score), (quiz, Some((1, 1))));

    // Again: nothing more, nothing twice.
    migrate::run(&pools).await.unwrap();
    let count = |sql: &'static str| {
        let pool = pool.clone();
        async move { sqlx::query_scalar::<_, i64>(sql).fetch_one(&pool).await.unwrap() }
    };
    assert_eq!(count("SELECT count(*) FROM space_docs").await, 2);
    assert_eq!(count("SELECT count(*) FROM deck_progress").await, 1);
    assert_eq!(count("SELECT count(*) FROM quiz_attempts").await, 1);

    // A deck added to the old tables later (the dev seed's) is waiting.
    exec(&pool, &format!("INSERT INTO study_decks (board_id, space_id, title) VALUES ('{board}', '{study}', 'Late')"))
        .await;
    assert_eq!(migrate::pending(&pool).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn diagrams_and_presentations_move_to_documents_once(pool: PgPool) {
    let pools = Pools { db: pool.clone(), direct: pool.clone() };
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let maps = space_of(&pool, board, SpaceKind::Diagram).await;
    let talks = space_of(&pool, board, SpaceKind::Slides).await;

    // Two shapes; an arrow between them in the form from before each end
    // had its own head (`"arrow": "both"`), and one with a loose end.
    let api = Shape { text: "API".into(), ..Shape::new(ShapeKind::Rounded, 0.0, 0.0, 140.0, 70.0) };
    let store = Shape { fill: Some("#dbe9fb".into()), ..Shape::new(ShapeKind::Cylinder, 300.0, 0.0, 90.0, 100.0) };
    let (both, loose) = (Uuid::new_v4(), Uuid::new_v4());
    let doc = json!({
        "shapes": [api, store],
        "edges": [
            {
                "id": both,
                "from": { "shape": api.id, "x": 70.0, "y": 35.0 },
                "to": { "shape": store.id, "x": 345.0, "y": 50.0 },
                "label": "reads",
                "arrow": "both",
            },
            { "id": loose, "from": { "shape": store.id, "x": 345.0, "y": 50.0 }, "to": { "x": 500.0, "y": 50.0 } },
        ],
    });
    let (diagram, empty) = (Uuid::new_v4(), Uuid::new_v4());
    sqlx::query(
        "INSERT INTO diagrams (id, board_id, space_id, title, doc, version, created_by, updated_by)
         VALUES ($1, $2, $3, 'System', $4, 7, $5, $5)",
    )
    .bind(diagram)
    .bind(board)
    .bind(maps)
    .bind(&doc)
    .bind(maya.id)
    .execute(&pool)
    .await
    .unwrap();
    // One left as it was made, in the trash.
    sqlx::query(
        "INSERT INTO diagrams (id, board_id, space_id, title, position, trashed_at, trashed_by)
         VALUES ($1, $2, $3, 'Scratch', 1, now(), $4)",
    )
    .bind(empty)
    .bind(board)
    .bind(maps)
    .bind(maya.id)
    .execute(&pool)
    .await
    .unwrap();

    let opening = Slide { title: "Pitch".into(), body: "Spring".into(), ..Slide::new(SlideLayout::Title) };
    let points = Slide { body: "- One\n- Two".into(), notes: "Slowly".into(), ..Slide::new(SlideLayout::Content) };
    let slides = SlideDoc { theme: SlideTheme::Night, slides: vec![opening, points] };
    let presentation = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO presentations (id, board_id, space_id, title, doc, created_by) VALUES ($1, $2, $3, 'Pitch', $4, $5)",
    )
    .bind(presentation)
    .bind(board)
    .bind(talks)
    .bind(serde_json::to_value(&slides).unwrap())
    .bind(maya.id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(migrate::pending(&pool).await.unwrap().len(), 1);

    migrate::run(&pools).await.unwrap();
    assert!(migrate::pending(&pool).await.unwrap().is_empty());
    let moved = db::diagrams::find(&pool, board, diagram).await.unwrap().expect("the diagram, by its old id");
    assert_eq!((moved.title.as_str(), moved.space_id, moved.trashed_at), ("System", maps, None));
    assert_eq!(moved.doc.shapes, [api.clone(), store.clone()], "shapes whole, ids and all");
    let edges = &moved.doc.edges;
    assert_eq!(edges.iter().map(|edge| edge.id).collect::<Vec<_>>(), [both, loose]);
    assert_eq!((edges[0].from.shape, edges[0].to.shape), (Some(api.id), Some(store.id)), "still on their shapes");
    assert_eq!((edges[0].start_head, edges[0].end_head, edges[0].label.as_str()), (Head::Arrow, Head::Arrow, "reads"));
    assert_eq!((edges[1].from.shape, edges[1].to.shape, edges[1].to.x), (Some(store.id), None, 500.0));
    assert_eq!((edges[1].start_head, edges[1].end_head), (Head::None, Head::Arrow));
    assert_eq!(moved.updated_by.map(|by| by.id), Some(maya.id));
    let scratch = db::diagrams::find(&pool, board, empty).await.unwrap().unwrap();
    assert_eq!((scratch.title.as_str(), scratch.doc.shapes.len()), ("Scratch", 0));
    assert!(scratch.trashed_at.is_some(), "still in the trash");
    let listed = db::diagrams::list(&pool, board, maps).await.unwrap();
    assert_eq!(listed.iter().map(|d| d.id).collect::<Vec<_>>(), [diagram]);

    let moved = db::presentations::find(&pool, board, presentation).await.unwrap().expect("by its old id");
    assert_eq!((moved.title.as_str(), moved.space_id), ("Pitch", talks));
    assert_eq!(moved.doc, slides, "slides whole, ids and all");

    // Again: nothing more, nothing twice.
    let version = moved.version;
    migrate::run(&pools).await.unwrap();
    let count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM space_docs").fetch_one(&pool).await.unwrap();
    assert_eq!(count, 3);
    assert_eq!(db::presentations::version(&pool, board, presentation).await.unwrap(), Some(version));
}

#[sqlx::test]
async fn latex_documents_move_to_documents_once(pool: PgPool) {
    let pools = Pools { db: pool.clone(), direct: pool.clone() };
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let papers = space_of(&pool, board, SpaceKind::Latex).await;
    let (doc, main, figure) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let key = format!("boards/{board}/latex/{doc}/files/{}", Uuid::new_v4());
    sqlx::query(
        "INSERT INTO latex_docs (id, board_id, space_id, title, main_file, created_by, updated_by)
         VALUES ($1, $2, $3, 'Thesis', 'thesis.tex', $4, $4)",
    )
    .bind(doc)
    .bind(board)
    .bind(papers)
    .bind(maya.id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO latex_files (id, doc_id, path, body, updated_by) VALUES ($1, $2, 'thesis.tex', $3, $4)")
        .bind(main)
        .bind(doc)
        .bind("\\documentclass{article}")
        .bind(maya.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO latex_files (id, doc_id, path, object_key, data_size, updated_by)
         VALUES ($1, $2, 'figures/plot.png', $3, 6, $4)",
    )
    .bind(figure)
    .bind(doc)
    .bind(&key)
    .bind(maya.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(!migrate::pending(&pool).await.unwrap().is_empty());

    migrate::run(&pools).await.unwrap();
    assert!(migrate::pending(&pool).await.unwrap().is_empty());
    let moved = db::latex::find(&pool, board, doc).await.unwrap().expect("the document, by its old id");
    assert_eq!((moved.title.as_str(), moved.space_id, moved.main_file.as_str()), ("Thesis", papers, "thesis.tex"));
    assert_eq!(
        moved.files.iter().map(|file| (file.id, file.path.as_str(), file.text, file.size)).collect::<Vec<_>>(),
        [(figure, "figures/plot.png", false, 6), (main, "thesis.tex", true, 23)],
        "files keep their ids, so editors' links to them hold"
    );
    match db::latex::read(&pool, board, doc, "figures/plot.png").await.unwrap().unwrap().1 {
        db::latex::Stored::Object { key: kept, size } => assert_eq!((kept, size), (key.clone(), 6)),
        other => panic!("the figure is an upload, not {other:?}"),
    }
    let listed = db::latex::list(&pool, board, papers).await.unwrap();
    assert_eq!(listed.iter().map(|doc| (doc.id, doc.files)).collect::<Vec<_>>(), [(doc, 2)]);

    // Again: nothing more, nothing twice.
    let version = db::space_docs::read(&pool, board, doc).await.unwrap().unwrap().version;
    migrate::run(&pools).await.unwrap();
    let count = |sql: &'static str| {
        let pool = pool.clone();
        async move { sqlx::query_scalar::<_, i64>(sql).fetch_one(&pool).await.unwrap() }
    };
    assert_eq!(count("SELECT count(*) FROM space_docs WHERE kind = 'latex'").await, 1);
    assert_eq!(count("SELECT count(*) FROM latex_uploads").await, 1);
    assert_eq!(db::space_docs::read(&pool, board, doc).await.unwrap().unwrap().version, version);
}

#[sqlx::test]
async fn pages_move_to_documents_once_with_their_history(pool: PgPool) {
    let pools = Pools { db: pool.clone(), direct: pool.clone() };
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let board = board_with(&pool, maya.id, &[jonah.id]).await;
    let notes = space_of(&pool, board, SpaceKind::Pages).await;
    let (maya_id, jonah_id) = (maya.id, jonah.id);
    let (design, levels, diary, day_one, old, older) =
        (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    // Parents before their children, as the app made them; the trashed
    // pair went in together.
    exec(
        &pool,
        &format!(
            "INSERT INTO board_pages (id, board_id, space_id, parent_id, title, body, emoji, position, limit_level,
                                      private_to, created_by, updated_by, created_at, updated_at, trashed_at, trashed_by)
             VALUES ('{design}', '{board}', '{notes}', NULL, 'Design', 'v1\nv2', NULL, 0, NULL, NULL,
                     '{maya_id}', '{jonah_id}', '2026-10-01', '2026-10-02', NULL, NULL),
                    ('{levels}', '{board}', '{notes}', '{design}', 'Levels', 'Ice world', '🧊', 0, NULL, NULL,
                     '{jonah_id}', '{jonah_id}', '2026-10-03', '2026-10-03', NULL, NULL),
                    ('{diary}', '{board}', '{notes}', NULL, 'Diary', 'Dear diary', NULL, 1, 'private', '{maya_id}',
                     '{maya_id}', '{maya_id}', '2026-10-04', '2026-10-04', NULL, NULL),
                    ('{day_one}', '{board}', '{notes}', '{diary}', 'Day one', '', NULL, 0, NULL, NULL,
                     '{maya_id}', '{maya_id}', '2026-10-05', '2026-10-05', NULL, NULL),
                    ('{old}', '{board}', '{notes}', NULL, 'Old', 'gone', NULL, 2, NULL, NULL,
                     '{maya_id}', '{maya_id}', '2026-10-06', '2026-10-06', '2026-10-07', '{maya_id}'),
                    ('{older}', '{board}', '{notes}', '{old}', 'Older', '', NULL, 0, NULL, NULL,
                     '{maya_id}', '{maya_id}', '2026-10-06', '2026-10-06', '2026-10-07', '{maya_id}')"
        ),
    )
    .await;
    // Design's history: Maya's first draft, then Jonah's addition.
    exec(
        &pool,
        &format!(
            "INSERT INTO page_revisions (page_id, title, body, edited_by, created_at, updated_at)
             VALUES ('{design}', 'Design', 'v1', '{maya_id}', '2026-10-01', '2026-10-01 00:05'),
                    ('{design}', 'Design', 'v1\nv2', '{jonah_id}', '2026-10-02', '2026-10-02 00:05')"
        ),
    )
    .await;
    assert!(!migrate::pending(&pool).await.unwrap().is_empty());

    migrate::run(&pools).await.unwrap();
    assert!(migrate::pending(&pool).await.unwrap().is_empty());

    // By their old ids, with what they said and where they were.
    let page = db::pages::find(&pool, board, design).await.unwrap().expect("Design, by its old id");
    assert_eq!(
        (page.title.as_str(), page.body.as_str(), page.space_id, page.parent_id),
        ("Design", "v1\nv2", notes, None)
    );
    assert_eq!(page.created_by.map(|by| by.id), Some(maya_id));
    assert_eq!(page.updated_by.map(|by| by.id), Some(jonah_id));
    let page = db::pages::find(&pool, board, levels).await.unwrap().unwrap();
    assert_eq!((page.body.as_str(), page.parent_id, page.emoji.as_deref()), ("Ice world", Some(design), Some("🧊")));

    // Its revisions are its versions, by whoever made each.
    let history = db::pages::history(&pool, board, design).await.unwrap().unwrap();
    let editors: Vec<Option<Uuid>> = history.iter().map(|r| r.edited_by.as_ref().map(|by| by.id)).collect();
    assert_eq!(editors, [Some(jonah_id), Some(maya_id)]);
    let first = db::pages::revision(&pool, board, design, history[1].id).await.unwrap().unwrap();
    assert_eq!(first.body, "v1");
    assert_eq!(db::pages::history(&pool, board, levels).await.unwrap().unwrap().len(), 1);

    // The private page, and the one under it, went to a space of Maya's own.
    let page = db::pages::find(&pool, board, diary).await.unwrap().unwrap();
    assert_ne!(page.space_id, notes);
    assert_eq!(page.parent_id, None, "at the top of its new space");
    let (space, _) = db::spaces::find(&pool, board, page.space_id).await.unwrap().unwrap();
    assert!(space.private);
    let under = db::pages::find(&pool, board, day_one).await.unwrap().unwrap();
    assert_eq!((under.space_id, under.parent_id), (page.space_id, Some(diary)));
    let seen = |viewer| {
        let pool = pool.clone();
        async move {
            let mut ids: Vec<Uuid> =
                db::pages::list(&pool, board, viewer).await.unwrap().into_iter().map(|p| p.id).collect();
            ids.sort();
            ids
        }
    };
    let mut everyone = vec![design, levels];
    everyone.sort();
    assert_eq!(seen(jonah_id).await, everyone, "Jonah sees what he saw");
    assert_eq!(seen(maya_id).await.len(), 4);

    // The trashed pair is still in the trash together.
    let trashed = db::pages::trashed(&pool, board, maya_id).await.unwrap();
    assert_eq!(trashed.iter().map(|p| (p.id, p.inside)).collect::<Vec<_>>(), [(old, 1)]);
    assert!(db::pages::restore(&pool, board, old).await.unwrap());
    assert_eq!(db::pages::find(&pool, board, older).await.unwrap().unwrap().parent_id, Some(old));

    // Again: nothing more, nothing twice.
    let count = |sql: &'static str| {
        let pool = pool.clone();
        async move { sqlx::query_scalar::<_, i64>(sql).fetch_one(&pool).await.unwrap() }
    };
    let before = (
        count("SELECT count(*) FROM space_docs").await,
        count("SELECT count(*) FROM space_doc_versions").await,
        count("SELECT count(*) FROM spaces").await,
    );
    assert_eq!(before.0, 6);
    migrate::run(&pools).await.unwrap();
    let after = (
        count("SELECT count(*) FROM space_docs").await,
        count("SELECT count(*) FROM space_doc_versions").await,
        count("SELECT count(*) FROM spaces").await,
    );
    assert_eq!(after, before);
}

#[sqlx::test]
async fn work_items_bodies_move_to_documents_once(pool: PgPool) {
    let pools = Pools { db: pool.clone(), direct: pool.clone() };
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let todo = space_of(&pool, board, SpaceKind::Todo).await;
    let (item, bare, trashed) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for (id, number, title, gone) in
        [(item, 1, "Title screen", false), (bare, 2, " Level 1 ", false), (trashed, 3, "Old", true)]
    {
        sqlx::query(
            "INSERT INTO work_items (id, board_id, space_id, number, title, description, created_by, trashed_at, trashed_by)
             VALUES ($1, $2, $3, $4, $5, 'Pixel art', $6, CASE WHEN $7 THEN now() END, CASE WHEN $7 THEN $6 END)",
        )
        .bind(id)
        .bind(board)
        .bind(todo)
        .bind(number)
        .bind(title)
        .bind(maya.id)
        .bind(gone)
        .execute(&pool)
        .await
        .unwrap();
    }
    let (art, qa) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, title, position) in [(qa, "QA", 2), (art, "Art", 1)] {
        sqlx::query(
            "INSERT INTO work_item_checklists (id, board_id, work_item_id, title, position, created_by)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(board)
        .bind(item)
        .bind(title)
        .bind(position)
        .bind(maya.id)
        .execute(&pool)
        .await
        .unwrap();
    }
    let (sketch, ink, play) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for (id, list, title, done, position) in
        [(ink, art, "Ink", false, 2), (sketch, art, "Sketch", true, 1), (play, qa, "Play", false, 1)]
    {
        sqlx::query(
            "INSERT INTO work_item_subitems (id, work_item_id, checklist_id, title, done, position, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(id)
        .bind(item)
        .bind(list)
        .bind(title)
        .bind(done)
        .bind(position)
        .bind(maya.id)
        .execute(&pool)
        .await
        .unwrap();
    }
    assert!(!migrate::pending(&pool).await.unwrap().is_empty());

    migrate::run(&pools).await.unwrap();
    assert!(migrate::pending(&pool).await.unwrap().is_empty());
    let lists = db::subitems::checklists(&pool, board, 1).await.unwrap();
    type Items<'a> = Vec<(Uuid, &'a str, bool)>;
    let shape: Vec<(Uuid, &str, Items)> = lists
        .iter()
        .map(|list| {
            let items = list.items.iter().map(|it| (it.id, it.title.as_str(), it.done)).collect();
            (list.id, list.title.as_str(), items)
        })
        .collect();
    assert_eq!(
        shape,
        [(art, "Art", vec![(sketch, "Sketch", true), (ink, "Ink", false)]), (qa, "QA", vec![(play, "Play", false)])],
        "in their order, with their ids"
    );
    let found = db::work_items::find(&pool, board, 1).await.unwrap().unwrap();
    assert_eq!((found.description.as_str(), found.subitems.done, found.subitems.total), ("Pixel art", 1, 3));
    let read = db::space_docs::read(&pool, board, bare).await.unwrap().expect("one with no checklists too");
    assert_eq!((read.value["title"].as_str(), read.space), (Some("Level 1"), todo));
    let read = db::space_docs::read(&pool, board, trashed).await.unwrap().unwrap();
    assert!(read.trashed_at.is_some(), "in the trash with its row");
    // Changed as any other since.
    let moved = db::subitems::change(&pool, board, 1, play, &models::work_item::SubItemChange::Done(true), maya.id);
    assert_eq!(moved.await.unwrap(), db::subitems::Outcome::Done(()));
    assert_eq!(db::work_items::find(&pool, board, 1).await.unwrap().unwrap().subitems.done, 2);

    // Again: nothing more, nothing twice.
    let version = db::space_docs::read(&pool, board, item).await.unwrap().unwrap().version;
    migrate::run(&pools).await.unwrap();
    let count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM space_docs WHERE kind = 'work-item'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 3);
    assert_eq!(db::space_docs::read(&pool, board, item).await.unwrap().unwrap().version, version);
}
