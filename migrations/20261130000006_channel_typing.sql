-- Who's typing in a text channel or chat, as in Slack and Discord: the box
-- says so every few seconds while someone writes in it
-- (models::channel::TYPING_PING_SECS), and they count as typing for
-- TYPING_SECS after (db::channels::typing_now). Sending a message stops it.
-- One row per person and channel, kept: it's only read within the window.
--
-- A topic of its own ('channel_typing'), so typing doesn't make every open
-- channel fetch its messages again.

CREATE TABLE channel_typing (
    channel_id UUID        NOT NULL REFERENCES board_channels (id) ON DELETE CASCADE,
    user_id    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (channel_id, user_id)
);

CREATE INDEX channel_typing_user ON channel_typing (user_id);

CREATE FUNCTION channel_typing_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('channel_typing', CASE TG_OP WHEN 'DELETE' THEN OLD.channel_id ELSE NEW.channel_id END);
    RETURN NULL;
END $$;

CREATE TRIGGER channel_typing_changed AFTER INSERT OR UPDATE OR DELETE ON channel_typing
    FOR EACH ROW EXECUTE FUNCTION channel_typing_changed();
