//! A board's meetings (`models::meeting`): scheduling them, their
//! occurrences, who's going, and the "starting soon" notices. Callers check
//! the person is on the board and what their role lets them do.
//!
//! Occurrences come from `meeting_starts()` (see the migration). An
//! occurrence someone names (to answer, or to skip) is checked against it,
//! so only times the meeting really happens are stored.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::{PgPool, types::Uuid};

use crate::models::{
    inbox::NoticeKind,
    meeting::{Answer, BoardMeetings, LOOKAHEAD_DAYS, Meeting, MeetingInput, Occurrence, REMIND_MINUTES, Repeat, Rsvp},
    user::PublicUser,
};

/// How long, in days, answers, skips and finished meetings are kept once
/// they're past.
pub const KEEP_PAST_DAYS: i32 = 30;

/// Whether Postgres knows `name` as a time zone.
pub async fn is_time_zone(db: &PgPool, name: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1) AS "known!""#, name)
        .fetch_one(db)
        .await
}

/// Schedules a meeting and tells the board's other members. `None` if the
/// channel isn't one of the board's voice channels.
pub async fn create(db: &PgPool, board: Uuid, by: Uuid, input: &MeetingInput) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO board_meetings
             (board_id, title, notes, starts_at, duration_minutes, time_zone, repeat, repeat_until, channel_id, created_by)
         SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10
         WHERE $9::uuid IS NULL
            OR EXISTS (SELECT 1 FROM board_channels WHERE id = $9 AND board_id = $1 AND kind = 'voice')
         RETURNING id",
        board,
        input.title,
        input.notes,
        input.starts_at,
        input.duration_minutes,
        input.time_zone,
        input.repeat as Repeat,
        input.repeat_until,
        input.channel_id,
        by,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(id) = id else {
        return Ok(None);
    };
    sqlx::query!(
        "INSERT INTO notifications (user_id, kind, board_id, actor_id, meeting_id, occurs_at)
         SELECT user_id, $2, board_id, $3, $4, $5 FROM board_members
         WHERE board_id = $1 AND joined_at IS NOT NULL AND user_id <> $3",
        board,
        NoticeKind::Meeting.slug(),
        by,
        id,
        input.starts_at,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(id))
}

/// One of the board's meetings.
pub async fn find(db: &PgPool, board: Uuid, meeting: Uuid) -> sqlx::Result<Option<Meeting>> {
    Ok(list(db, board, Some(meeting)).await?.into_iter().next())
}

/// The board's meetings (or just `only`).
async fn list(db: &PgPool, board: Uuid, only: Option<Uuid>) -> sqlx::Result<Vec<Meeting>> {
    let rows = sqlx::query!(
        r#"SELECT m.id, m.board_id, m.title, m.notes, m.starts_at, m.duration_minutes, m.time_zone,
                  m.repeat AS "repeat: Repeat", m.repeat_until, m.channel_id,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM board_meetings m
           LEFT JOIN users u ON u.id = m.created_by
           WHERE m.board_id = $1 AND ($2::uuid IS NULL OR m.id = $2)
           ORDER BY m.starts_at, m.id"#,
        board,
        only,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Meeting {
            id: row.id,
            board_id: row.board_id,
            title: row.title,
            notes: row.notes,
            starts_at: row.starts_at,
            duration_minutes: row.duration_minutes,
            time_zone: row.time_zone,
            repeat: row.repeat,
            repeat_until: row.repeat_until,
            channel_id: row.channel_id,
            created_by: row.u_id.map(|id| PublicUser { id, username: row.u_username, avatar_url: row.u_avatar_url }),
        })
        .collect())
}

