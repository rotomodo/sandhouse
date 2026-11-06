-- Pinned messages in text channels and chats, as in Slack and Discord: any
-- member who sees the channel can pin a message (or a reply in a thread),
-- or take one off, up to models::channel::MAX_PINS a channel
-- (db::channels::pin). The channel's header lists them.
--
-- Pinning changes the message's row, so `channel_message_edited` tells the
-- channel's open pages.

ALTER TABLE channel_messages
    ADD COLUMN pinned_at TIMESTAMPTZ,
    ADD COLUMN pinned_by UUID REFERENCES users (id) ON DELETE SET NULL;

CREATE INDEX channel_messages_pinned ON channel_messages (channel_id, pinned_at DESC) WHERE pinned_at IS NOT NULL;
