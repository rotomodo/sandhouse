//! Study spaces: what's kept beside their decks and saved quizzes, which
//! are space documents (`models::study::DECK`, `QUIZ`) that apps write on
//! the device (`db::sync`): each member's progress through the cards and
//! their quiz scores. Callers check the person is on the board and may do
//! what they ask; decks and quizzes are found by board and id, so one
//! board's can't be reached through another's.
//!
//! A deck in the trash takes its quizzes along and can't be studied; a
//! deck whose space is in the trash is out of sight the same way.
//!
//! Progress is per person per card (`deck_progress`, by the card's id in
//! its deck): no row is a card you haven't studied. A card deleted from
//! its deck leaves its rows, which counts skip (they go through the deck's
//! `item_ids`); they come back with it if it does. Quizzes don't move
//! cards between boxes; each one finished is kept (`quiz_attempts`) for
//! "your last score".

use chrono::Utc;
use sqlx::{PgPool, types::Uuid};

use super::{Affects, space_docs};
use models::{
    page::PAGE,
    slides::PRESENTATION,
    space_doc::Kind,
    study::{
        CardProgress, DECK, DeckFile, DeckRecords, DeckStanding, MemberProgress, QUIZ, QuizInput, QuizScore,
        SpaceRecords, TOP_BOX, due_after, next_box,
    },
    user::PublicUser,
};

