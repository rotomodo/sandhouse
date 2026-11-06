//! Study spaces' decks, cards and each member's progress (see
//! `models::study`). Callers check the person is on the board and may do
//! what they ask (see `api::boards::ensure_can`); decks and cards are found
//! by board and id, so one board's can't be reached through another's.
//!
//! A deck in the trash takes its cards along and can't be changed or
//! studied; it can still be opened, put back or deleted for good. A deck
//! whose space is in the trash is out of sight the same way (see
//! `db::spaces`). Decks keep the order they were made in, and cards the
//! order they were added in.
//!
//! Progress is per person per card (`study_progress`): no row is a card
//! you haven't studied. Quizzes don't move cards between boxes; each one
//! finished is kept (`study_quiz_attempts`) for "your last score".
//!
//! A deck can include others (`study_deck_includes`), and has their cards
//! as well as its own: the same cards, so progress on one is progress on
//! both. Which it has, for a viewer, is `study_deck_reach` (in its
//! migration): what's in the trash, or can't be seen, is left out, with
//! what's under it. Including never makes a loop (`include_deck`).
//!
//! Saved quizzes include others the same way (`study_quiz_includes`,
//! `study_quiz_reach`), and ask their questions after their own.
//!
//! A deck's saved quizzes (`study_quizzes`) go with it, like its cards:
//! into the trash and out, and deleted with it. They go in the trash on
//! their own too, as decks do.

use chrono::Utc;
use sqlx::{
    Acquire, PgExecutor, PgPool, Postgres,
    types::{Json, Uuid},
};

use models::{
    diagram::DiagramDoc,
    study::{
        Card, CardInput, CardProgress, Deck, DeckChoice, DeckSummary, IncludedDeck, IncludedQuiz, MAX_INCLUDES,
        MemberProgress, Quiz, QuizChoice, QuizInput, QuizQuestion, QuizSummary, TOP_BOX, TrashedDeck, TrashedQuiz,
        due_after, next_box,
    },
    user::PublicUser,
};
use super::{Affects, trash::trash_ops};

/// The decks in a study space, but those in the trash, in their order,
/// with `viewer`'s due and learned counts over every card each has (its
/// own and its included decks'). Empty if the space isn't one of the
/// board's.
pub async fn decks(db: &PgPool, board: Uuid, space: Uuid, viewer: Uuid) -> sqlx::Result<Vec<DeckSummary>> {
    sqlx::query_as!(
        DeckSummary,
        r#"SELECT d.id, d.space_id, d.title, d.description, d.updated_at,
                  counts.cards AS "cards!", counts.due AS "due!", counts.learned AS "learned!",
                  (SELECT count(*) FROM study_deck_reach(d.id, $3) r WHERE r.deck_id = r.via) AS "included!"
           FROM study_decks d
           CROSS JOIN LATERAL (
               SELECT count(*) AS cards,
                      count(*) FILTER (WHERE p.card_id IS NULL OR p.due_at <= now()) AS due,
                      count(*) FILTER (WHERE p.box >= $4) AS learned
               FROM study_cards c
               LEFT JOIN study_progress p ON p.card_id = c.id AND p.user_id = $3
               WHERE c.deck_id IN (SELECT r.deck_id FROM study_deck_reach(d.id, $3) r)
           ) counts
           WHERE d.board_id = $1 AND d.space_id = $2 AND d.trashed_at IS NULL
           ORDER BY d.position, d.created_at, d.id"#,
        board,
        space,
        viewer,
        TOP_BOX,
    )
    .fetch_all(db)
    .await
}

/// Adds a deck after the others in `space`, and returns its id. `None` if
/// the space isn't one of the board's study spaces, or is in the trash.
/// Already validated.
pub async fn create_deck(
    db: impl PgExecutor<'_>,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    title: &str,
    description: &str,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "INSERT INTO study_decks (board_id, space_id, title, description, created_by, position)
         SELECT $1, $2, $3, $4, $5,
                (SELECT COALESCE(max(position), -1) + 1 FROM study_decks WHERE space_id = $2)
         WHERE EXISTS (SELECT 1 FROM spaces
                       WHERE id = $2 AND board_id = $1 AND kind = 'study' AND trashed_at IS NULL)
         RETURNING id",
        board,
        space,
        title,
        description,
        by,
    )
    .fetch_optional(db)
    .await
}

