-- How much of a board's chat reaches each person when they're not looking
-- (models::notify::NotifyLevel): every message ('all', the default), only
-- what @mentions them ('mentions'), or nothing. Each person sets it for a
-- board, and can set a channel or chat apart from its board. It decides
-- what shows in their inbox (db::inbox::busy_channels) and what's pushed
-- to their devices (backend::push).

CREATE TABLE board_notify_levels (
    user_id  UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    board_id UUID NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    level    TEXT NOT NULL CHECK (level IN ('all', 'mentions', 'nothing')),
    PRIMARY KEY (user_id, board_id)
);

CREATE TABLE channel_notify_levels (
    user_id    UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    channel_id UUID NOT NULL REFERENCES board_channels (id) ON DELETE CASCADE,
    level      TEXT NOT NULL CHECK (level IN ('all', 'mentions', 'nothing')),
    PRIMARY KEY (user_id, channel_id)
);

CREATE INDEX channel_notify_levels_channel ON channel_notify_levels (channel_id);

-- `person`'s level for `channel`: the channel's own, else its board's,
-- else 'all'.
CREATE FUNCTION chat_notify_level(person UUID, channel UUID) RETURNS TEXT
LANGUAGE sql STABLE AS $$
    SELECT COALESCE(
        (SELECT level FROM channel_notify_levels WHERE user_id = person AND channel_id = channel),
        (SELECT n.level FROM board_notify_levels n JOIN board_channels c ON c.board_id = n.board_id
          WHERE n.user_id = person AND c.id = channel),
        'all'
    )
$$;

-- A message in a text channel or chat, pushed to everyone who sees it and
-- hears about all of it there (not its author). Their badge counts change
-- too, and the desktop apps look for what to show when they do.
ALTER TABLE push_notices ADD COLUMN channel_message_id UUID REFERENCES channel_messages (id) ON DELETE CASCADE;
ALTER TABLE push_notices DROP CONSTRAINT push_notices_check;
ALTER TABLE push_notices ADD CONSTRAINT push_notices_check
    CHECK (num_nonnulls(message_id, notification_id, friend_id, channel_message_id) = 1);

CREATE INDEX push_notices_channel_message_id_idx ON push_notices (channel_message_id)
    WHERE channel_message_id IS NOT NULL;

CREATE FUNCTION push_channel_message() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    person UUID;
BEGIN
    FOR person IN
        INSERT INTO push_notices (user_id, channel_message_id)
        SELECT m.user_id, NEW.id
          FROM board_channels c
          JOIN board_members m ON m.board_id = c.board_id AND m.joined_at IS NOT NULL
         WHERE c.id = NEW.channel_id
           AND m.user_id <> NEW.author_id
           AND channel_visible(c.id, c.members_only, m.user_id)
           AND chat_notify_level(m.user_id, c.id) = 'all'
        RETURNING user_id
    LOOP
        PERFORM notify_changed('inbox', person);
    END LOOP;
    PERFORM pg_notify('push_notices', '');
    RETURN NULL;
END $$;

CREATE TRIGGER push_channel_message AFTER INSERT ON channel_messages
    FOR EACH ROW EXECUTE FUNCTION push_channel_message();

-- A change of level changes what the inbox shows, and the badge: the
-- person's own Inbox topic (see the change_notices migration).
CREATE FUNCTION notify_level_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('inbox', CASE TG_OP WHEN 'DELETE' THEN OLD.user_id ELSE NEW.user_id END);
    RETURN NULL;
END $$;

CREATE TRIGGER board_notify_levels_changed AFTER INSERT OR UPDATE OR DELETE ON board_notify_levels
    FOR EACH ROW EXECUTE FUNCTION notify_level_changed();
CREATE TRIGGER channel_notify_levels_changed AFTER INSERT OR UPDATE OR DELETE ON channel_notify_levels
    FOR EACH ROW EXECUTE FUNCTION notify_level_changed();

-- Reading a channel takes it off the inbox, and the badge.
CREATE TRIGGER channel_reads_changed AFTER INSERT OR UPDATE ON channel_reads
    FOR EACH ROW EXECUTE FUNCTION inbox_changed();
