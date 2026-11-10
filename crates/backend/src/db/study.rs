//! Study spaces' decks and saved quizzes, which are space documents
//! (`db::space_docs`; `models::study::DECK`, `QUIZ`), and each member's
//! progress through them. Callers check the person is on the board and may
//! do what they ask (see `actions::study`); decks and quizzes are found by
//! board and id, so one board's can't be reached through another's.
//!
//! A deck in the trash takes its quizzes along and can't be changed or
//! studied; it can still be opened, put back or deleted for good. A deck
//! whose space is in the trash is out of sight the same way. Decks and
//! quizzes keep the order they were made in; cards, the order in their
//! deck's document.
//!
//! Progress is per person per card (`deck_progress`, by the card's id in
//! its deck): no row is a card you haven't studied. A card deleted from
//! its deck leaves its rows, which nothing reads (reads go through the
//! deck's `item_ids`); they come back with it if it does. Quizzes don't
//! move cards between boxes; each one finished is kept (`quiz_attempts`)
//! for "your last score".

use chrono::Utc;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use sqlx::{PgPool, types::Uuid};

use super::{
    Affects,
    space_docs::{self, Changed},
};
use models::{
    space_doc::Kind,
    study::{
        Card, CardProgress, DECK, Deck, DeckChoice, DeckFile, DeckSummary, MemberProgress, QUIZ, Quiz, QuizInput,
        QuizSummary, TOP_BOX, TrashedDeck, TrashedQuiz, due_after, next_box,
    },
    user::PublicUser,
};

/// A deck's document as its file type, `None` if it isn't one (it can't
/// not be, as its kind's rules checked it).
fn deck_file(value: Value) -> Option<DeckFile> {
    serde_json::from_value(value).ok()
}

/// `space_docs::change` on a document as its file type `T` (a deck's
/// `DeckFile`, a quiz's `QuizInput`).
async fn change_as<F: Serialize + DeserializeOwned, T>(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    kind: &dyn Kind,
    by: Uuid,
    edit: impl FnOnce(&mut F) -> Result<T, String>,
) -> sqlx::Result<Changed<T>> {
    space_docs::change(db, board, id, kind, by, |value| {
        let mut file: F = serde_json::from_value(value.clone()).map_err(|err| err.to_string())?;
        let answer = edit(&mut file)?;
        *value = serde_json::to_value(&file).map_err(|err| err.to_string())?;
        Ok(answer)
    })
    .await
}

/// Changes deck `id`'s document (`space_docs::change`), by `by`.
pub async fn change_deck<T>(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    by: Uuid,
    edit: impl FnOnce(&mut DeckFile) -> Result<T, String>,
) -> sqlx::Result<Changed<T>> {
    change_as(db, board, id, &DECK, by, edit).await
}

/// Changes quiz `id`'s document (`space_docs::change`), by `by`.
pub async fn change_quiz<T>(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    by: Uuid,
    edit: impl FnOnce(&mut QuizInput) -> Result<T, String>,
) -> sqlx::Result<Changed<T>> {
    change_as(db, board, id, &QUIZ, by, edit).await
}

/// The decks in a study space, but those in the trash, in their order,
/// with `viewer`'s due and learned counts. Empty if the space isn't one of
/// the board's.
pub async fn decks(db: &PgPool, board: Uuid, space: Uuid, viewer: Uuid) -> sqlx::Result<Vec<DeckSummary>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.title, d.updated_at, d.size::int8 AS "cards!",
                  (SELECT count(*) FROM deck_progress p
                   WHERE p.deck_id = d.id AND p.user_id = $3 AND p.card_id = ANY(d.item_ids)
                     AND p.due_at > now()) AS "waiting!",
                  (SELECT count(*) FROM deck_progress p
                   WHERE p.deck_id = d.id AND p.user_id = $3 AND p.card_id = ANY(d.item_ids)
                     AND p.box >= $4) AS "learned!"
           FROM space_docs d
           WHERE d.board_id = $1 AND d.space_id = $2 AND d.kind = 'deck' AND d.trashed_at IS NULL
           ORDER BY d.created_at, d.id"#,
        board,
        space,
        viewer,
        TOP_BOX,
    )
    .fetch_all(db)
    .await?;
    let mut decks = Vec::with_capacity(rows.len());
    for row in rows {
        // The description is in the document.
        let read = space_docs::read(db, board, row.id).await?;
        let description = read.and_then(|read| deck_file(read.value)).map(|deck| deck.description);
        decks.push(DeckSummary {
            id: row.id,
            space_id: row.space_id,
            title: row.title,
            description: description.unwrap_or_default(),
            cards: row.cards,
            due: row.cards - row.waiting,
            learned: row.learned,
            updated_at: row.updated_at,
        });
    }
    Ok(decks)
}

