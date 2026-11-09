-- Named checklists on a work item, Trello style
-- (models::work_item::Checklist): an item has any number, each with a
-- title and its own sub-items, in the order they were added. Sub-items
-- were one list per item; each item that had some gets a checklist named
-- "Checklist" holding them, with the item's own id (history::restore
-- does the same for snapshots taken before this).
CREATE TABLE work_item_checklists (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id     UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    work_item_id UUID        NOT NULL REFERENCES work_items (id) ON DELETE CASCADE
                             -- As the other tables in a snapshot (board history).
                             DEFERRABLE INITIALLY IMMEDIATE,
    title        TEXT        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 255),
    -- Only compared within one item's.
    position     INTEGER     NOT NULL,
    created_by   UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- For sub-items' key below: a sub-item's checklist is on its own item.
    UNIQUE (id, work_item_id)
);

CREATE INDEX work_item_checklists_item_idx ON work_item_checklists (work_item_id, position);

INSERT INTO work_item_checklists (id, board_id, work_item_id, title, position, created_at)
SELECT w.id, w.board_id, w.id, 'Checklist', 1, min(t.created_at)
FROM work_items w JOIN work_item_subitems t ON t.work_item_id = w.id
GROUP BY w.id, w.board_id;

ALTER TABLE work_item_subitems ADD COLUMN checklist_id UUID;
UPDATE work_item_subitems SET checklist_id = work_item_id;
ALTER TABLE work_item_subitems
    ALTER COLUMN checklist_id SET NOT NULL,
    ADD CONSTRAINT work_item_subitems_checklist_fkey FOREIGN KEY (checklist_id, work_item_id)
        REFERENCES work_item_checklists (id, work_item_id) ON DELETE CASCADE DEFERRABLE INITIALLY IMMEDIATE;

-- Positions are now compared within one checklist's.
DROP INDEX work_item_subitems_item_idx;
CREATE INDEX work_item_subitems_item_idx ON work_item_subitems (work_item_id);
CREATE INDEX work_item_subitems_checklist_idx ON work_item_subitems (checklist_id, position);

-- The item's page lists them; its row or card counts their sub-items.
CREATE TRIGGER work_item_checklists_changed AFTER INSERT OR UPDATE OR DELETE ON work_item_checklists
    FOR EACH ROW EXECUTE FUNCTION work_item_subitems_changed();

-- Part of a board's snapshots (history::scope::TABLES).
CREATE TRIGGER work_item_checklists_history AFTER INSERT OR UPDATE OR DELETE ON work_item_checklists
    FOR EACH ROW EXECUTE FUNCTION note_board_content_changed();
