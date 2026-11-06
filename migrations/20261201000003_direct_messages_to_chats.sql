-- Moves direct messages into direct chats (see *_off_board_chats.sql) and
-- drops their old tables. Ids are kept: a conversation's id is its chat's
-- (so /messages/<id> links and push notices still lead there), and a
-- message's is its channel message's (so reports of it still point at it).
--
-- Can't be undone: back up first.

-- Moving history isn't news: no pushes, no change notices.
ALTER TABLE channel_messages DISABLE TRIGGER push_channel_message;
ALTER TABLE channel_messages DISABLE TRIGGER channel_messages_changed;
ALTER TABLE channel_members DISABLE TRIGGER channel_members_changed;
ALTER TABLE channel_members DISABLE TRIGGER channel_members_inbox_changed;
ALTER TABLE channel_reads DISABLE TRIGGER channel_reads_changed;

INSERT INTO board_channels (id, board_id, kind, name, members_only, is_chat, created_by, created_at, direct_key, post_id)
SELECT c.id, NULL, 'text', '', true, true,
       (SELECT m.sender_id FROM messages m WHERE m.conversation_id = c.id ORDER BY m.created_at LIMIT 1),
       c.created_at, c.direct_key, c.post_id
  FROM conversations c;

INSERT INTO channel_members (channel_id, user_id, added_at, accepted_at, declined_at)
SELECT conversation_id, user_id, joined_at, accepted_at, declined_at
  FROM conversation_members;

INSERT INTO channel_messages (id, channel_id, author_id, body, created_at)
SELECT id, conversation_id, sender_id, body, created_at
  FROM messages;

INSERT INTO channel_reads (user_id, channel_id, read_at)
SELECT user_id, conversation_id, last_read_at
  FROM conversation_members
 WHERE last_read_at IS NOT NULL;

UPDATE push_notices SET channel_message_id = message_id, message_id = NULL
 WHERE message_id IS NOT NULL;

ALTER TABLE channel_messages ENABLE TRIGGER push_channel_message;
ALTER TABLE channel_messages ENABLE TRIGGER channel_messages_changed;
ALTER TABLE channel_members ENABLE TRIGGER channel_members_changed;
ALTER TABLE channel_members ENABLE TRIGGER channel_members_inbox_changed;
ALTER TABLE channel_reads ENABLE TRIGGER channel_reads_changed;

ALTER TABLE push_notices
    DROP CONSTRAINT push_notices_check,
    DROP COLUMN message_id,
    ADD CONSTRAINT push_notices_check CHECK (num_nonnulls(notification_id, friend_id, channel_message_id) = 1);

DROP TABLE messages;
DROP TABLE conversation_members;
DROP TABLE conversations;
DROP FUNCTION messages_changed();
DROP FUNCTION push_message();
