//! Study decks and saved quizzes, from their tables (`study_decks`,
//! `study_cards`, `study_quizzes`) to space documents, and progress and
//! scores to `deck_progress` and `quiz_attempts`
//! (20261206000001_study_documents.sql). Decks and quizzes keep their ids,
//! so links to them still work; a card's id in its deck is made from its
//! old one (`card_id`), the same every time.

use std::collections::HashSet;

use anyhow::{Context, anyhow, ensure};
use serde_json::Value;
use sqlx::{Postgres, Transaction, types::Json, types::Uuid};

use crate::db::space_docs::{self, Place};
use models::{
    diagram::DiagramDoc,
    space_doc::{self, Kind},
    study::{CardFile, DECK, DeckFile, QUIZ, QuizInput, QuizQuestion},
};

/// A card's id in its deck's document, from its row's: eight of
/// `space_doc::new_id`'s characters, from a hash of the whole uuid (FNV-1a
/// and splitmix64's finish, which never change), since made-up ids (the
/// dev seed's) differ only at the end.
pub fn card_id(old: Uuid) -> String {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in old.as_bytes() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    // splitmix64's finish, so a change in any byte reaches every bit.
    hash = (hash ^ (hash >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    hash = (hash ^ (hash >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    hash ^= hash >> 31;
    (0..8).map(|n| LETTERS[((hash >> (n * 5)) & 31) as usize] as char).collect()
}

/// Whether a deck or quiz hasn't moved yet.
pub(super) async fn needed(db: &mut sqlx::PgConnection) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM study_decks d WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = d.id))
               OR EXISTS (SELECT 1 FROM study_quizzes q WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = q.id))
               AS "needed!""#
    )
    .fetch_one(db)
    .await
}

