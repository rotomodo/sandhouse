-- Apps keeping a board's documents on the device (`models::sync`) hear
-- when any of them changes (`Topic::BoardDocs`): one is added or removed,
-- edited (`head` moves), or moved, renamed or trashed. Postgres sends one
-- notice per transaction for the same board.
CREATE FUNCTION space_doc_board_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM notify_changed('board_docs', OLD.board_id);
    ELSE
        PERFORM notify_changed('board_docs', NEW.board_id);
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER space_docs_board_changed AFTER INSERT OR DELETE ON space_docs
    FOR EACH ROW EXECUTE FUNCTION space_doc_board_changed();
CREATE TRIGGER space_docs_board_updated AFTER UPDATE ON space_docs
    FOR EACH ROW WHEN (
        OLD.head IS DISTINCT FROM NEW.head OR OLD.title IS DISTINCT FROM NEW.title
        OR OLD.parent_id IS DISTINCT FROM NEW.parent_id OR OLD.position IS DISTINCT FROM NEW.position
        OR OLD.trashed_at IS DISTINCT FROM NEW.trashed_at OR OLD.space_id IS DISTINCT FROM NEW.space_id
    )
    EXECUTE FUNCTION space_doc_board_changed();
