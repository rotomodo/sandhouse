-- Deleting an account that owns a board with a deck or a diagram in it
-- failed: removing the user sets `created_by` (and the like) to NULL on
-- those rows, and that update checked the row's (space_id, board_id) key
-- after the board's cascade had already deleted the space, before it got
-- to the row itself.
--
-- Checking the key at commit instead fixes it: by then the cascade has
-- deleted the row, and a row that's gone isn't checked. Rows that really
-- point at a missing space are still refused, at commit. ON DELETE CASCADE
-- itself still happens straight away (Postgres never defers actions).

ALTER TABLE work_items  ALTER CONSTRAINT work_items_space_id_board_id_fkey  DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE board_pages ALTER CONSTRAINT board_pages_space_id_board_id_fkey DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE study_decks ALTER CONSTRAINT study_decks_space_id_board_id_fkey DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE diagrams    ALTER CONSTRAINT diagrams_space_id_board_id_fkey    DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE space_apps  ALTER CONSTRAINT space_apps_space_id_board_id_fkey  DEFERRABLE INITIALLY DEFERRED;