/// Changes a meeting. Answers and skips for times it no longer happens
/// go. `None` if there's no such meeting on the board, or the channel isn't
/// one of its voice channels.
pub async fn update(db: &PgPool, board: Uuid, meeting: Uuid, input: &MeetingInput) -> sqlx::Result<Option<()>> {
    let mut tx = db.begin().await?;
    let updated = sqlx::query!(
        "UPDATE board_meetings
         SET title = $3, notes = $4, starts_at = $5, duration_minutes = $6, time_zone = $7,
             repeat = $8, repeat_until = $9, channel_id = $10
         WHERE id = $2 AND board_id = $1
           AND ($10::uuid IS NULL
                OR EXISTS (SELECT 1 FROM board_channels WHERE id = $10 AND board_id = $1 AND kind = 'voice'))",
        board,
        meeting,
        input.title,
        input.notes,
        input.starts_at,
        input.duration_minutes,
        input.time_zone,
        input.repeat as Repeat,
        input.repeat_until,
        input.channel_id,
    )
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Ok(None);
    }
    forget_lost_times(&mut tx, meeting).await?;
    tx.commit().await?;
    Ok(Some(()))
}

/// Drops answers and skips for times the meeting no longer happens, after
/// it moved or stopped repeating.
async fn forget_lost_times(tx: &mut sqlx::PgConnection, meeting: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM meeting_rsvps r USING board_meetings m
         WHERE m.id = $1 AND r.meeting_id = m.id
           AND NOT EXISTS (SELECT 1 FROM meeting_starts(m.starts_at, m.time_zone, m.repeat, m.repeat_until,
                                                       r.occurs_at, r.occurs_at + interval '1 microsecond'))",
        meeting,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM meeting_skips s USING board_meetings m
         WHERE m.id = $1 AND s.meeting_id = m.id
           AND NOT EXISTS (SELECT 1 FROM meeting_starts(m.starts_at, m.time_zone, m.repeat, m.repeat_until,
                                                       s.occurs_at, s.occurs_at + interval '1 microsecond'))",
        meeting,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Calls off one occurrence of a series. False unless it's a series of the
/// board's and `occurs_at` one of its times.
pub async fn skip(db: &PgPool, board: Uuid, meeting: Uuid, occurs_at: DateTime<Utc>) -> sqlx::Result<bool> {
    let skipped = sqlx::query!(
        "INSERT INTO meeting_skips (meeting_id, occurs_at)
         SELECT m.id, $3 FROM board_meetings m
         WHERE m.id = $2 AND m.board_id = $1 AND m.repeat <> 'none'
           AND EXISTS (SELECT 1 FROM meeting_starts(m.starts_at, m.time_zone, m.repeat, m.repeat_until,
                                                   $3::timestamptz, $3::timestamptz + interval '1 microsecond'))
         ON CONFLICT (meeting_id, occurs_at) DO UPDATE SET occurs_at = EXCLUDED.occurs_at",
        board,
        meeting,
        occurs_at,
    )
    .execute(db)
    .await?;
    Ok(skipped.rows_affected() > 0)
}

/// Stops a series repeating after the occurrence at `last`. False unless
/// it's a series of the board's and `last` one of its times.
pub async fn stop_after(db: &PgPool, board: Uuid, meeting: Uuid, last: DateTime<Utc>) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let stopped = sqlx::query!(
        "UPDATE board_meetings m SET repeat_until = $3
         WHERE m.id = $2 AND m.board_id = $1 AND m.repeat <> 'none'
           AND EXISTS (SELECT 1 FROM meeting_starts(m.starts_at, m.time_zone, m.repeat, m.repeat_until,
                                                   $3::timestamptz, $3::timestamptz + interval '1 microsecond'))",
        board,
        meeting,
        last,
    )
    .execute(&mut *tx)
    .await?;
    if stopped.rows_affected() == 0 {
        return Ok(false);
    }
    forget_lost_times(&mut tx, meeting).await?;
    tx.commit().await?;
    Ok(true)
}

/// Deletes a meeting, every occurrence of it, with its answers and
/// notices. Callers check who may.
pub async fn cancel(db: &PgPool, board: Uuid, meeting: Uuid) -> sqlx::Result<bool> {
    let deleted = sqlx::query!("DELETE FROM board_meetings WHERE id = $2 AND board_id = $1", board, meeting)
        .execute(db)
        .await?;
    Ok(deleted.rows_affected() > 0)
}