/// A deck, in the trash or not (`trashed_at` says), with its cards and
/// `viewer`'s progress on each, and how the board's members are getting on
/// with it.
pub async fn deck(db: &PgPool, board: Uuid, id: Uuid, viewer: Uuid) -> sqlx::Result<Option<Deck>> {
    let Some(read) = space_docs::read(db, board, id).await? else {
        return Ok(None);
    };
    if read.kind.name() != DECK.name() {
        return Ok(None);
    }
    let Some(file) = deck_file(read.value) else {
        return Ok(None);
    };
    let progress: std::collections::HashMap<String, CardProgress> = sqlx::query!(
        "SELECT card_id, box, due_at, reviews, lapses FROM deck_progress WHERE deck_id = $1 AND user_id = $2",
        id,
        viewer,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| {
        (row.card_id, CardProgress { box_: row.r#box, due_at: row.due_at, reviews: row.reviews, lapses: row.lapses })
    })
    .collect();
    let cards = file
        .cards
        .into_iter()
        .map(|card| Card {
            progress: progress.get(&card.id).copied(),
            id: card.id,
            front: card.front,
            back: card.back,
            front_diagram: card.front_diagram,
            back_diagram: card.back_diagram,
        })
        .collect();
    Ok(Some(Deck {
        id,
        board_id: board,
        space_id: read.space,
        title: file.title,
        description: file.description,
        cards,
        members: members(db, board, id).await?,
        created_by: read.created_by,
        updated_at: read.updated_at,
        trashed_at: read.trashed_at,
    }))
}

/// The board's members who've studied the deck or taken its quiz, most
/// learned first.
async fn members(db: &PgPool, board: Uuid, deck: Uuid) -> sqlx::Result<Vec<MemberProgress>> {
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url,
                  count(p.card_id) AS "seen!",
                  count(p.card_id) FILTER (WHERE p.box >= $3) AS "learned!",
                  max(p.last_reviewed_at) AS last_reviewed,
                  q.correct AS "correct?", q.total AS "total?", q.created_at AS "quizzed?"
           FROM board_members m
           JOIN users u ON u.id = m.user_id
           LEFT JOIN deck_progress p
                  ON p.user_id = m.user_id AND p.deck_id = $2
                 AND p.card_id = ANY(ARRAY(SELECT unnest(item_ids) FROM space_docs WHERE id = $2))
           LEFT JOIN LATERAL (
               SELECT a.correct, a.total, a.created_at FROM quiz_attempts a
               WHERE a.deck_id = $2 AND a.user_id = m.user_id
               ORDER BY a.created_at DESC, a.id DESC LIMIT 1
           ) q ON true
           WHERE m.board_id = $1 AND m.joined_at IS NOT NULL
           GROUP BY u.id, q.correct, q.total, q.created_at
           HAVING count(p.card_id) > 0 OR q.total IS NOT NULL
           ORDER BY 5 DESC, 4 DESC, u.username NULLS LAST, u.id"#,
        board,
        deck,
        TOP_BOX,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| MemberProgress {
            user: PublicUser::new(row.id, row.username, row.avatar_url),
            seen: row.seen,
            learned: row.learned,
            last_quiz: row.correct.zip(row.total),
            last_studied: match (row.last_reviewed, row.quizzed) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            },
        })
        .collect())
}

