-- Dragging things around on a board: work items and pages keep the order
-- people put them in, and work items go to the trash like pages do (and
-- can be dragged there).
--
-- IF NOT EXISTS so it can be applied by hand on a dev database before the
-- app's own run records it.

-- Where a work item sits in its state's group or column, smallest first.
-- Only compared within one state on one board; moving an item renumbers
-- its new group (see db::work_items::place). Starts newest first, which is
-- how they were listed before.
ALTER TABLE work_items
    ADD COLUMN IF NOT EXISTS position   INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS trashed_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS trashed_by UUID REFERENCES users (id) ON DELETE SET NULL;

UPDATE work_items w SET position = o.position
FROM (
    SELECT id, (row_number() OVER (PARTITION BY board_id, state ORDER BY number DESC) - 1)::int AS position
    FROM work_items
) AS o
WHERE o.id = w.id;

CREATE INDEX IF NOT EXISTS work_items_trashed_idx ON work_items (board_id, trashed_at) WHERE trashed_at IS NOT NULL;

-- Reordering an item, or moving it to the trash and back, isn't editing
-- it: only a change to what it says moves its "updated" time.
DROP TRIGGER IF EXISTS work_items_set_updated_at ON work_items;
CREATE TRIGGER work_items_set_updated_at
    BEFORE UPDATE OF title, description, state, priority, assignee_id, due_on ON work_items
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- Where a page sits among the pages beside it (same parent), smallest
-- first. Starts oldest first, which is how the tree listed them before.
ALTER TABLE board_pages ADD COLUMN IF NOT EXISTS position INTEGER NOT NULL DEFAULT 0;

UPDATE board_pages p SET position = o.position
FROM (
    SELECT id, (row_number() OVER (PARTITION BY board_id, parent_id ORDER BY created_at, id) - 1)::int AS position
    FROM board_pages
) AS o
WHERE o.id = p.id;