/// `user`'s answer to an occurrence, or `None` to take it back. False
/// unless `occurs_at` is a time the meeting happens, not skipped, and not
/// over.
pub async fn answer(
    db: &PgPool,
    board: Uuid,
    meeting: Uuid,
    occurs_at: DateTime<Utc>,
    user: Uuid,
    answer: Option<Answer>,
) -> sqlx::Result<bool> {
    let Some(answer) = answer else {
        sqlx::query!(
            "DELETE FROM meeting_rsvps r USING board_meetings m
             WHERE r.meeting_id = $2 AND r.occurs_at = $3 AND r.user_id = $4 AND m.id = r.meeting_id AND m.board_id = $1",
            board,
            meeting,
            occurs_at,
            user,
        )
        .execute(db)
        .await?;
        return Ok(true);
    };
    let answered = sqlx::query!(
        "INSERT INTO meeting_rsvps (meeting_id, occurs_at, user_id, answer)
         SELECT m.id, $3, $4, $5 FROM board_meetings m
         WHERE m.id = $2 AND m.board_id = $1
           AND $3::timestamptz + make_interval(mins => m.duration_minutes) > now()
           AND EXISTS (SELECT 1 FROM meeting_starts(m.starts_at, m.time_zone, m.repeat, m.repeat_until,
                                                   $3::timestamptz, $3::timestamptz + interval '1 microsecond'))
           AND NOT EXISTS (SELECT 1 FROM meeting_skips s WHERE s.meeting_id = m.id AND s.occurs_at = $3)
         ON CONFLICT (meeting_id, occurs_at, user_id) DO UPDATE SET answer = EXCLUDED.answer, answered_at = now()",
        board,
        meeting,
        occurs_at,
        user,
        answer as Answer,
    )
    .execute(db)
    .await?;
    Ok(answered.rows_affected() > 0)
}

/// The board's meetings on now or coming up: one-off meetings however far
/// off, a series' times as far as `LOOKAHEAD_DAYS` ahead (and its first,
/// if that's further), soonest first, at most `limit`. Skipped times are
/// left out.
pub async fn upcoming(db: &PgPool, board: Uuid, limit: i64) -> sqlx::Result<BoardMeetings> {
    let times = sqlx::query!(
        r#"SELECT m.id, o.starts AS "occurs_at!"
           FROM board_meetings m
           CROSS JOIN LATERAL meeting_starts(
               m.starts_at, m.time_zone, m.repeat, m.repeat_until,
               now() - make_interval(mins => m.duration_minutes),
               GREATEST(now() + make_interval(days => $2), m.starts_at + interval '1 microsecond')
           ) AS o(starts)
           WHERE m.board_id = $1
             AND NOT EXISTS (SELECT 1 FROM meeting_skips s WHERE s.meeting_id = m.id AND s.occurs_at = o.starts)
           ORDER BY o.starts, m.id
           LIMIT $3"#,
        board,
        LOOKAHEAD_DAYS,
        limit,
    )
    .fetch_all(db)
    .await?;

    let rsvps = sqlx::query!(
        r#"SELECT r.meeting_id, r.occurs_at, r.answer AS "answer: Answer",
                  u.id AS user_id, u.username, u.avatar_url
           FROM meeting_rsvps r
           JOIN board_meetings m ON m.id = r.meeting_id
           JOIN users u ON u.id = r.user_id
           -- Not those who've left the board since.
           JOIN board_members bm ON bm.board_id = m.board_id AND bm.user_id = r.user_id AND bm.joined_at IS NOT NULL
           WHERE m.board_id = $1 AND r.occurs_at + make_interval(mins => m.duration_minutes) > now()
           ORDER BY r.answered_at, u.id"#,
        board,
    )
    .fetch_all(db)
    .await?;
    let mut answers: HashMap<(Uuid, DateTime<Utc>), Vec<Rsvp>> = HashMap::new();
    for row in rsvps {
        answers.entry((row.meeting_id, row.occurs_at)).or_default().push(Rsvp {
            user: PublicUser { id: row.user_id, username: row.username, avatar_url: row.avatar_url },
            answer: row.answer,
        });
    }

    let occurrences: Vec<Occurrence> = times
        .into_iter()
        .map(|row| Occurrence {
            meeting_id: row.id,
            occurs_at: row.occurs_at,
            rsvps: answers.remove(&(row.id, row.occurs_at)).unwrap_or_default(),
        })
        .collect();
    let meetings = list(db, board, None)
        .await?
        .into_iter()
        .filter(|meeting| occurrences.iter().any(|o| o.meeting_id == meeting.id))
        .collect();
    Ok(BoardMeetings { meetings, occurrences, you: None })
}