/// A deck, in the trash or not (`trashed_at` says), with its cards and
/// `viewer`'s progress on each, and how the board's members are getting on
/// with it.
pub async fn deck(db: &PgPool, board: Uuid, id: Uuid, viewer: Uuid) -> sqlx::Result<Option<Deck>> {
    let Some(row) = sqlx::query!(
        r#"SELECT d.id, d.board_id, d.space_id, d.title, d.description, d.updated_at, d.trashed_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM study_decks d
           LEFT JOIN users u ON u.id = d.created_by
           WHERE d.board_id = $1 AND d.id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };

    // Its own first, then each included deck's in the order it's
    // included (what's under one coming with it), each deck's in order.
    let cards = sqlx::query!(
        r#"SELECT c.id, c.front, c.back, r.via,
                  c.front_diagram AS "front_diagram: Json<DiagramDoc>", c.back_diagram AS "back_diagram: Json<DiagramDoc>",
                  p.box AS "box_?", p.due_at AS "due_at?", p.reviews AS "reviews?", p.lapses AS "lapses?"
           FROM study_deck_reach($1, $2) r
           JOIN study_cards c ON c.deck_id = r.deck_id
           JOIN study_decks d ON d.id = c.deck_id
           LEFT JOIN study_deck_includes top ON top.deck_id = $1 AND top.included_id = r.via
           LEFT JOIN study_progress p ON p.card_id = c.id AND p.user_id = $2
           ORDER BY r.via IS NOT NULL, top.position, top.added_at, r.via, d.created_at, d.id,
                    c.position, c.created_at, c.id"#,
        id,
        viewer,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|card| Card {
        id: card.id,
        front: card.front,
        back: card.back,
        front_diagram: card.front_diagram.map(|doc| doc.0),
        back_diagram: card.back_diagram.map(|doc| doc.0),
        progress: match (card.box_, card.due_at, card.reviews, card.lapses) {
            (Some(box_), Some(due_at), Some(reviews), Some(lapses)) => Some(CardProgress { box_, due_at, reviews, lapses }),
            _ => None,
        },
        from: card.via,
    })
    .collect();

    Ok(Some(Deck {
        id: row.id,
        board_id: row.board_id,
        space_id: row.space_id,
        title: row.title,
        description: row.description,
        cards,
        includes: includes(db, id, viewer).await?,
        members: members(db, board, id, viewer).await?,
        created_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        updated_at: row.updated_at,
        trashed_at: row.trashed_at,
    }))
}

/// The decks `deck` includes itself that `viewer` can see, in order, with
/// how many cards each brings them.
async fn includes(db: &PgPool, deck: Uuid, viewer: Uuid) -> sqlx::Result<Vec<IncludedDeck>> {
    sqlx::query_as!(
        IncludedDeck,
        r#"SELECT d.id, d.space_id, d.title,
                  (d.trashed_at IS NOT NULL OR s.trashed_at IS NOT NULL) AS "trashed!",
                  CASE WHEN d.trashed_at IS NULL AND s.trashed_at IS NULL
                       THEN (SELECT count(*) FROM study_cards c
                             WHERE c.deck_id IN (SELECT r.deck_id FROM study_deck_reach(d.id, $2) r))
                       ELSE 0 END AS "cards!"
           FROM study_deck_includes i
           JOIN study_decks d ON d.id = i.included_id
           JOIN spaces s ON s.id = d.space_id
           WHERE i.deck_id = $1 AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY i.position, i.added_at, d.id"#,
        deck,
        viewer,
    )
    .fetch_all(db)
    .await
}

/// The board's members who've studied the deck (any card it has, as
/// `viewer` sees them) or taken its quizzes, most learned first.
async fn members(db: &PgPool, board: Uuid, deck: Uuid, viewer: Uuid) -> sqlx::Result<Vec<MemberProgress>> {
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url,
                  count(p.card_id) AS "seen!",
                  count(p.card_id) FILTER (WHERE p.box >= $3) AS "learned!",
                  max(p.last_reviewed_at) AS last_reviewed,
                  q.correct AS "correct?", q.total AS "total?", q.created_at AS "quizzed?"
           FROM board_members m
           JOIN users u ON u.id = m.user_id
           LEFT JOIN study_progress p
                  ON p.user_id = m.user_id
                 AND p.card_id IN (SELECT c.id FROM study_cards c
                                   WHERE c.deck_id IN (SELECT r.deck_id FROM study_deck_reach($2, $4) r))
           LEFT JOIN LATERAL (
               SELECT a.correct, a.total, a.created_at FROM study_quiz_attempts a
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
        viewer,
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

/// A new title and description. False if there's no such deck, or it (or
/// its space) is in the trash. Already validated.
pub async fn update_deck(db: &PgPool, board: Uuid, id: Uuid, title: &str, description: &str) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE study_decks d SET title = $3, description = $4
         WHERE d.board_id = $1 AND d.id = $2 AND d.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = d.space_id AND s.trashed_at IS NULL)",
        board,
        id,
        title,
        description,
    )
    .one(db)
    .await
}

/// A new title, the description left as it is. False as for
/// `update_deck`. Already validated.
pub async fn rename_deck(db: &PgPool, board: Uuid, id: Uuid, title: &str) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE study_decks d SET title = $3
         WHERE d.board_id = $1 AND d.id = $2 AND d.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = d.space_id AND s.trashed_at IS NULL)",
        board,
        id,
        title,
    )
    .one(db)
    .await
}

