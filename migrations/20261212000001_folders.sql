-- Folders in every document space (`models::folder`): documents of kind
-- 'folder' that others sit under (`space_docs.parent_id`), as a page sits
-- under a page. The board's side panel lists folders beside pages, and
-- every document can move in and out of them, so any document but a
-- record's body (a work item's, whose row tells of its own changes)
-- coming, going, moving or being renamed changes it.
CREATE OR REPLACE FUNCTION space_doc_nav_changed() RETURNS trigger AS $$
BEGIN
    IF TG_OP <> 'INSERT' AND OLD.kind <> 'work-item' THEN
        PERFORM notify_changed('board_nav', OLD.board_id);
    END IF;
    IF TG_OP <> 'DELETE' AND NEW.kind <> 'work-item' THEN
        PERFORM notify_changed('board_nav', NEW.board_id);
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;
