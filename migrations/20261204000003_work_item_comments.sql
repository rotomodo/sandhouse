-- Comments on a work item (models::work_item::Comment): a thread under its
-- description, oldest first. Each is its author's to change; theirs or an
-- editor's to delete. Not part of a board's snapshots, like the board's
-- channels: they're talk about the work, not the work.
CREATE TABLE work_item_comments (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id     UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    work_item_id UUID        NOT NULL REFERENCES work_items (id) ON DELETE CASCADE,
    -- NULL once they've deleted their account; the comment stays.
    author_id    UUID        REFERENCES users (id) ON DELETE SET NULL,
    body         TEXT        NOT NULL CHECK (char_length(body) BETWEEN 1 AND 10000),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    edited_at    TIMESTAMPTZ
);

CREATE INDEX work_item_comments_item_idx ON work_item_comments (work_item_id, created_at);

-- The item's page lists them; its row or card counts them.
CREATE TRIGGER work_item_comments_changed AFTER INSERT OR UPDATE OR DELETE ON work_item_comments
    FOR EACH ROW EXECUTE FUNCTION work_item_subitems_changed();

-- Someone @mentioned you in a comment, or commented on an item you're on.
-- Its own kind, kept out of InboxFeed::notices (apps from before it
-- wouldn't know it) and listed in InboxFeed::comments instead.
ALTER TABLE notifications
    ADD COLUMN comment_id UUID REFERENCES work_item_comments (id) ON DELETE CASCADE,
    DROP CONSTRAINT notifications_kind_check,
    ADD CONSTRAINT notifications_kind_check CHECK (kind IN (
        'member_joined', 'join_request', 'board_invite', 'work_item', 'meeting', 'meeting_soon',
        'work_item_comment'
    ));
