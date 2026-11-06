-- Editing your own messages in text channels and chats
-- (db::channels::edit_message). `edited_at` says it was, and when.

ALTER TABLE channel_messages ADD COLUMN edited_at TIMESTAMPTZ;

-- An edit changes what the channel shows, for the gateway (see the
-- change_notices migration); not its board's unread markers.
CREATE FUNCTION channel_message_edited() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('channel', NEW.channel_id);
    RETURN NULL;
END $$;

CREATE TRIGGER channel_message_edited AFTER UPDATE ON channel_messages
    FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*)
    EXECUTE FUNCTION channel_message_edited();
