-- The inbox (the top bar's bell; ui::pages::inbox): what happened on your
-- boards, as opposed to Messages, which is people writing to you.
--
-- Most of it is stored, one row per person told (notifications). Busy
-- channels aren't: "more than 10 unread in #general" is worked out when the
-- inbox is read, from channel_reads.

-- A board's owner asking someone onto it. Accepting joins them straight
-- away, skipping the request; declining (or joining another way) drops the
-- row.
CREATE TABLE board_invites (
    board_id   UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    user_id    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    invited_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (board_id, user_id)
);

CREATE INDEX board_invites_user_id_idx ON board_invites (user_id);

-- TEXT and a CHECK rather than an enum: the kinds will grow (see "Postgres
-- enums must match the Rust enum" in docs/guides/model-changes.md). They
-- match models::inbox::NoticeKind.
--   member_joined  actor joined board (told its owner)
--   join_request   actor asked to join board (told its owner)
--   board_invite   actor invited you onto board
--   work_item      actor added work_item to board (told its other members)
CREATE TABLE notifications (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id      UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind         TEXT        NOT NULL CHECK (kind IN ('member_joined', 'join_request', 'board_invite', 'work_item')),
    board_id     UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    actor_id     UUID        REFERENCES users (id) ON DELETE SET NULL,
    work_item_id UUID        REFERENCES work_items (id) ON DELETE CASCADE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Set when the inbox is opened with it in.
    read_at      TIMESTAMPTZ
);

CREATE INDEX notifications_user_id_idx ON notifications (user_id, created_at DESC);
CREATE INDEX notifications_unread_idx ON notifications (user_id) WHERE read_at IS NULL;

-- When each person last read each text channel; before they first do, it
-- counts from when they joined the board.
CREATE TABLE channel_reads (
    user_id    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    channel_id UUID        NOT NULL REFERENCES board_channels (id) ON DELETE CASCADE,
    read_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, channel_id)
);