/// Sends "starting soon" notices for occurrences starting in the next
/// `REMIND_MINUTES`, once each, to the board's members, except those who
/// said they can't go. Returns how many occurrences it sent them for.
///
/// Safe to run from more than one server at once: the reminder row is
/// claimed first, and only whoever inserts it sends.
pub async fn send_reminders(db: &PgPool) -> sqlx::Result<u64> {
    let mut tx = db.begin().await?;
    let due = sqlx::query!(
        r#"INSERT INTO meeting_reminders (meeting_id, occurs_at)
           SELECT m.id, o.starts
           FROM board_meetings m
           CROSS JOIN LATERAL meeting_starts(m.starts_at, m.time_zone, m.repeat, m.repeat_until,
                                             now(), now() + make_interval(mins => $1)) AS o(starts)
           WHERE NOT EXISTS (SELECT 1 FROM meeting_skips s WHERE s.meeting_id = m.id AND s.occurs_at = o.starts)
           ON CONFLICT DO NOTHING
           RETURNING meeting_id, occurs_at"#,
        REMIND_MINUTES,
    )
    .fetch_all(&mut *tx)
    .await?;
    if due.is_empty() {
        return Ok(0);
    }
    let (meetings, times): (Vec<Uuid>, Vec<DateTime<Utc>>) = due.iter().map(|row| (row.meeting_id, row.occurs_at)).unzip();
    sqlx::query!(
        "INSERT INTO notifications (user_id, kind, board_id, meeting_id, occurs_at)
         SELECT bm.user_id, $3, m.board_id, m.id, d.occurs_at
         FROM unnest($1::uuid[], $2::timestamptz[]) AS d(meeting_id, occurs_at)
         JOIN board_meetings m ON m.id = d.meeting_id
         JOIN board_members bm ON bm.board_id = m.board_id AND bm.joined_at IS NOT NULL
         WHERE NOT EXISTS (
             SELECT 1 FROM meeting_rsvps r
             WHERE r.meeting_id = m.id AND r.occurs_at = d.occurs_at AND r.user_id = bm.user_id
               AND r.answer = 'not_going')",
        &meetings,
        &times,
        NoticeKind::MeetingSoon.slug(),
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(due.len() as u64)
}

/// Deletes what's past: reminder rows once their time has gone, and
/// answers, skips and whole meetings `KEEP_PAST_DAYS` after they're over.
/// Returns how many meetings went.
pub async fn prune(db: &PgPool) -> sqlx::Result<u64> {
    sqlx::query!("DELETE FROM meeting_reminders WHERE occurs_at < now() - interval '1 day'").execute(db).await?;
    sqlx::query!(
        "DELETE FROM meeting_rsvps WHERE occurs_at < now() - make_interval(days => $1)",
        KEEP_PAST_DAYS,
    )
    .execute(db)
    .await?;
    sqlx::query!(
        "DELETE FROM meeting_skips WHERE occurs_at < now() - make_interval(days => $1)",
        KEEP_PAST_DAYS,
    )
    .execute(db)
    .await?;
    let meetings = sqlx::query!(
        "DELETE FROM board_meetings
         WHERE COALESCE(CASE WHEN repeat = 'none' THEN starts_at END, repeat_until)
               + make_interval(mins => duration_minutes) < now() - make_interval(days => $1)",
        KEEP_PAST_DAYS,
    )
    .execute(db)
    .await?;
    Ok(meetings.rows_affected())
}