/// The board's decks `viewer` can see, but those in the trash (or in a
/// space that is), by space and then in their order: what something can be
/// copied into. Callers keep those the viewer may change.
pub async fn deck_choices(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<DeckChoice>> {
    sqlx::query_as!(
        DeckChoice,
        r#"SELECT d.id, d.title, d.space_id, s.title AS space_title
           FROM space_docs d
           JOIN spaces s ON s.id = d.space_id
           WHERE d.board_id = $1 AND d.kind = 'deck' AND d.trashed_at IS NULL AND s.trashed_at IS NULL
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY s.position, s.created_at, s.id, d.created_at, d.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await
}

/// The decks in the board's trash, most recently trashed first; not those
/// in a space in the trash (they're in it with their space), nor in a
/// space `viewer` can't see.
pub async fn trashed_decks(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedDeck>> {
    let trashed = space_docs::trashed(db, board, &DECK, viewer).await?;
    Ok(trashed
        .into_iter()
        .map(|deck| TrashedDeck {
            id: deck.id,
            space_id: deck.space,
            title: deck.title,
            cards: i64::from(deck.size),
            trashed_at: deck.trashed_at,
            trashed_by: deck.trashed_by,
        })
        .collect())
}

/// The quizzes in the board's trash, as `trashed_decks`; not those whose
/// deck is in the trash: they're in it with it.
pub async fn trashed_quizzes(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedQuiz>> {
    let trashed = space_docs::trashed(db, board, &QUIZ, viewer).await?;
    Ok(trashed
        .into_iter()
        .filter_map(|quiz| {
            let (deck_id, deck_title) = quiz.parent?;
            Some(TrashedQuiz {
                id: quiz.id,
                deck_id,
                deck_title,
                space_id: quiz.space,
                title: quiz.title,
                questions: i64::from(quiz.size),
                trashed_at: quiz.trashed_at,
                trashed_by: quiz.trashed_by,
            })
        })
        .collect())
}

/// `user` got card `card` of `deck` right or not: it moves up a box or back
/// to the first (`models::study::next_box`), and is due again after its new
/// box's wait, or at once if missed. A miss counts as a lapse once the card
/// had been got right. Returns the card's progress now; `None` if there's
/// no such card, or its deck (or space) is in the trash.
pub async fn record_answer(
    db: &PgPool,
    board: Uuid,
    deck: Uuid,
    card: &str,
    user: Uuid,
    right: bool,
) -> sqlx::Result<Option<CardProgress>> {
    let mut tx = db.begin().await?;
    let live = sqlx::query_scalar!(
        "SELECT d.id FROM space_docs d JOIN spaces s ON s.id = d.space_id
         WHERE d.board_id = $1 AND d.id = $2 AND d.kind = 'deck' AND $3 = ANY(d.item_ids)
           AND d.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        deck,
        card,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if live.is_none() {
        return Ok(None);
    }
    let current = sqlx::query_scalar!(
        "SELECT box FROM deck_progress WHERE user_id = $1 AND deck_id = $2 AND card_id = $3 FOR UPDATE",
        user,
        deck,
        card,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let box_ = next_box(current, right);
    let due_at = due_after(box_, right, Utc::now());
    let lapsed = !right && current.is_some_and(|box_| box_ >= 2);
    let row = sqlx::query!(
        r#"INSERT INTO deck_progress (user_id, deck_id, card_id, box, due_at, reviews, lapses, last_reviewed_at)
           VALUES ($1, $2, $3, $4, $5, 1, $6, now())
           ON CONFLICT (user_id, deck_id, card_id) DO UPDATE
           SET box = EXCLUDED.box, due_at = EXCLUDED.due_at, reviews = deck_progress.reviews + 1,
               lapses = deck_progress.lapses + EXCLUDED.lapses, last_reviewed_at = now()
           RETURNING box, due_at, reviews, lapses"#,
        user,
        deck,
        card,
        box_,
        due_at,
        i32::from(lapsed),
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(CardProgress { box_: row.r#box, due_at: row.due_at, reviews: row.reviews, lapses: row.lapses }))
}

/// Keeps a finished quiz's score: one of the deck's saved quizzes (`quiz`),
/// or a quick one made from its cards (`None`). False if there's no such
/// deck, or it (or its space) is in the trash, or the quiz isn't the
/// deck's, is in the trash or has fewer questions than `total`.
/// `correct <= total`, and `total > 0`, are already checked.
pub async fn record_quiz(
    db: &PgPool,
    board: Uuid,
    deck: Uuid,
    user: Uuid,
    quiz: Option<Uuid>,
    correct: i16,
    total: i16,
) -> sqlx::Result<bool> {
    sqlx::query!(
        "INSERT INTO quiz_attempts (deck_id, user_id, quiz_id, correct, total)
         SELECT d.id, $3, $6, $4, $5 FROM space_docs d JOIN spaces s ON s.id = d.space_id
         WHERE d.board_id = $1 AND d.id = $2 AND d.kind = 'deck' AND d.trashed_at IS NULL AND s.trashed_at IS NULL
           AND ($6::uuid IS NULL
                OR EXISTS (SELECT 1 FROM space_docs q
                           WHERE q.id = $6 AND q.kind = 'quiz' AND q.parent_id = d.id AND q.trashed_at IS NULL
                             AND q.size >= $5::smallint))",
        board,
        deck,
        user,
        correct,
        total,
        quiz,
    )
    .one(db)
    .await
}

/// A deck's saved quizzes, but those in the trash, in the order they were
/// made, with `viewer`'s latest score on each. Empty if there's no such
/// deck on the board.
pub async fn quizzes(db: &PgPool, board: Uuid, deck: Uuid, viewer: Uuid) -> sqlx::Result<Vec<QuizSummary>> {
    quizzes_in(db, board, Some(deck), None, viewer).await
}

/// The saved quizzes of a space's decks, as `quizzes` has a deck's, deck
/// by deck in their order. Not those of decks in the trash.
pub async fn space_quizzes(db: &PgPool, board: Uuid, space: Uuid, viewer: Uuid) -> sqlx::Result<Vec<QuizSummary>> {
    quizzes_in(db, board, None, Some(space), viewer).await
}

/// `quizzes` and `space_quizzes`: those of `deck`, or of `space`'s decks.
async fn quizzes_in(
    db: &PgPool,
    board: Uuid,
    deck: Option<Uuid>,
    space: Option<Uuid>,
    viewer: Uuid,
) -> sqlx::Result<Vec<QuizSummary>> {
    let rows = sqlx::query!(
        r#"SELECT q.id, d.id AS deck_id, q.title, q.updated_at, q.size::int8 AS "questions!",
                  (SELECT count(*) FROM quiz_attempts a WHERE a.quiz_id = q.id) AS "taken!",
                  (SELECT ARRAY[a.correct, a.total] FROM quiz_attempts a
                   WHERE a.quiz_id = q.id AND a.user_id = $3
                   ORDER BY a.created_at DESC, a.id DESC LIMIT 1) AS "last_score?: Vec<i16>",
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS "u_avatar_url?"
           FROM space_docs q
           JOIN space_docs d ON d.id = q.parent_id
           LEFT JOIN users u ON u.id = q.created_by
           WHERE q.board_id = $1 AND q.kind = 'quiz' AND q.trashed_at IS NULL
             AND ($2::uuid IS NULL OR d.id = $2)
             AND ($4::uuid IS NULL OR (d.space_id = $4 AND d.trashed_at IS NULL))
           ORDER BY d.created_at, d.id, q.created_at, q.id"#,
        board,
        deck,
        viewer,
        space,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| QuizSummary {
            id: row.id,
            deck_id: row.deck_id,
            title: row.title,
            questions: row.questions,
            created_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
            updated_at: row.updated_at,
            last_score: match row.last_score.as_deref() {
                Some(&[correct, total]) => Some((correct, total)),
                _ => None,
            },
            taken: row.taken,
        })
        .collect())
}

/// A saved quiz, in the trash or not (`trashed_at` says; one in there
/// with its deck doesn't). `None` if there's no such quiz on the board.
pub async fn quiz(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Quiz>> {
    let Some(read) = space_docs::read(db, board, id).await? else {
        return Ok(None);
    };
    let (Some(deck), true) = (read.parent, read.kind.name() == QUIZ.name()) else {
        return Ok(None);
    };
    let Ok(file) = serde_json::from_value::<QuizInput>(read.value) else {
        return Ok(None);
    };
    Ok(Some(Quiz {
        id,
        board_id: board,
        deck_id: deck,
        title: file.title,
        questions: file.questions,
        created_by: read.created_by,
        updated_at: read.updated_at,
        trashed_at: read.trashed_at,
    }))
}

/// The id of a saved quiz of `deck` asking exactly `questions`, if it has
/// one out of the trash: what copying a quiz there would make.
pub async fn same_quiz(db: &PgPool, board: Uuid, deck: Uuid, questions: &QuizInput) -> sqlx::Result<Option<Uuid>> {
    let ids = sqlx::query_scalar!(
        "SELECT id FROM space_docs
         WHERE board_id = $1 AND parent_id = $2 AND kind = 'quiz' AND trashed_at IS NULL AND size = $3
         ORDER BY created_at, id",
        board,
        deck,
        i32::try_from(questions.questions.len()).unwrap_or(i32::MAX),
    )
    .fetch_all(db)
    .await?;
    for id in ids {
        if quiz(db, board, id).await?.is_some_and(|quiz| quiz.questions == questions.questions) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// Forgets `user`'s progress through the deck's cards, so every card is
/// new to them again. Their quiz scores stay. False if there's no such
/// deck on the board.
pub async fn reset_progress(db: &PgPool, board: Uuid, deck: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let found =
        sqlx::query_scalar!("SELECT id FROM space_docs WHERE board_id = $1 AND id = $2 AND kind = 'deck'", board, deck)
            .fetch_optional(db)
            .await?;
    if found.is_none() {
        return Ok(false);
    }
    sqlx::query!("DELETE FROM deck_progress WHERE user_id = $1 AND deck_id = $2", user, deck).execute(db).await?;
    Ok(true)
}

/// A picture put on one of the board's cards, already re-encoded, and its
/// id.
pub async fn save_card_image(
    db: &PgPool,
    id: Uuid,
    board: Uuid,
    by: Uuid,
    content_type: &str,
    object_key: &str,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO card_images (id, board_id, uploader_id, content_type, object_key) VALUES ($1, $2, $3, $4, $5)",
        id,
        board,
        by,
        content_type,
        object_key,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// How many card pictures someone has put up in the past hour.
pub async fn card_images_last_hour(db: &PgPool, by: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM card_images
           WHERE uploader_id = $1 AND created_at > now() - interval '1 hour'"#,
        by,
    )
    .fetch_one(db)
    .await
}

/// A card picture (or a page's: they share the store): its type and the
/// object its bytes are, for `viewer` if they're on its board, or for anyone if it's shown in
/// something public on its board (a card of a public deck, a page or
/// presentation in a public space). `None` for a picture that isn't there
/// and one they can't see alike.
pub async fn card_image(db: &PgPool, id: Uuid, viewer: Option<Uuid>) -> sqlx::Result<Option<(String, String)>> {
    // As the Markdown has it (`models::study::card_image_url`).
    let shown = format!("%{}%", super::pages::like_escape(&models::study::card_image_url(id)));
    let row = sqlx::query!(
        r#"SELECT i.content_type, i.object_key FROM card_images i
           WHERE i.id = $1
             AND (EXISTS (SELECT 1 FROM board_members m WHERE m.board_id = i.board_id AND m.user_id = $2)
                  OR EXISTS (SELECT 1 FROM space_docs d JOIN spaces s ON s.id = d.space_id
                             WHERE d.board_id = i.board_id AND d.kind = 'deck' AND s.is_public
                               AND s.trashed_at IS NULL AND d.trashed_at IS NULL AND d.plain_text LIKE $3)
                  OR EXISTS (SELECT 1 FROM board_pages p JOIN spaces s ON s.id = p.space_id
                             WHERE p.board_id = i.board_id AND s.is_public AND s.trashed_at IS NULL
                               AND p.trashed_at IS NULL AND NOT page_limited(p.id) AND p.body LIKE $3)
                  OR EXISTS (SELECT 1 FROM presentations p JOIN spaces s ON s.id = p.space_id
                             WHERE p.board_id = i.board_id AND s.is_public AND s.trashed_at IS NULL
                               AND p.trashed_at IS NULL AND p.doc::text LIKE $3))"#,
        id,
        viewer,
        shown,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| (row.content_type, row.object_key)))
}