/// Deck `id`'s document, in the trash or not; `None` if there's no such
/// deck on the board. A deck whose document doesn't read as a `DeckFile`
/// (which its kind's rules rule out) is an error, not "no such deck".
pub async fn deck(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<DeckFile>> {
    Ok(space_docs::read_as::<DeckFile>(db, board, id, &DECK).await?.map(|(deck, _)| deck))
}

/// `viewer`'s standing on each deck in a study space but those in the
/// trash, and their scores on those decks' quizzes. Empty if the space
/// isn't one of the board's.
pub async fn space_records(db: &PgPool, board: Uuid, space: Uuid, viewer: Uuid) -> sqlx::Result<SpaceRecords> {
    let rows = sqlx::query!(
        r#"SELECT d.id,
                  (SELECT count(*) FROM deck_progress p
                   WHERE p.deck_id = d.id AND p.user_id = $3 AND p.card_id = ANY(d.item_ids)
                     AND p.due_at > now()) AS "waiting!",
                  (SELECT count(*) FROM deck_progress p
                   WHERE p.deck_id = d.id AND p.user_id = $3 AND p.card_id = ANY(d.item_ids)
                     AND p.box >= $4) AS "learned!"
           FROM space_docs d
           WHERE d.board_id = $1 AND d.space_id = $2 AND d.kind = $5 AND d.trashed_at IS NULL"#,
        board,
        space,
        viewer,
        TOP_BOX,
        DECK.name(),
    )
    .fetch_all(db)
    .await?;
    let decks = rows.into_iter().map(|row| DeckStanding { deck: row.id, waiting: row.waiting, learned: row.learned });
    let quizzes = scores(db, board, None, Some(space), viewer).await?;
    Ok(SpaceRecords { decks: decks.collect(), quizzes })
}

/// What's kept beside deck `deck`'s document: `viewer`'s progress on its
/// cards, how the board's members are getting on with it, and `viewer`'s
/// scores on its quizzes.
pub async fn deck_records(db: &PgPool, board: Uuid, deck: Uuid, viewer: Uuid) -> sqlx::Result<DeckRecords> {
    let cards = sqlx::query!(
        "SELECT p.card_id, p.box, p.due_at, p.reviews, p.lapses FROM deck_progress p
         JOIN space_docs d ON d.id = p.deck_id
         WHERE d.board_id = $1 AND p.deck_id = $2 AND p.user_id = $3",
        board,
        deck,
        viewer,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| {
        (row.card_id, CardProgress { box_: row.r#box, due_at: row.due_at, reviews: row.reviews, lapses: row.lapses })
    })
    .collect();
    Ok(DeckRecords {
        cards,
        members: members(db, board, deck).await?,
        quizzes: scores(db, board, Some(deck), None, viewer).await?,
    })
}

/// `viewer`'s latest score on each saved quiz of `deck`, or of `space`'s
/// decks, but those in the trash, and how many times each was finished.
async fn scores(
    db: &PgPool,
    board: Uuid,
    deck: Option<Uuid>,
    space: Option<Uuid>,
    viewer: Uuid,
) -> sqlx::Result<Vec<QuizScore>> {
    let rows = sqlx::query!(
        r#"SELECT q.id,
                  (SELECT count(*) FROM quiz_attempts a WHERE a.quiz_id = q.id) AS "taken!",
                  (SELECT ARRAY[a.correct, a.total] FROM quiz_attempts a
                   WHERE a.quiz_id = q.id AND a.user_id = $3
                   ORDER BY a.created_at DESC, a.id DESC LIMIT 1) AS "last_score?: Vec<i16>"
           FROM space_docs q
           JOIN space_docs d ON d.id = q.parent_id
           WHERE q.board_id = $1 AND q.kind = $5 AND q.trashed_at IS NULL
             AND ($2::uuid IS NULL OR d.id = $2)
             AND ($4::uuid IS NULL OR (d.space_id = $4 AND d.trashed_at IS NULL))"#,
        board,
        deck,
        viewer,
        space,
        QUIZ.name(),
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| QuizScore {
            quiz: row.id,
            last_score: match row.last_score.as_deref() {
                Some(&[correct, total]) => Some((correct, total)),
                _ => None,
            },
            taken: row.taken,
        })
        .collect())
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
         WHERE d.board_id = $1 AND d.id = $2 AND d.kind = $4 AND $3 = ANY(d.item_ids)
           AND d.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        deck,
        card,
        DECK.name(),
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
         WHERE d.board_id = $1 AND d.id = $2 AND d.kind = $7 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
           AND ($6::uuid IS NULL
                OR EXISTS (SELECT 1 FROM space_docs q
                           WHERE q.id = $6 AND q.kind = $8 AND q.parent_id = d.id AND q.trashed_at IS NULL
                             AND q.size >= $5::smallint))",
        board,
        deck,
        user,
        correct,
        total,
        quiz,
        DECK.name(),
        QUIZ.name(),
    )
    .one(db)
    .await
}

/// A saved quiz's deck and document, in the trash or not. `None` if
/// there's no such quiz on the board.
pub async fn quiz(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<(Uuid, QuizInput)>> {
    let quiz = space_docs::read_as::<QuizInput>(db, board, id, &QUIZ).await?;
    Ok(quiz.and_then(|(file, read)| Some((read.parent?, file))))
}

/// Forgets `user`'s progress through the deck's cards, so every card is
/// new to them again. Their quiz scores stay. False if there's no such
/// deck on the board.
pub async fn reset_progress(db: &PgPool, board: Uuid, deck: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let found = sqlx::query_scalar!(
        "SELECT id FROM space_docs WHERE board_id = $1 AND id = $2 AND kind = $3",
        board,
        deck,
        DECK.name(),
    )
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

/// The kinds of document whose pictures are in `card_images`, by name:
/// decks', presentations' and pages'.
fn pictured() -> [&'static str; 3] {
    [DECK.name(), PRESENTATION.name(), PAGE.name()]
}

/// A card picture (or a page's: they share the store): its type and the
/// object its bytes are, for `viewer` if they're on its board, or for anyone if it's shown in
/// something public on its board (a card of a public deck, a page or
/// presentation in a public space). `None` for a picture that isn't there
/// and one they can't see alike.
pub async fn card_image(db: &PgPool, id: Uuid, viewer: Option<Uuid>) -> sqlx::Result<Option<(String, String)>> {
    // As the Markdown has it (`models::study::card_image_url`).
    let shown = format!("%{}%", super::like_escape(&models::study::card_image_url(id)));
    let pictured = pictured();
    let row = sqlx::query!(
        r#"SELECT i.content_type, i.object_key FROM card_images i
           WHERE i.id = $1
             AND (EXISTS (SELECT 1 FROM board_members m WHERE m.board_id = i.board_id AND m.user_id = $2)
                  OR EXISTS (SELECT 1 FROM space_docs d JOIN spaces s ON s.id = d.space_id
                             WHERE d.board_id = i.board_id AND d.kind = ANY($4) AND s.is_public
                               AND s.trashed_at IS NULL AND d.trashed_at IS NULL AND d.plain_text LIKE $3))"#,
        id,
        viewer,
        shown,
        &pictured as &[&str],
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| (row.content_type, row.object_key)))
}

/// `card_image` for each of `ids` that `viewer` may see, as `(id, object)`,
/// in one query (in no particular order): a page's pictures, for its PDF.
pub async fn card_image_objects(db: &PgPool, ids: &[Uuid], viewer: Option<Uuid>) -> sqlx::Result<Vec<(Uuid, String)>> {
    let shown: Vec<String> =
        ids.iter().map(|id| format!("%{}%", super::pages::like_escape(&models::study::card_image_url(*id)))).collect();
    let pictured = pictured();
    let rows = sqlx::query!(
        r#"SELECT i.id AS "id!", i.object_key AS "object_key!"
           FROM unnest($1::uuid[], $3::text[]) AS w (id, shown)
           JOIN card_images i ON i.id = w.id
           WHERE EXISTS (SELECT 1 FROM board_members m WHERE m.board_id = i.board_id AND m.user_id = $2)
              OR EXISTS (SELECT 1 FROM space_docs d JOIN spaces s ON s.id = d.space_id
                         WHERE d.board_id = i.board_id AND d.kind = ANY($4) AND s.is_public
                           AND s.trashed_at IS NULL AND d.trashed_at IS NULL AND d.plain_text LIKE w.shown)"#,
        ids,
        viewer,
        &shown,
        &pictured as &[&str],
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row.object_key)).collect())
}