/// The board's decks `viewer` can see, but those in the trash (or in a
/// space that is), by space and then in their order: what something can be
/// copied into. Callers keep those the viewer may change.
pub async fn deck_choices(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<DeckChoice>> {
    sqlx::query_as!(
        DeckChoice,
        r#"SELECT d.id, d.title, d.space_id, s.title AS space_title
           FROM study_decks d
           JOIN spaces s ON s.id = d.space_id
           WHERE d.board_id = $1 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY s.position, s.created_at, s.id, d.position, d.created_at, d.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await
}

/// Copies every card `from` has for `by` (its own, then its included
/// decks'; text and drawings, not anyone's progress) to the end of `to`,
/// in order, but those that are `to`'s already, and returns how many.
/// `None` if either deck isn't on the board, or `to` (or its space) is in
/// the trash.
pub async fn copy_cards(db: &PgPool, board: Uuid, from: Uuid, to: Uuid, by: Uuid) -> sqlx::Result<Option<i64>> {
    let mut tx = db.begin().await?;
    // Locked, as for `add_cards`, so positions aren't shared.
    let live = sqlx::query_scalar!(
        "SELECT d.id FROM study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE d.board_id = $1 AND d.id = $2 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
         FOR NO KEY UPDATE OF d",
        board,
        to,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let source = sqlx::query_scalar!("SELECT id FROM study_decks WHERE board_id = $1 AND id = $2", board, from)
        .fetch_optional(&mut *tx)
        .await?;
    if live.is_none() || source.is_none() {
        return Ok(None);
    }
    let copied = sqlx::query!(
        "INSERT INTO study_cards (deck_id, front, back, front_diagram, back_diagram, created_by, position)
         SELECT $2, c.front, c.back, c.front_diagram, c.back_diagram, $3,
                (SELECT COALESCE(max(position), -1) FROM study_cards WHERE deck_id = $2)
                    + row_number() OVER (ORDER BY c.deck_id <> $1, d.created_at, d.id, c.position, c.created_at, c.id)::int
         FROM study_cards c
         JOIN study_decks d ON d.id = c.deck_id
         WHERE c.deck_id IN (SELECT r.deck_id FROM study_deck_reach($1, $3) r) AND c.deck_id <> $2",
        from,
        to,
        by,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if copied > 0 {
        touch(&mut tx, to).await?;
    }
    tx.commit().await?;
    Ok(Some(copied as i64))
}

/// What came of including one deck in another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Included {
    /// It's included now (or was already).
    Yes,
    /// Either deck isn't on the board, or the one including is in the
    /// trash (or its space is), or the one included is.
    Missing,
    /// The one included has the other in it already, however far down
    /// (or they're the same): including it would make a loop.
    Loop,
    /// The deck includes `MAX_INCLUDES` already.
    Full,
}

/// Includes `included` in `deck`, after the others it includes. Already
/// allowed. One at a time per board, so two at once can't make a loop
/// between them.
pub async fn include_deck(db: &PgPool, board: Uuid, deck: Uuid, included: Uuid, by: Uuid) -> sqlx::Result<Included> {
    let mut tx = db.begin().await?;
    // The board's row, locked: everything that changes its includes waits
    // its turn, without holding up anything else on the board.
    sqlx::query!("SELECT id FROM boards WHERE id = $1 FOR NO KEY UPDATE", board).fetch_optional(&mut *tx).await?;
    let live = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM study_decks d JOIN spaces s ON s.id = d.space_id
           WHERE d.board_id = $1 AND d.id IN ($2, $3) AND d.trashed_at IS NULL AND s.trashed_at IS NULL"#,
        board,
        deck,
        included,
    )
    .fetch_one(&mut *tx)
    .await?;
    if deck == included {
        return Ok(Included::Loop);
    }
    if live < 2 {
        return Ok(Included::Missing);
    }
    // Everything under `included`, trash and all (a deck put back brings
    // its includes back): `deck` mustn't be there.
    let looped = sqlx::query_scalar!(
        r#"WITH RECURSIVE under (id) AS (
               SELECT $1::uuid
               UNION
               SELECT i.included_id FROM study_deck_includes i JOIN under u ON i.deck_id = u.id
           )
           SELECT EXISTS (SELECT 1 FROM under WHERE id = $2) AS "looped!""#,
        included,
        deck,
    )
    .fetch_one(&mut *tx)
    .await?;
    if looped {
        return Ok(Included::Loop);
    }
    let has = sqlx::query!(
        r#"SELECT coalesce(bool_or(included_id = $2), false) AS "already!", count(*) AS "count!"
           FROM study_deck_includes WHERE deck_id = $1"#,
        deck,
        included,
    )
    .fetch_one(&mut *tx)
    .await?;
    if has.already {
        return Ok(Included::Yes);
    }
    if has.count as usize >= MAX_INCLUDES {
        return Ok(Included::Full);
    }
    sqlx::query!(
        "INSERT INTO study_deck_includes (board_id, deck_id, included_id, added_by, position)
         SELECT $1, $2, $3, $4, COALESCE(max(position), -1) + 1 FROM study_deck_includes WHERE deck_id = $2",
        board,
        deck,
        included,
        by,
    )
    .execute(&mut *tx)
    .await?;
    touch(&mut tx, deck).await?;
    tx.commit().await?;
    Ok(Included::Yes)
}

/// Stops `deck` including `included`; their cards stay where they are.
/// False if it doesn't, or `deck` (or its space) is in the trash.
pub async fn remove_include(db: &PgPool, board: Uuid, deck: Uuid, included: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let gone = sqlx::query!(
        "DELETE FROM study_deck_includes i
         USING study_decks d, spaces s
         WHERE i.deck_id = $2 AND i.included_id = $3 AND i.board_id = $1
           AND d.id = i.deck_id AND d.trashed_at IS NULL AND s.id = d.space_id AND s.trashed_at IS NULL",
        board,
        deck,
        included,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    if gone {
        touch(&mut tx, deck).await?;
    }
    tx.commit().await?;
    Ok(gone)
}

trash_ops! { "study_decks", "id": Uuid;
    /// Moves a deck, with its cards, to the trash. False if there's no such
    /// deck, or it's there already.
    trash => pub trash_deck;
    /// Takes a deck out of the trash. False if there's no such deck there.
    restore => pub restore_deck;
    /// Deletes a deck for good, with its cards and everyone's progress.
    /// Only from the trash: false if there's no such deck there.
    delete => pub delete_deck;
}

/// The decks in the board's trash, most recently trashed first. Not those
/// in a space that's in the trash: they're in it with their space. Nor
/// those in someone else's private space.
pub async fn trashed_decks(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedDeck>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.title, d.trashed_at AS "trashed_at!",
                  (SELECT count(*) FROM study_cards c WHERE c.deck_id = d.id) AS "cards!",
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM study_decks d
           JOIN spaces s ON s.id = d.space_id
           LEFT JOIN users u ON u.id = d.trashed_by
           WHERE d.board_id = $1 AND d.trashed_at IS NOT NULL AND s.trashed_at IS NULL
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY d.trashed_at DESC, d.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedDeck {
            id: row.id,
            space_id: row.space_id,
            title: row.title,
            cards: row.cards,
            trashed_at: row.trashed_at,
            trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        })
        .collect())
}

