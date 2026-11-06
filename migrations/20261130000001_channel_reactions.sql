-- Emoji reactions on messages in text channels and chats, as in Slack and
-- Discord (models::channel::Reaction). One row per person per emoji on a
-- message; they go with the message. A message holds at most
-- `Reaction::MAX_PER_MESSAGE` different emoji (db::channels::react).

CREATE TABLE channel_reactions (
    message_id UUID        NOT NULL REFERENCES channel_messages (id) ON DELETE CASCADE,
    user_id    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- models::space::clean_emoji: one emoji, at most 16 characters.
    emoji      TEXT        NOT NULL CHECK (char_length(emoji) BETWEEN 1 AND 16),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (message_id, emoji, user_id)
);

-- Someone's reactions, for when their account goes.
CREATE INDEX channel_reactions_user ON channel_reactions (user_id);

-- The channel's messages changed, for the gateway (see the change_notices
-- migration). Not its board's unread markers: a reaction isn't news. A
-- reaction going with its message finds no message left, and says nothing:
-- the message's own delete already did.
CREATE FUNCTION channel_reactions_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    message UUID := CASE TG_OP WHEN 'DELETE' THEN OLD.message_id ELSE NEW.message_id END;
BEGIN
    PERFORM notify_changed('channel', (SELECT channel_id FROM channel_messages WHERE id = message));
    RETURN NULL;
END $$;

CREATE TRIGGER channel_reactions_changed AFTER INSERT OR DELETE ON channel_reactions
    FOR EACH ROW EXECUTE FUNCTION channel_reactions_changed();
