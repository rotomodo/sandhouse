-- Text channels only chosen members see, and chats among a few of a
-- board's members, Slack and Discord style (models::channel::Channel).
--
-- A `members_only` channel's members are in `channel_members`; nobody else
-- on the board finds it, reads it or hears about it. A chat is a
-- members-only channel without a name of its own (it's called by who's in
-- it), that any of its members can add people to and leave; it goes once
-- the last one leaves. Only text channels can be either.
ALTER TABLE board_channels
    ADD COLUMN members_only BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN is_chat BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN created_by UUID REFERENCES users (id) ON DELETE SET NULL,
    ADD CONSTRAINT board_channels_members_only_text CHECK (NOT members_only OR kind = 'text'),
    ADD CONSTRAINT board_channels_chats_members_only CHECK (NOT is_chat OR members_only);

-- A chat needn't have a name.
ALTER TABLE board_channels DROP CONSTRAINT board_channels_name_check;
ALTER TABLE board_channels ADD CONSTRAINT board_channels_name_check
    CHECK (char_length(name) <= 60 AND (is_chat OR char_length(name) >= 1));

CREATE TABLE channel_members (
    channel_id UUID        NOT NULL REFERENCES board_channels (id) ON DELETE CASCADE,
    user_id    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    added_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (channel_id, user_id)
);
CREATE INDEX channel_members_user ON channel_members (user_id);

-- Whether `viewer` (a member of the channel's board) sees a channel.
CREATE FUNCTION channel_visible(channel UUID, members_only BOOLEAN, viewer UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT NOT members_only
        OR EXISTS (SELECT 1 FROM channel_members m WHERE m.channel_id = channel AND m.user_id = viewer)
$$;

-- Someone leaving the board (or being removed) leaves its members-only
-- channels and chats; a chat nobody's left in goes.
CREATE FUNCTION leave_board_channels() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM channel_members m USING board_channels c
    WHERE m.channel_id = c.id AND c.board_id = OLD.board_id AND m.user_id = OLD.user_id;
    DELETE FROM board_channels c
    WHERE c.board_id = OLD.board_id AND c.is_chat
      AND NOT EXISTS (SELECT 1 FROM channel_members m WHERE m.channel_id = c.id);
    RETURN NULL;
END $$;

CREATE TRIGGER board_members_leave_channels AFTER DELETE ON board_members
    FOR EACH ROW EXECUTE FUNCTION leave_board_channels();

-- The side panel lists the channels you see, so a list changing changes
-- it (20261104000001_change_notices.sql).
CREATE FUNCTION channel_members_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('board_nav', channel_board(CASE WHEN TG_OP = 'DELETE' THEN OLD.channel_id ELSE NEW.channel_id END));
    RETURN NULL;
END $$;

CREATE TRIGGER channel_members_changed AFTER INSERT OR DELETE ON channel_members
    FOR EACH ROW EXECUTE FUNCTION channel_members_changed();