/// Adds cards after the deck's others, in the order given, and returns
/// them. `None` if there's no such deck, or it (or its space) is in the
/// trash. Already validated.
pub async fn add_cards(
    db: impl Acquire<'_, Database = Postgres>,
    board: Uuid,
    deck: Uuid,
    by: Uuid,
    cards: &[CardInput],
) -> sqlx::Result<Option<Vec<Card>>> {
    let mut tx = db.begin().await?;
    // Locked, so two pastes at once don't share positions.
    let live = sqlx::query_scalar!(
        "SELECT d.id FROM study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE d.board_id = $1 AND d.id = $2 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
         FOR NO KEY UPDATE OF d",
        board,
        deck,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if live.is_none() {
        return Ok(None);
    }
    let fronts: Vec<String> = cards.iter().map(|card| card.front.clone()).collect();
    let backs: Vec<String> = cards.iter().map(|card| card.back.clone()).collect();
    let front_diagrams: Vec<Option<Json<DiagramDoc>>> = cards.iter().map(|card| card.front_diagram.clone().map(Json)).collect();
    let back_diagrams: Vec<Option<Json<DiagramDoc>>> = cards.iter().map(|card| card.back_diagram.clone().map(Json)).collect();
    let mut rows = sqlx::query!(
        r#"INSERT INTO study_cards (deck_id, front, back, front_diagram, back_diagram, created_by, position)
           SELECT $1, t.front, t.back, t.front_diagram, t.back_diagram, $6,
                  (SELECT COALESCE(max(position), -1) FROM study_cards WHERE deck_id = $1) + t.n::int
           FROM unnest($2::text[], $3::text[], $4::jsonb[], $5::jsonb[])
                WITH ORDINALITY AS t (front, back, front_diagram, back_diagram, n)
           RETURNING id, position"#,
        deck,
        &fronts,
        &backs,
        &front_diagrams as _,
        &back_diagrams as _,
        by,
    )
    .fetch_all(&mut *tx)
    .await?;
    rows.sort_by_key(|row| row.position);
    touch(&mut tx, deck).await?;
    tx.commit().await?;
    // Returned in the order inserted, which is the order given.
    Ok(Some(rows.into_iter().zip(cards).map(|(row, card)| card.clone().into_card(row.id, None)).collect()))
}

/// A card's new front and back, drawings and all. False if there's no
/// such card, or its deck (or space) is in the trash. Already validated.
pub async fn update_card(db: &PgPool, board: Uuid, id: Uuid, card: &CardInput) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let deck = sqlx::query_scalar!(
        "UPDATE study_cards c SET front = $3, back = $4, front_diagram = $5, back_diagram = $6
         FROM study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE c.id = $2 AND d.id = c.deck_id AND d.board_id = $1
           AND d.trashed_at IS NULL AND s.trashed_at IS NULL
         RETURNING d.id",
        board,
        id,
        card.front,
        card.back,
        card.front_diagram.clone().map(Json) as _,
        card.back_diagram.clone().map(Json) as _,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(deck) = deck {
        touch(&mut tx, deck).await?;
    }
    tx.commit().await?;
    Ok(deck.is_some())
}

/// A card's drawings, front and back, to check new text against (a side
/// may go without text if it has one). `None` if there's no such card, or
/// its deck (or space) is in the trash.
pub async fn card_drawings(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<(Option<DiagramDoc>, Option<DiagramDoc>)>> {
    let row = sqlx::query!(
        r#"SELECT c.front_diagram AS "front_diagram: Json<DiagramDoc>", c.back_diagram AS "back_diagram: Json<DiagramDoc>"
           FROM study_cards c
           JOIN study_decks d ON d.id = c.deck_id
           JOIN spaces s ON s.id = d.space_id
           WHERE c.id = $2 AND d.board_id = $1 AND d.trashed_at IS NULL AND s.trashed_at IS NULL"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| (row.front_diagram.map(|doc| doc.0), row.back_diagram.map(|doc| doc.0))))
}

/// A card's new text, leaving any drawings on it be (for MCP, which only
/// writes text). False as for `update_card`. Already validated.
pub async fn update_card_text(db: &PgPool, board: Uuid, id: Uuid, front: &str, back: &str) -> sqlx::Result<bool> {
    let card = CardInput::text(front, back);
    let mut tx = db.begin().await?;
    let deck = sqlx::query_scalar!(
        "UPDATE study_cards c SET front = $3, back = $4
         FROM study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE c.id = $2 AND d.id = c.deck_id AND d.board_id = $1
           AND d.trashed_at IS NULL AND s.trashed_at IS NULL
         RETURNING d.id",
        board,
        id,
        card.front,
        card.back,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(deck) = deck {
        touch(&mut tx, deck).await?;
    }
    tx.commit().await?;
    Ok(deck.is_some())
}

/// Deletes a card, and everyone's progress on it. False if there's no such
/// card, or its deck (or space) is in the trash.
pub async fn delete_card(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let deck = sqlx::query_scalar!(
        "DELETE FROM study_cards c
         USING study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE c.id = $2 AND d.id = c.deck_id AND d.board_id = $1
           AND d.trashed_at IS NULL AND s.trashed_at IS NULL
         RETURNING d.id",
        board,
        id,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(deck) = deck {
        touch(&mut tx, deck).await?;
    }
    tx.commit().await?;
    Ok(deck.is_some())
}

/// Marks the deck changed: its cards are what's in it.
async fn touch(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, deck: Uuid) -> sqlx::Result<()> {
    sqlx::query!("UPDATE study_decks SET updated_at = now() WHERE id = $1", deck).execute(&mut **tx).await?;
    Ok(())
}

/// `user` got the card right or not: it moves up a box or back to the
/// first (`models::study::next_box`), and is due again after its new box's
/// wait, or at once if missed. A miss counts as a lapse once the card had
/// been got right. Returns the card's progress now; `None` if there's no
/// such card, or its deck (or space) is in the trash.
pub async fn record_answer(db: &PgPool, board: Uuid, card: Uuid, user: Uuid, right: bool) -> sqlx::Result<Option<CardProgress>> {
    let mut tx = db.begin().await?;
    let live = sqlx::query_scalar!(
        "SELECT c.id FROM study_cards c
         JOIN study_decks d ON d.id = c.deck_id
         JOIN spaces s ON s.id = d.space_id
         WHERE c.id = $2 AND d.board_id = $1 AND d.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        card,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if live.is_none() {
        return Ok(None);
    }
    let current = sqlx::query_scalar!(
        "SELECT box FROM study_progress WHERE user_id = $1 AND card_id = $2 FOR UPDATE",
        user,
        card,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let box_ = next_box(current, right);
    let due_at = due_after(box_, right, Utc::now());
    let lapsed = !right && current.is_some_and(|box_| box_ >= 2);
    let row = sqlx::query!(
        r#"INSERT INTO study_progress (user_id, card_id, box, due_at, reviews, lapses, last_reviewed_at)
           VALUES ($1, $2, $3, $4, 1, $5, now())
           ON CONFLICT (user_id, card_id) DO UPDATE
           SET box = EXCLUDED.box, due_at = EXCLUDED.due_at, reviews = study_progress.reviews + 1,
               lapses = study_progress.lapses + EXCLUDED.lapses, last_reviewed_at = now()
           RETURNING box, due_at, reviews, lapses"#,
        user,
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
/// deck's, is in the trash or has fewer questions than `total`. `correct <= total`, and
/// `total > 0`, are already checked.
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
        "INSERT INTO study_quiz_attempts (deck_id, user_id, quiz_id, correct, total)
         SELECT d.id, $3, $6, $4, $5 FROM study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE d.board_id = $1 AND d.id = $2 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
           AND ($6::uuid IS NULL
                OR EXISTS (SELECT 1 FROM study_quizzes q
                           WHERE q.id = $6 AND q.deck_id = d.id AND q.trashed_at IS NULL
                             AND (SELECT sum(jsonb_array_length(each.questions)) FROM study_quiz_reach(q.id, $3) r
                                  JOIN study_quizzes each ON each.id = r.quiz_id) >= $5::smallint))",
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
/// made, with how many questions each asks `viewer` (its included
/// quizzes' too) and their latest score on it. Empty if there's no such
/// deck on the board.
pub async fn quizzes(db: &PgPool, board: Uuid, deck: Uuid, viewer: Uuid) -> sqlx::Result<Vec<QuizSummary>> {
    let rows = sqlx::query!(
        r#"SELECT q.id, q.deck_id, q.title, q.updated_at,
                  (SELECT coalesce(sum(jsonb_array_length(each.questions)), 0) FROM study_quiz_reach(q.id, $3) r
                   JOIN study_quizzes each ON each.id = r.quiz_id)::int8 AS "questions!",
                  (SELECT count(*) FROM study_quiz_reach(q.id, $3) r WHERE r.quiz_id = r.via) AS "included!",
                  (SELECT count(*) FROM study_quiz_attempts a WHERE a.quiz_id = q.id) AS "taken!",
                  (SELECT ARRAY[a.correct, a.total] FROM study_quiz_attempts a
                   WHERE a.quiz_id = q.id AND a.user_id = $3
                   ORDER BY a.created_at DESC, a.id DESC LIMIT 1) AS "last_score?: Vec<i16>",
                  (SELECT u.id FROM users u WHERE u.id = q.created_by) AS "u_id?",
                  (SELECT u.username FROM users u WHERE u.id = q.created_by) AS "u_username?",
                  (SELECT u.avatar_url FROM users u WHERE u.id = q.created_by) AS "u_avatar_url?"
           FROM study_quizzes q
           WHERE q.board_id = $1 AND q.deck_id = $2 AND q.trashed_at IS NULL
           ORDER BY q.position, q.created_at, q.id"#,
        board,
        deck,
        viewer,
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
            included: row.included,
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
/// with its deck doesn't), with the quizzes it includes as `viewer` sees
/// them. `None` if there's no such quiz on the board.
pub async fn quiz(db: &PgPool, board: Uuid, id: Uuid, viewer: Uuid) -> sqlx::Result<Option<Quiz>> {
    let row = sqlx::query!(
        r#"SELECT q.id, q.board_id, q.deck_id, q.title, q.updated_at, q.trashed_at,
                  q.questions AS "questions: Json<Vec<QuizQuestion>>",
                  (SELECT u.id FROM users u WHERE u.id = q.created_by) AS "u_id?",
                  (SELECT u.username FROM users u WHERE u.id = q.created_by) AS "u_username?",
                  (SELECT u.avatar_url FROM users u WHERE u.id = q.created_by) AS "u_avatar_url?"
           FROM study_quizzes q
           WHERE q.board_id = $1 AND q.id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await?;
    let Some(row) = row else { return Ok(None) };
    Ok(Some(Quiz {
        id: row.id,
        board_id: row.board_id,
        deck_id: row.deck_id,
        title: row.title,
        questions: row.questions.0,
        includes: quiz_includes(db, row.id, viewer).await?,
        created_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        updated_at: row.updated_at,
        trashed_at: row.trashed_at,
    }))
}

/// The quizzes `quiz` includes itself that `viewer` can see, in order,
/// each with the questions it brings (none while it's in the trash).
async fn quiz_includes(db: &PgPool, quiz: Uuid, viewer: Uuid) -> sqlx::Result<Vec<IncludedQuiz>> {
    let mut includes: Vec<IncludedQuiz> = sqlx::query!(
        r#"SELECT q.id, q.deck_id, d.title AS deck_title, q.title,
                  (q.trashed_at IS NOT NULL OR d.trashed_at IS NOT NULL OR s.trashed_at IS NOT NULL) AS "trashed!"
           FROM study_quiz_includes i
           JOIN study_quizzes q ON q.id = i.included_id
           JOIN study_decks d ON d.id = q.deck_id
           JOIN spaces s ON s.id = d.space_id
           WHERE i.quiz_id = $1 AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY i.position, i.added_at, q.id"#,
        quiz,
        viewer,
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| IncludedQuiz {
        id: row.id,
        deck_id: row.deck_id,
        deck_title: row.deck_title,
        title: row.title,
        questions: Vec::new(),
        trashed: row.trashed,
    })
    .collect();
    // Each included quiz's own questions, then those under it.
    let brought = sqlx::query!(
        r#"SELECT r.via AS "via!", q.questions AS "questions: Json<Vec<QuizQuestion>>"
           FROM study_quiz_reach($1, $2) r
           JOIN study_quizzes q ON q.id = r.quiz_id
           WHERE r.via IS NOT NULL
           ORDER BY r.via, r.quiz_id <> r.via, q.created_at, q.id"#,
        quiz,
        viewer,
    )
    .fetch_all(db)
    .await?;
    for row in brought {
        if let Some(included) = includes.iter_mut().find(|included| included.id == row.via) {
            included.questions.extend(row.questions.0);
        }
    }
    Ok(includes)
}

/// Whether a quiz includes others (in the trash or not): one that does
/// needs no questions of its own.
pub async fn quiz_has_includes(db: &PgPool, quiz: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM study_quiz_includes WHERE quiz_id = $1) AS "has!""#,
        quiz
    )
    .fetch_one(db)
    .await
}

/// The board's saved quizzes `viewer` can see, but those in the trash (or
/// on a deck, or in a space, that is), by space, deck and then in order:
/// what a quiz can include.
pub async fn quiz_choices(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<QuizChoice>> {
    sqlx::query_as!(
        QuizChoice,
        r#"SELECT q.id, q.title, q.deck_id, d.title AS deck_title, d.space_id,
                  jsonb_array_length(q.questions)::int8 AS "questions!"
           FROM study_quizzes q
           JOIN study_decks d ON d.id = q.deck_id
           JOIN spaces s ON s.id = d.space_id
           WHERE q.board_id = $1 AND q.trashed_at IS NULL AND d.trashed_at IS NULL AND s.trashed_at IS NULL
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY s.position, s.created_at, s.id, d.position, d.created_at, d.id, q.position, q.created_at, q.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await
}

/// Adds a quiz after the deck's others, and returns its id. `None` if
/// there's no such deck, or it (or its space) is in the trash. Already
/// validated.
pub async fn create_quiz(
    db: &PgPool,
    board: Uuid,
    deck: Uuid,
    by: Uuid,
    quiz: &QuizInput,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "INSERT INTO study_quizzes (board_id, deck_id, title, questions, created_by, position)
         SELECT $1, d.id, $3, $4, $5,
                (SELECT COALESCE(max(position), -1) + 1 FROM study_quizzes WHERE deck_id = d.id)
         FROM study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE d.board_id = $1 AND d.id = $2 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
         RETURNING id",
        board,
        deck,
        quiz.title,
        Json(&quiz.questions) as _,
        by,
    )
    .fetch_optional(db)
    .await
}

/// A quiz's new title and questions. False if there's no such quiz, or
/// it, its deck or its space is in the trash. Already validated.
pub async fn update_quiz(db: &PgPool, board: Uuid, id: Uuid, quiz: &QuizInput) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE study_quizzes q SET title = $3, questions = $4
         FROM study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE q.id = $2 AND q.board_id = $1 AND d.id = q.deck_id
           AND q.trashed_at IS NULL AND d.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        id,
        quiz.title,
        Json(&quiz.questions) as _,
    )
    .one(db)
    .await
}

/// A quiz's new title. False as for `update_quiz`. Already validated.
pub async fn rename_quiz(db: &PgPool, board: Uuid, id: Uuid, title: &str) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE study_quizzes q SET title = $3
         FROM study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE q.id = $2 AND q.board_id = $1 AND d.id = q.deck_id
           AND q.trashed_at IS NULL AND d.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        id,
        title,
    )
    .one(db)
    .await
}

/// Copies a quiz, title, questions and what it includes (not its scores),
/// after the quizzes of `to`, and returns the copy's id. `None` if the
/// quiz isn't on the board, or `to` isn't, or is in the trash (or its
/// space is).
pub async fn copy_quiz(db: &PgPool, board: Uuid, id: Uuid, to: Uuid, by: Uuid) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    let copy = sqlx::query_scalar!(
        "INSERT INTO study_quizzes (board_id, deck_id, title, questions, created_by, position)
         SELECT $1, d.id, q.title, q.questions, $4,
                (SELECT COALESCE(max(position), -1) + 1 FROM study_quizzes WHERE deck_id = d.id)
         FROM study_quizzes q, study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE q.board_id = $1 AND q.id = $2
           AND d.board_id = $1 AND d.id = $3 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
         RETURNING id",
        board,
        id,
        to,
        by,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(copy) = copy {
        // Nothing includes the copy yet, so this makes no loop.
        sqlx::query!(
            "INSERT INTO study_quiz_includes (board_id, quiz_id, included_id, position, added_by)
             SELECT board_id, $2, included_id, position, $3 FROM study_quiz_includes WHERE quiz_id = $1",
            id,
            copy,
            by,
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(copy)
}

/// Includes `included` in `quiz`, after the others it includes, as
/// `include_deck` does decks. Already allowed.
pub async fn include_quiz(db: &PgPool, board: Uuid, quiz: Uuid, included: Uuid, by: Uuid) -> sqlx::Result<Included> {
    if quiz == included {
        return Ok(Included::Loop);
    }
    let mut tx = db.begin().await?;
    sqlx::query!("SELECT id FROM boards WHERE id = $1 FOR NO KEY UPDATE", board).fetch_optional(&mut *tx).await?;
    let live = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM study_quizzes q
           JOIN study_decks d ON d.id = q.deck_id JOIN spaces s ON s.id = d.space_id
           WHERE q.board_id = $1 AND q.id IN ($2, $3)
             AND q.trashed_at IS NULL AND d.trashed_at IS NULL AND s.trashed_at IS NULL"#,
        board,
        quiz,
        included,
    )
    .fetch_one(&mut *tx)
    .await?;
    if live < 2 {
        return Ok(Included::Missing);
    }
    let looped = sqlx::query_scalar!(
        r#"WITH RECURSIVE under (id) AS (
               SELECT $1::uuid
               UNION
               SELECT i.included_id FROM study_quiz_includes i JOIN under u ON i.quiz_id = u.id
           )
           SELECT EXISTS (SELECT 1 FROM under WHERE id = $2) AS "looped!""#,
        included,
        quiz,
    )
    .fetch_one(&mut *tx)
    .await?;
    if looped {
        return Ok(Included::Loop);
    }
    let has = sqlx::query!(
        r#"SELECT coalesce(bool_or(included_id = $2), false) AS "already!", count(*) AS "count!"
           FROM study_quiz_includes WHERE quiz_id = $1"#,
        quiz,
        included,
    )
    .fetch_one(&mut *tx)
    .await?;
    if has.already {
        return Ok(Included::Yes);
    }
    if has.count as usize >= MAX_INCLUDES {
        return Ok(Included::Full);
    }
    add_quiz_include(&mut tx, board, quiz, included, by).await?;
    tx.commit().await?;
    Ok(Included::Yes)
}

/// Adds `included` after what `quiz` includes, and marks the quiz changed.
async fn add_quiz_include(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    board: Uuid,
    quiz: Uuid,
    included: Uuid,
    by: Uuid,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO study_quiz_includes (board_id, quiz_id, included_id, added_by, position)
         SELECT $1, $2, $3, $4, COALESCE(max(position), -1) + 1 FROM study_quiz_includes WHERE quiz_id = $2",
        board,
        quiz,
        included,
        by,
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!("UPDATE study_quizzes SET updated_at = now() WHERE id = $1", quiz).execute(&mut **tx).await?;
    Ok(())
}

/// Stops `quiz` including `included`. False if it doesn't, or `quiz` (its
/// deck, or its space) is in the trash.
pub async fn remove_quiz_include(db: &PgPool, board: Uuid, quiz: Uuid, included: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let gone = sqlx::query!(
        "DELETE FROM study_quiz_includes i
         USING study_quizzes q, study_decks d, spaces s
         WHERE i.quiz_id = $2 AND i.included_id = $3 AND i.board_id = $1
           AND q.id = i.quiz_id AND q.trashed_at IS NULL
           AND d.id = q.deck_id AND d.trashed_at IS NULL AND s.id = d.space_id AND s.trashed_at IS NULL",
        board,
        quiz,
        included,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    if gone {
        sqlx::query!("UPDATE study_quizzes SET updated_at = now() WHERE id = $1", quiz).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(gone)
}

/// A new quiz on `deck` of no questions of its own, including `quizzes`
/// in that order, and its id. `None` if the deck isn't on the board or is
/// in the trash (or its space is), or one of the quizzes isn't on the
/// board or is in the trash; nothing's made then. Already allowed, the
/// title validated and the quizzes told apart.
pub async fn combine_quizzes(
    db: &PgPool,
    board: Uuid,
    deck: Uuid,
    by: Uuid,
    title: &str,
    quizzes: &[Uuid],
) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    let live = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM study_quizzes q
           JOIN study_decks d ON d.id = q.deck_id JOIN spaces s ON s.id = d.space_id
           WHERE q.board_id = $1 AND q.id = ANY($2)
             AND q.trashed_at IS NULL AND d.trashed_at IS NULL AND s.trashed_at IS NULL"#,
        board,
        quizzes,
    )
    .fetch_one(&mut *tx)
    .await?;
    if live as usize != quizzes.len() {
        return Ok(None);
    }
    let made = sqlx::query_scalar!(
        "INSERT INTO study_quizzes (board_id, deck_id, title, questions, created_by, position)
         SELECT $1, d.id, $3, '[]'::jsonb, $4,
                (SELECT COALESCE(max(position), -1) + 1 FROM study_quizzes WHERE deck_id = d.id)
         FROM study_decks d JOIN spaces s ON s.id = d.space_id
         WHERE d.board_id = $1 AND d.id = $2 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
         RETURNING id",
        board,
        deck,
        title,
        by,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(made) = made else { return Ok(None) };
    // New, so nothing includes it: no loop to look for.
    for included in quizzes {
        add_quiz_include(&mut tx, board, made, *included, by).await?;
    }
    tx.commit().await?;
    Ok(Some(made))
}

trash_ops! { "study_quizzes", "id": Uuid;
    /// Moves a quiz to the trash. False if there's no such quiz, or it's
    /// there already.
    trash => pub trash_quiz;
    /// Takes a quiz out of the trash. False if there's no such quiz there.
    restore => pub restore_quiz;
    /// Deletes a quiz for good; the scores on it stay, as quick quizzes'.
    /// Only from the trash: false if there's no such quiz there.
    delete => pub delete_quiz;
}

/// The quizzes in the board's trash, most recently trashed first. Not
/// those whose deck or space is in the trash: they're in it with them. Nor
/// those in someone else's private space.
pub async fn trashed_quizzes(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedQuiz>> {
    let rows = sqlx::query!(
        r#"SELECT q.id, q.deck_id, d.title AS deck_title, d.space_id, q.title, q.trashed_at AS "trashed_at!",
                  jsonb_array_length(q.questions)::int8 AS "questions!",
                  (SELECT u.id FROM users u WHERE u.id = q.trashed_by) AS "u_id?",
                  (SELECT u.username FROM users u WHERE u.id = q.trashed_by) AS "u_username?",
                  (SELECT u.avatar_url FROM users u WHERE u.id = q.trashed_by) AS "u_avatar_url?"
           FROM study_quizzes q
           JOIN study_decks d ON d.id = q.deck_id
           JOIN spaces s ON s.id = d.space_id
           WHERE q.board_id = $1 AND q.trashed_at IS NOT NULL AND d.trashed_at IS NULL AND s.trashed_at IS NULL
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY q.trashed_at DESC, q.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedQuiz {
            id: row.id,
            deck_id: row.deck_id,
            deck_title: row.deck_title,
            space_id: row.space_id,
            title: row.title,
            questions: row.questions,
            trashed_at: row.trashed_at,
            trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        })
        .collect())
}

/// Forgets `user`'s progress through the deck's cards, so every card is
/// new to them again. Their quiz scores stay. False if there's no such
/// deck on the board.
pub async fn reset_progress(db: &PgPool, board: Uuid, deck: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let found = sqlx::query_scalar!("SELECT id FROM study_decks WHERE board_id = $1 AND id = $2", board, deck)
        .fetch_optional(&mut *tx)
        .await?;
    if found.is_none() {
        return Ok(false);
    }
    sqlx::query!(
        "DELETE FROM study_progress
         WHERE user_id = $1
           AND card_id IN (SELECT c.id FROM study_cards c
                           WHERE c.deck_id IN (SELECT r.deck_id FROM study_deck_reach($2, $1) r))",
        user,
        deck,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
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
                  OR EXISTS (SELECT 1 FROM study_cards c JOIN study_decks d ON d.id = c.deck_id
                             JOIN spaces s ON s.id = d.space_id
                             WHERE d.board_id = i.board_id AND s.is_public AND s.trashed_at IS NULL
                               AND d.trashed_at IS NULL AND (c.front LIKE $3 OR c.back LIKE $3))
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
