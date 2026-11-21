-- Activity is only noted for spaces that are still there. Deleting an
-- account deletes its boards' spaces and, in the same statement, clears its
-- name off what it made elsewhere (`ON DELETE SET NULL`): that's an update
-- to a work item or app, which noted activity for its space, and when the
-- space was one going too, the note broke `space_activity`'s foreign key
-- and the whole deletion failed. Any account owning a board with such a
-- space couldn't delete itself.
CREATE OR REPLACE FUNCTION note_space_activity() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO space_activity (space_id, day)
    SELECT NEW.space_id, current_date
    WHERE EXISTS (SELECT 1 FROM spaces WHERE id = NEW.space_id)
    ON CONFLICT DO NOTHING;
    RETURN NULL;
END $$;
