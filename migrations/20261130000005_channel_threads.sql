-- Threads in text channels and chats, as in Slack: replies to a message,
-- kept under it rather than in the channel (db::channels::thread). A reply
-- is a message with `thread_id`, the message it's under, which is never a
-- reply itself.
--
-- Replies don't make the channel unread or push to everyone who hears all
-- of it. Instead, those in the thread (who started it, replied to it, or
-- were @mentioned in it) each get a `channel_mentions` row of kind 'reply'
-- for every reply but their own, shown in their inbox until they open the
-- thread (`thread_reads`), and pushed unless they hear nothing from there.
--
-- A message with replies isn't deleted, only emptied (`deleted_at`), so the
-- thread stays; it goes once its last reply does.

ALTER TABLE channel_messages
    ADD COLUMN thread_id  UUID REFERENCES channel_messages (id) ON DELETE CASCADE,
    ADD COLUMN deleted_at TIMESTAMPTZ;

CREATE INDEX channel_messages_thread ON channel_messages (thread_id, created_at) WHERE thread_id IS NOT NULL;

-- A mention, or a reply in a thread you're in.
ALTER TABLE channel_mentions
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'mention' CHECK (kind IN ('mention', 'reply'));

-- When each person last opened each thread.
CREATE TABLE thread_reads (
    user_id   UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    thread_id UUID        NOT NULL REFERENCES channel_messages (id) ON DELETE CASCADE,
    read_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, thread_id)
);

CREATE INDEX thread_reads_thread ON thread_reads (thread_id);

-- Opening a thread takes its replies off the inbox, and the badge.
CREATE TRIGGER thread_reads_changed AFTER INSERT OR UPDATE ON thread_reads
    FOR EACH ROW EXECUTE FUNCTION inbox_changed();

-- Replies aren't pushed to everyone (see `push_channel_mention` below).
CREATE OR REPLACE FUNCTION push_channel_message() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    person UUID;
BEGIN
    IF NEW.thread_id IS NOT NULL THEN
        RETURN NULL;
    END IF;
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

-- A mention or reply is pushed to whoever hears more than nothing from
-- there, but for a mention outside a thread to someone who hears it all:
-- they were pushed the message itself.
CREATE OR REPLACE FUNCTION push_channel_mention() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO push_notices (user_id, channel_message_id)
    SELECT NEW.user_id, NEW.message_id
      FROM channel_messages m
     WHERE m.id = NEW.message_id
       AND chat_notify_level(NEW.user_id, m.channel_id) <> 'nothing'
       AND (m.thread_id IS NOT NULL OR chat_notify_level(NEW.user_id, m.channel_id) = 'mentions');
    PERFORM notify_changed('inbox', NEW.user_id);
    PERFORM pg_notify('push_notices', '');
    RETURN NULL;
END $$;
