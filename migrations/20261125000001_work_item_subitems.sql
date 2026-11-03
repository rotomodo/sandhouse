-- Sub-items: a work item's checklist, Trello style (models::work_item::SubItem).
-- Each is a line to tick off, in the order people put them in, and can move
-- to another work item on the same board. They go with their item: into the
-- trash with it (left alone there, unchangeable), and deleted with it.
CREATE TABLE work_item_subitems (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID        NOT NULL REFERENCES work_items (id) ON DELETE CASCADE,
    title        TEXT        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 255),
    done         BOOLEAN     NOT NULL DEFAULT false,
    -- Only compared within one item's.
    position     INTEGER     NOT NULL,
    created_by   UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX work_item_subitems_item_idx ON work_item_subitems (work_item_id, position);

-- The item's page lists them, and its row or card on the todo board counts
-- them ("2/5"), so both hear about a change: the item it left, and the one
-- it's on now.
CREATE FUNCTION work_item_subitems_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM notify_changed('work_item', OLD.work_item_id);
        PERFORM notify_changed('space', (SELECT space_id FROM work_items WHERE id = OLD.work_item_id));
    END IF;
    IF TG_OP <> 'DELETE' THEN
        PERFORM notify_changed('work_item', NEW.work_item_id);
        PERFORM notify_changed('space', (SELECT space_id FROM work_items WHERE id = NEW.work_item_id));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER work_item_subitems_changed AFTER INSERT OR UPDATE OR DELETE ON work_item_subitems
    FOR EACH ROW EXECUTE FUNCTION work_item_subitems_changed();