pub(super) async fn run(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<String> {
    let (decks, cards) = decks(tx).await?;
    let quizzes = quizzes(tx).await?;
    let progress = progress(tx).await?;
    let attempts = attempts(tx).await?;
    check(tx).await?;
    Ok(format!("{decks} decks ({cards} cards), {quizzes} quizzes, {progress} progress rows, {attempts} quiz scores"))
}

/// Writes document `id` as `kind`, then the row's own dates and people.
pub(super) async fn create(
    tx: &mut Transaction<'_, Postgres>,
    place: Place,
    id: Uuid,
    kind: &dyn Kind,
    value: Value,
    row: &Row,
) -> anyhow::Result<()> {
    let value = kind.parse(value).map_err(|err| anyhow!("{} {id}: {}", kind.name(), err.0))?;
    space_doc::check_value(kind.shape(), &value).map_err(|err| anyhow!("{} {id}: {}", kind.name(), err.0))?;
    // Someone who's there, for the insert; the row's own (maybe no one) next.
    let owner =
        sqlx::query_scalar!("SELECT owner_id FROM boards WHERE id = $1", place.board).fetch_one(&mut **tx).await?;
    space_docs::create(tx, place, id, kind, &value, owner).await?;
    sqlx::query!(
        "UPDATE space_docs SET created_by = $2, updated_by = $7, created_at = $3, updated_at = $4,
                               trashed_at = $5, trashed_by = $6
         WHERE id = $1",
        id,
        row.created_by,
        row.created_at,
        row.updated_at,
        row.trashed_at,
        row.trashed_by,
        row.updated_by,
    )
    .execute(&mut **tx)
    .await?;
    // Its first version, as the row's last change.
    sqlx::query!(
        "UPDATE space_doc_versions SET edited_by = $2, created_at = $3, updated_at = $4 WHERE doc_id = $1",
        id,
        row.updated_by,
        row.created_at,
        row.updated_at,
    )
    .execute(&mut **tx)
    .await?;
    // Read back as the app will.
    let snapshot =
        sqlx::query_scalar!("SELECT snapshot FROM space_docs WHERE id = $1", id).fetch_one(&mut **tx).await?;
    let doc = space_doc::load(&snapshot).map_err(|err| anyhow!("{} {id} doesn't load: {}", kind.name(), err.0))?;
    ensure!(space_doc::read(&doc) == value, "{} {id} reads back different", kind.name());
    Ok(())
}

/// A row's dates and people, kept on its document.
pub(super) struct Row {
    pub(super) created_by: Option<Uuid>,
    pub(super) updated_by: Option<Uuid>,
    pub(super) created_at: chrono::DateTime<chrono::Utc>,
    pub(super) updated_at: chrono::DateTime<chrono::Utc>,
    pub(super) trashed_at: Option<chrono::DateTime<chrono::Utc>>,
    pub(super) trashed_by: Option<Uuid>,
}

/// Decks not moved yet, with their cards: how many of each.
async fn decks(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<(usize, usize)> {
    let decks = sqlx::query!(
        "SELECT id, board_id, space_id, title, description, created_by, created_at, updated_at, trashed_at, trashed_by
         FROM study_decks d
         WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = d.id)
         ORDER BY position, created_at, id"
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut moved = 0;
    for deck in &decks {
        let cards = sqlx::query!(
            r#"SELECT id, front, back,
                      front_diagram AS "front_diagram: Json<DiagramDoc>", back_diagram AS "back_diagram: Json<DiagramDoc>"
               FROM study_cards WHERE deck_id = $1
               ORDER BY position, created_at, id"#,
            deck.id,
        )
        .fetch_all(&mut **tx)
        .await?;
        let cards: Vec<CardFile> = cards
            .into_iter()
            .map(|card| CardFile {
                id: card_id(card.id),
                front: card.front,
                back: card.back,
                front_diagram: card.front_diagram.map(|doc| doc.0),
                back_diagram: card.back_diagram.map(|doc| doc.0),
            })
            .collect();
        let ids: HashSet<&str> = cards.iter().map(|card| card.id.as_str()).collect();
        ensure!(ids.len() == cards.len(), "deck {}: two cards' ids came out the same", deck.id);
        moved += cards.len();
        let file = DeckFile { title: deck.title.clone(), description: deck.description.clone(), cards };
        let row = Row {
            created_by: deck.created_by,
            updated_by: deck.created_by,
            created_at: deck.created_at,
            updated_at: deck.updated_at,
            trashed_at: deck.trashed_at,
            trashed_by: deck.trashed_by,
        };
        let place = Place { board: deck.board_id, space: deck.space_id, parent: None };
        create(tx, place, deck.id, &DECK, serde_json::to_value(&file)?, &row).await?;
    }
    Ok((decks.len(), moved))
}

/// Saved quizzes not moved yet, each in its deck: how many.
async fn quizzes(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<usize> {
    let quizzes = sqlx::query!(
        r#"SELECT q.id, q.board_id, q.deck_id, d.space_id, q.title, q.questions AS "questions: Json<Vec<QuizQuestion>>",
                  q.created_by, q.created_at, q.updated_at, q.trashed_at, q.trashed_by
           FROM study_quizzes q JOIN study_decks d ON d.id = q.deck_id
           WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = q.id)
           ORDER BY q.position, q.created_at, q.id"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for quiz in &quizzes {
        let file = QuizInput { title: quiz.title.clone(), questions: quiz.questions.0.clone() };
        let row = Row {
            created_by: quiz.created_by,
            updated_by: quiz.created_by,
            created_at: quiz.created_at,
            updated_at: quiz.updated_at,
            trashed_at: quiz.trashed_at,
            trashed_by: quiz.trashed_by,
        };
        let place = Place { board: quiz.board_id, space: quiz.space_id, parent: Some(quiz.deck_id) };
        create(tx, place, quiz.id, &QUIZ, serde_json::to_value(&file)?, &row).await?;
    }
    Ok(quizzes.len())
}

/// Everyone's progress through the moved decks' cards, by their new ids:
/// rows added.
async fn progress(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<u64> {
    let cards = sqlx::query_scalar!(
        "SELECT c.id FROM study_cards c WHERE EXISTS (SELECT 1 FROM space_docs s WHERE s.id = c.deck_id)"
    )
    .fetch_all(&mut **tx)
    .await?;
    let ids: Vec<String> = cards.iter().copied().map(card_id).collect();
    let added = sqlx::query!(
        "INSERT INTO deck_progress (user_id, deck_id, card_id, box, due_at, reviews, lapses, last_reviewed_at)
         SELECT p.user_id, c.deck_id, m.new_id, p.box, p.due_at, p.reviews, p.lapses, p.last_reviewed_at
         FROM study_progress p
         JOIN study_cards c ON c.id = p.card_id
         JOIN unnest($1::uuid[], $2::text[]) AS m (old_id, new_id) ON m.old_id = c.id
         ON CONFLICT (user_id, deck_id, card_id) DO NOTHING",
        &cards,
        &ids,
    )
    .execute(&mut **tx)
    .await?;
    Ok(added.rows_affected())
}

/// Finished quizzes on the moved decks: rows added.
async fn attempts(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<u64> {
    let added = sqlx::query!(
        "INSERT INTO quiz_attempts (id, deck_id, quiz_id, user_id, correct, total, created_at)
         SELECT a.id, a.deck_id,
                CASE WHEN EXISTS (SELECT 1 FROM space_docs q WHERE q.id = a.quiz_id) THEN a.quiz_id END,
                a.user_id, a.correct, a.total, a.created_at
         FROM study_quiz_attempts a
         WHERE EXISTS (SELECT 1 FROM space_docs d WHERE d.id = a.deck_id)
         ON CONFLICT (id) DO NOTHING"
    )
    .execute(&mut **tx)
    .await?;
    Ok(added.rows_affected())
}

/// Everything in the old tables is in the new ones.
async fn check(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<()> {
    let decks = sqlx::query_scalar!(
        "SELECT d.id FROM study_decks d
         LEFT JOIN space_docs s ON s.id = d.id AND s.kind = 'deck'
         WHERE s.id IS NULL OR s.title <> d.title OR s.space_id <> d.space_id
            OR s.size <> (SELECT count(*) FROM study_cards c WHERE c.deck_id = d.id)
            OR cardinality(s.item_ids) <> s.size"
    )
    .fetch_all(&mut **tx)
    .await?;
    ensure!(decks.is_empty(), "decks not moved over whole: {decks:?}");
    let quizzes = sqlx::query_scalar!(
        "SELECT q.id FROM study_quizzes q
         LEFT JOIN space_docs s ON s.id = q.id AND s.kind = 'quiz'
         WHERE s.id IS NULL OR s.title <> q.title OR s.parent_id IS DISTINCT FROM q.deck_id
            OR s.size <> jsonb_array_length(q.questions)"
    )
    .fetch_all(&mut **tx)
    .await?;
    ensure!(quizzes.is_empty(), "quizzes not moved over whole: {quizzes:?}");
    let progress = sqlx::query_scalar!(
        r#"SELECT d.id AS "id!" FROM study_decks d
           WHERE (SELECT count(*) FROM study_progress p JOIN study_cards c ON c.id = p.card_id WHERE c.deck_id = d.id)
               > (SELECT count(*) FROM deck_progress p WHERE p.deck_id = d.id)"#
    )
    .fetch_all(&mut **tx)
    .await?;
    ensure!(progress.is_empty(), "progress missing on decks {progress:?}");
    let attempts = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM study_quiz_attempts a
           WHERE NOT EXISTS (SELECT 1 FROM quiz_attempts n WHERE n.id = a.id)"#
    )
    .fetch_one(&mut **tx)
    .await
    .context("counting quiz scores")?;
    ensure!(attempts == 0, "{attempts} quiz scores not moved");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_ids_are_the_same_every_time_and_look_like_new_ones() {
        let old = Uuid::parse_str("6f1d2c3b-4a59-4687-9a1b-2c3d4e5f6071").unwrap();
        assert_eq!(card_id(old), card_id(old));
        assert_eq!(card_id(old).len(), 8);
        assert!(card_id(old).bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b)));
        assert_ne!(card_id(old), card_id(Uuid::new_v4()));
        // As the seed makes them.
        let a = Uuid::parse_str("5eed0012-0000-4000-8000-000000000001").unwrap();
        let b = Uuid::parse_str("5eed0012-0000-4000-8000-000000000002").unwrap();
        assert_ne!(card_id(a), card_id(b));
    }
}
