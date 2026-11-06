-- People a message in a text channel or chat @mentions
-- (models::channel::mentions_in), written with the message
-- (db::channels::send): members of the board who see the channel, not its
-- author. Editing a message doesn't add any, as in Discord.
--
-- Each shows in the person's inbox (db::inbox::mentions) until they read
-- the channel past it, unless they hear nothing from there
-- (models::notify). It's pushed to those who only hear @mentions there:
-- those who hear everything were sent the message already.

CREATE TABLE channel_mentions (
    message_id UUID        NOT NULL REFERENCES channel_messages (id) ON DELETE CASCADE,
    user_id    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (message_id, user_id)
);

CREATE INDEX channel_mentions_user ON channel_mentions (user_id, created_at DESC);

CREATE FUNCTION push_channel_mention() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO push_notices (user_id, channel_message_id)
    SELECT NEW.user_id, NEW.message_id
      FROM channel_messages m
     WHERE m.id = NEW.message_id AND chat_notify_level(NEW.user_id, m.channel_id) = 'mentions';
    PERFORM notify_changed('inbox', NEW.user_id);
    PERFORM pg_notify('push_notices', '');
    RETURN NULL;
END $$;

CREATE TRIGGER push_channel_mention AFTER INSERT ON channel_mentions
    FOR EACH ROW EXECUTE FUNCTION push_channel_mention();
