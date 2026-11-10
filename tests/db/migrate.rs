//! `backend::migrate`: data moves in Rust. Study rows in the old tables
//! become decks and quizzes (documents), with everyone's progress and
//! scores, once, however often it's run; a new database has nothing to
//! move.

use backend::{Pools, db, migrate};
use models::space::SpaceKind;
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
