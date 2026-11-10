//! `backend::migrate`: data moves in Rust. Study rows in the old tables
//! become decks and quizzes (documents), with everyone's progress and
//! scores; diagrams and presentations become documents with their ids,
//! drawings and slides. Each once, however often it's run; a new database
//! has nothing to move.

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
