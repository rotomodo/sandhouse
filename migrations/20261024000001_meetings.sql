-- Meetings on a board (ui::pages::board::meetings): a time to get
-- together, once or every week or two, optionally in one of the board's
-- voice channels. Members answer whether they're going, per occurrence, and
-- hear about it in their inbox when it's scheduled and just before it
-- starts.
--
-- Occurrences aren't stored: meeting_starts() works them out from the first
-- one, in the time zone it was set in, so a 6pm meeting stays at 6pm
-- through a change of clocks.

CREATE TYPE meeting_repeat AS ENUM ('none', 'weekly', 'biweekly');
CREATE TYPE meeting_answer AS ENUM ('going', 'maybe', 'not_going');

-- For meetings to point at a channel on their own board.
ALTER TABLE board_channels ADD CONSTRAINT board_channels_id_board_id_key UNIQUE (id, board_id);

CREATE TABLE board_meetings (
    id               UUID           PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id         UUID           NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    title            TEXT           NOT NULL CHECK (char_length(title) BETWEEN 1 AND 120),
    notes            TEXT           NOT NULL DEFAULT '' CHECK (char_length(notes) <= 2000),
    -- The first occurrence.
    starts_at        TIMESTAMPTZ    NOT NULL,
    duration_minutes INT            NOT NULL CHECK (duration_minutes BETWEEN 5 AND 720),
    -- IANA name, from the browser of whoever set the time; repeats keep its
    -- wall-clock time. Checked against pg_timezone_names on write.
    time_zone        TEXT           NOT NULL,
    repeat           meeting_repeat NOT NULL DEFAULT 'none',
    -- No occurrence starts after this; NULL repeats until stopped.
    repeat_until     TIMESTAMPTZ,
    -- A voice channel of the board's (checked on write). Removing the
    -- channel keeps the meeting.
    channel_id       UUID,
    created_by       UUID           REFERENCES users (id) ON DELETE SET NULL,
    created_at       TIMESTAMPTZ    NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ    NOT NULL DEFAULT now(),
    FOREIGN KEY (channel_id, board_id) REFERENCES board_channels (id, board_id) ON DELETE SET NULL (channel_id),
    CHECK (repeat <> 'none' OR repeat_until IS NULL),
    CHECK (repeat_until IS NULL OR repeat_until >= starts_at)
);

CREATE INDEX board_meetings_board_id_idx ON board_meetings (board_id);

CREATE TRIGGER board_meetings_set_updated_at
    BEFORE UPDATE ON board_meetings
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- One occurrence of a series called off, the rest going ahead.
CREATE TABLE meeting_skips (
    meeting_id UUID        NOT NULL REFERENCES board_meetings (id) ON DELETE CASCADE,
    occurs_at  TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (meeting_id, occurs_at)
);

-- Who's coming to which occurrence. Moving a meeting clears them, since
-- they were answers about another time; they're deleted a month after.
CREATE TABLE meeting_rsvps (
    meeting_id  UUID           NOT NULL REFERENCES board_meetings (id) ON DELETE CASCADE,
    occurs_at   TIMESTAMPTZ    NOT NULL,
    user_id     UUID           NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    answer      meeting_answer NOT NULL,
    answered_at TIMESTAMPTZ    NOT NULL DEFAULT now(),
    PRIMARY KEY (meeting_id, occurs_at, user_id)
);

CREATE INDEX meeting_rsvps_user_id_idx ON meeting_rsvps (user_id);

-- Occurrences whose "starting soon" notices have gone out, so a restart or
-- a second server doesn't send them again. Pruned once they're past.
CREATE TABLE meeting_reminders (
    meeting_id UUID        NOT NULL REFERENCES board_meetings (id) ON DELETE CASCADE,
    occurs_at  TIMESTAMPTZ NOT NULL,
    sent_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (meeting_id, occurs_at)
);

-- When a meeting starts, from `from_ts` (inclusive) to `to_ts`
-- (exclusive), skipped ones included. Repeats step through the wall clock
-- of `tz`, not UTC.
CREATE FUNCTION meeting_starts(
    first TIMESTAMPTZ, tz TEXT, rep meeting_repeat, until TIMESTAMPTZ, from_ts TIMESTAMPTZ, to_ts TIMESTAMPTZ
) RETURNS SETOF TIMESTAMPTZ
LANGUAGE sql STABLE AS $$
    SELECT starts FROM (
        SELECT first AS starts WHERE rep = 'none'
        UNION ALL
        SELECT local AT TIME ZONE tz
        FROM generate_series(
            first AT TIME ZONE tz,
            LEAST(to_ts, COALESCE(until, to_ts)) AT TIME ZONE tz,
            CASE rep WHEN 'biweekly' THEN interval '14 days' ELSE interval '7 days' END
        ) AS local
        WHERE rep <> 'none'
    ) o
    WHERE starts >= from_ts AND starts < to_ts AND (until IS NULL OR starts <= until)
$$;

-- Notices about meetings: someone scheduled one, and one's about to start.
ALTER TABLE notifications
    ADD COLUMN meeting_id UUID REFERENCES board_meetings (id) ON DELETE CASCADE,
    -- Which occurrence (for a new meeting, its first).
    ADD COLUMN occurs_at TIMESTAMPTZ,
    DROP CONSTRAINT notifications_kind_check,
    ADD CONSTRAINT notifications_kind_check CHECK (kind IN (
        'member_joined', 'join_request', 'board_invite', 'work_item', 'meeting', 'meeting_soon'
    ));
