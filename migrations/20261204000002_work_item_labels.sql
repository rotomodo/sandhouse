-- Labels on work items, Linear style (models::work_item::Label): each todo
-- board has its own, a name and a color, and an item carries any of its
-- todo board's. Deleting a label takes it off every item.
CREATE TABLE work_item_labels (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    space_id   UUID        NOT NULL,
    name       TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 40),
    -- models::work_item::LabelColor's slugs.
    color      TEXT        NOT NULL CHECK (color IN (
                               'gray', 'red', 'orange', 'yellow', 'green', 'teal', 'blue', 'purple', 'pink')),
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Checked at commit, as for cycles.
    FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id)
        ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED
);

-- One of each name per todo board, whatever its case.
CREATE UNIQUE INDEX work_item_labels_name_idx ON work_item_labels (space_id, lower(name));

-- Which items carry which labels.
CREATE TABLE work_item_label_links (
    board_id     UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    work_item_id UUID        NOT NULL REFERENCES work_items (id) ON DELETE CASCADE
                             DEFERRABLE INITIALLY IMMEDIATE,
    label_id     UUID        NOT NULL REFERENCES work_item_labels (id) ON DELETE CASCADE
                             DEFERRABLE INITIALLY IMMEDIATE,
    added_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (work_item_id, label_id)
);

CREATE INDEX work_item_label_links_label_idx ON work_item_label_links (label_id);

-- The todo board lists its labels; an item's page and row show its own.
CREATE TRIGGER work_item_labels_changed AFTER INSERT OR UPDATE OR DELETE ON work_item_labels
    FOR EACH ROW EXECUTE FUNCTION space_contents_changed();
CREATE TRIGGER work_item_label_links_changed AFTER INSERT OR UPDATE OR DELETE ON work_item_label_links
    FOR EACH ROW EXECUTE FUNCTION work_item_subitems_changed();

-- Part of a board's snapshots (history::scope::TABLES).
CREATE TRIGGER work_item_labels_history AFTER INSERT OR UPDATE OR DELETE ON work_item_labels
    FOR EACH ROW EXECUTE FUNCTION note_board_content_changed();
CREATE TRIGGER work_item_label_links_history AFTER INSERT OR UPDATE OR DELETE ON work_item_label_links
    FOR EACH ROW EXECUTE FUNCTION note_board_content_changed();
