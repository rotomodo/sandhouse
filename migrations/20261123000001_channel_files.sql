-- Files and pictures sent in text channels and chats
-- (models::channel::ChannelFile, backend::files).
--
-- A file is uploaded first, on its own, and waits (`message_id` NULL)
-- until the message it goes with is sent; one never sent is cleared out
-- after a day (db::channel_files::prune_unsent). It goes with its message,
-- and so with its channel and board.
--
-- The bytes live in R2 under `object_key`; or, on a server without R2 set
-- up (a dev machine), in `channel_file_data`, and `object_key` is NULL.
-- R2 can't hear about deletes in here, so a trigger queues each object
-- whose row goes in `stored_files_gone`, and a background job deletes them
-- there (db::channel_files::take_gone).

-- A message can be just files.
ALTER TABLE channel_messages DROP CONSTRAINT channel_messages_body_check;
ALTER TABLE channel_messages ADD CONSTRAINT channel_messages_body_check CHECK (char_length(body) <= 4000);

CREATE TABLE channel_files (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    channel_id   UUID        NOT NULL REFERENCES board_channels (id) ON DELETE CASCADE,
    message_id   UUID        REFERENCES channel_messages (id) ON DELETE CASCADE,
    uploader_id  UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- As it was called on the uploader's computer, cleaned up
    -- (models::channel::ChannelFile::clean_name).
    name         TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    content_type TEXT        NOT NULL CHECK (char_length(content_type) BETWEEN 1 AND 100),
    size         BIGINT      NOT NULL CHECK (size >= 0),
    -- Pictures we redrew (or a GIF, kept as sent), shown in the message;
    -- the rest are offered as downloads.
    is_image     BOOLEAN     NOT NULL DEFAULT false,
    width        INTEGER,
    height       INTEGER,
    -- Its order among its message's files.
    position     SMALLINT    NOT NULL DEFAULT 0,
    object_key   TEXT        UNIQUE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX channel_files_message ON channel_files (message_id, position) WHERE message_id IS NOT NULL;
CREATE INDEX channel_files_unsent ON channel_files (created_at) WHERE message_id IS NULL;
CREATE INDEX channel_files_uploader ON channel_files (uploader_id, created_at);
CREATE INDEX channel_files_channel ON channel_files (channel_id);

-- A file's bytes, when there's no R2 to keep them in.
CREATE TABLE channel_file_data (
    file_id UUID  PRIMARY KEY REFERENCES channel_files (id) ON DELETE CASCADE,
    data    BYTEA NOT NULL
);

-- Objects in R2 whose rows are gone, for the background job to delete.
CREATE TABLE stored_files_gone (
    object_key TEXT        PRIMARY KEY,
    gone_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE FUNCTION channel_file_gone() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.object_key IS NOT NULL THEN
        INSERT INTO stored_files_gone (object_key) VALUES (OLD.object_key) ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER channel_file_gone AFTER DELETE ON channel_files
    FOR EACH ROW EXECUTE FUNCTION channel_file_gone();
