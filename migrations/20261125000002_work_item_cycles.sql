-- Cycles (sprints), Plane style (models::work_item::Cycle): a stretch of
-- dates on one todo board, with the work items planned for it. An item is in
-- at most one, on its own todo board; deleting a cycle leaves its items, out
-- of any cycle.
CREATE TABLE work_item_cycles (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    space_id   UUID        NOT NULL,
    name       TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    starts_on  DATE        NOT NULL,
    ends_on    DATE        NOT NULL CHECK (ends_on >= starts_on),
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Checked at commit, as for work items (see 20261030000001).
    FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id)
        ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED
);

CREATE INDEX work_item_cycles_space_idx ON work_item_cycles (space_id, starts_on);

ALTER TABLE work_items ADD COLUMN cycle_id UUID REFERENCES work_item_cycles (id) ON DELETE SET NULL;

CREATE INDEX work_items_cycle_idx ON work_items (cycle_id) WHERE cycle_id IS NOT NULL;

-- The todo board lists its cycles. (Items moving in and out of one are
-- changes to work_items, which already notify.)
CREATE TRIGGER work_item_cycles_changed AFTER INSERT OR UPDATE OR DELETE ON work_item_cycles
    FOR EACH ROW EXECUTE FUNCTION space_contents_changed();
