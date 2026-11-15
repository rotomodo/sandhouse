-- A chat's newest messages, and each older page, in the order it shows
-- them (`db::channels::message_rows`): replies in threads left out, and
-- the id after the time, since messages can share one. The index from
-- `board_spaces` stays for what counts messages since a time, replies
-- and all (`mark_read`'s check, unread counts).
CREATE INDEX channel_messages_page ON channel_messages (channel_id, created_at DESC, id DESC)
    WHERE thread_id IS NULL;
