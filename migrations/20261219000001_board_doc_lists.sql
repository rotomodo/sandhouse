-- How many times each board's list of documents has changed: one added or
-- removed, moved, renamed, put in the trash or out, or its size or summary
-- changed (what `Topic::BoardList` announces). With the sum of its
-- documents' edit numbers, it tells the apps whether a board they keep but
-- don't have open changed since they last pulled it (`db::sync::marks`),
-- without pulling it. Bumped by the same trigger as the notice, so never
-- by typing: no row every edit waits on.
--
-- No foreign key: a board's documents go with it, and their trigger would
-- write a row for the board being deleted. A deleted board's row stays,
-- a few bytes, never read again.
CREATE TABLE board_doc_lists (
    board_id UUID PRIMARY KEY,
    changes BIGINT NOT NULL DEFAULT 0
);

CREATE OR REPLACE FUNCTION space_doc_list_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    board UUID := CASE WHEN TG_OP = 'DELETE' THEN OLD.board_id ELSE NEW.board_id END;
BEGIN
    PERFORM notify_changed('board_list', board);
    INSERT INTO board_doc_lists (board_id, changes) VALUES (board, 1)
        ON CONFLICT (board_id) DO UPDATE SET changes = board_doc_lists.changes + 1;
    RETURN NULL;
END $$;
