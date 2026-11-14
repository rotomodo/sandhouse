-- Streaming documents' edits to the connections that have them open
-- (docs/plans/doc-stream.md).
--
-- Each edit, once it commits, on a channel of its own: the document, its
-- number, and the edit itself when it fits in the notice (8000 bytes at
-- most; base64 makes it a third bigger), so servers pass typing on without
-- reading it. `space_doc_edits` is only ever written by saving a document
-- (`db::space_docs::save_as`), so this covers every way in.
CREATE FUNCTION space_doc_edit_made() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('ant_doc_edits', json_build_object(
        'doc', NEW.doc_id,
        'seq', NEW.seq,
        -- encode() breaks lines every 76 characters.
        'edit', CASE WHEN octet_length(NEW.edit) <= 5000
                     THEN translate(encode(NEW.edit, 'base64'), E'\n', '') END
    )::text);
    RETURN NULL;
END $$;

CREATE TRIGGER space_doc_edits_made AFTER INSERT ON space_doc_edits
    FOR EACH ROW EXECUTE FUNCTION space_doc_edit_made();

-- What a board's lists show of its documents changed (`Topic::BoardList`):
-- one added or removed, moved, renamed, put in the trash or out, or its
-- size or summary changed; never just typing, which the edits above
-- carry. `board_docs` still fires on every edit, for apps from before.
CREATE FUNCTION space_doc_list_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM notify_changed('board_list', OLD.board_id);
    ELSE
        PERFORM notify_changed('board_list', NEW.board_id);
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER space_docs_list_changed AFTER INSERT OR DELETE ON space_docs
    FOR EACH ROW EXECUTE FUNCTION space_doc_list_changed();
CREATE TRIGGER space_docs_list_updated AFTER UPDATE ON space_docs
    FOR EACH ROW WHEN (
        OLD.title IS DISTINCT FROM NEW.title OR OLD.parent_id IS DISTINCT FROM NEW.parent_id
        OR OLD.position IS DISTINCT FROM NEW.position OR OLD.trashed_at IS DISTINCT FROM NEW.trashed_at
        OR OLD.space_id IS DISTINCT FROM NEW.space_id OR OLD.size IS DISTINCT FROM NEW.size
        OR OLD.summary IS DISTINCT FROM NEW.summary
    )
    EXECUTE FUNCTION space_doc_list_changed();
