-- Chats that aren't on a board: direct messages between two people. They're
-- channels like any other (board_channels, channel_messages and everything
-- hanging off them: files, reactions, threads, pins, reads, typing), so
-- direct messages and a board's chat share one backend and one UI
-- (backend::db::direct, backend::actions::chats). What's only theirs is the
-- message request: a first message from someone who isn't your friend
-- waits in your Requests until you accept it (models::conversation).
--
-- A direct chat has no board, is a members-only text chat of exactly the
-- two of them, and has a direct_key, "<lower user id>:<higher user id>", so
-- a pair can't end up with two.

ALTER TABLE board_channels
    ALTER COLUMN board_id DROP NOT NULL,
    ADD COLUMN direct_key TEXT UNIQUE,
    -- The post it started from, if any (accepting a response starts one).
    ADD COLUMN post_id UUID REFERENCES posts (id) ON DELETE SET NULL,
    ADD CONSTRAINT board_channels_off_board_chat
        CHECK (board_id IS NOT NULL OR (is_chat AND members_only AND kind = 'text')),
    ADD CONSTRAINT board_channels_direct_off_board
        CHECK (direct_key IS NULL OR board_id IS NULL);

-- For a direct chat only (a board's channels leave these NULL): NULL
-- accepted_at means it's still a request for that member, and declined_at
-- hides a declined one from them. Messaging the other person undoes both.
ALTER TABLE channel_members
    ADD COLUMN accepted_at TIMESTAMPTZ,
    ADD COLUMN declined_at TIMESTAMPTZ;

-- Whether `person` sees `channel`: a board's, if they're on the board and
-- it's the whole board's or they're one of its members; a direct chat, if
-- they're in it.
CREATE FUNCTION chat_sees(channel UUID, person UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM board_channels c
        WHERE c.id = channel
          AND (c.board_id IS NULL OR EXISTS (
                  SELECT 1 FROM board_members bm
                  WHERE bm.board_id = c.board_id AND bm.user_id = person AND bm.joined_at IS NOT NULL))
          AND channel_visible(c.id, c.members_only, person)
    )
$$;

-- Devices hear of a new message in a direct chat too: everyone in it but
-- its author, unless they declined it or muted it. (A board's channel, as
-- before: its members who see it.)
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
        SELECT r.user_id, NEW.id
          FROM (
              SELECT m.user_id
                FROM board_channels c
                JOIN board_members m ON m.board_id = c.board_id AND m.joined_at IS NOT NULL
               WHERE c.id = NEW.channel_id
                 AND channel_visible(c.id, c.members_only, m.user_id)
              UNION ALL
              SELECT m.user_id
                FROM board_channels c
                JOIN channel_members m ON m.channel_id = c.id
               WHERE c.id = NEW.channel_id AND c.board_id IS NULL AND m.declined_at IS NULL
          ) r
         WHERE r.user_id <> NEW.author_id
           AND chat_notify_level(r.user_id, NEW.channel_id) = 'all'
        RETURNING user_id
    LOOP
        PERFORM notify_changed('inbox', person);
    END LOOP;
    PERFORM pg_notify('push_notices', '');
    RETURN NULL;
END $$;

-- A direct chat's messages change its members' lists and Messages dot
-- ('inbox'), and apps from before direct chats were channels listen for
-- 'conversation' (models::gateway::Topic::Conversation).
CREATE FUNCTION direct_chat_changed(channel UUID) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM board_channels WHERE id = channel AND board_id IS NULL) THEN
        PERFORM notify_changed('conversation', channel);
        PERFORM notify_changed('inbox', m.user_id) FROM channel_members m WHERE m.channel_id = channel;
    END IF;
END $$;

CREATE OR REPLACE FUNCTION channel_messages_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    channel UUID := CASE TG_OP WHEN 'DELETE' THEN OLD.channel_id ELSE NEW.channel_id END;
BEGIN
    PERFORM notify_changed('channel', channel);
    PERFORM notify_changed('board_nav', channel_board(channel));
    PERFORM direct_chat_changed(channel);
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION channel_message_edited() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('channel', NEW.channel_id);
    PERFORM direct_chat_changed(NEW.channel_id);
    RETURN NULL;
END $$;

-- Joining a direct chat, and accepting or declining it, moves it between
-- someone's folders.
CREATE TRIGGER channel_members_inbox_changed
    AFTER INSERT OR DELETE OR UPDATE OF accepted_at, declined_at ON channel_members
    FOR EACH ROW EXECUTE FUNCTION inbox_changed();
