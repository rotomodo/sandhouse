-- Whether anyone but a document's maker has changed it. Those who may add
-- documents but not delete them may still put one in the trash that only
-- they have worked on (an untitled page made by mistake), with what's
-- under it (`Actor::may_bin`, `db::space_docs::only_by`).
--
-- Every write names who made it (`updated_by`), so a trigger keeps this
-- up to date for every way in. Once set it stays set.
ALTER TABLE space_docs ADD COLUMN others_edited BOOLEAN NOT NULL DEFAULT false;

CREATE FUNCTION space_doc_others_edited() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.updated_by IS DISTINCT FROM NEW.created_by THEN
        NEW.others_edited := true;
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER space_docs_others_edited BEFORE INSERT OR UPDATE OF created_by, updated_by ON space_docs
    FOR EACH ROW EXECUTE FUNCTION space_doc_others_edited();

-- The documents already there, from what's left of who changed them: the
-- last writer, the kept versions and the edits not yet folded in. Older
-- history is gone, so one with no maker, or anyone else in what's left,
-- counts as shared.
UPDATE space_docs d SET others_edited = true
WHERE d.created_by IS NULL
   OR d.updated_by IS DISTINCT FROM d.created_by
   OR EXISTS (SELECT 1 FROM space_doc_versions v WHERE v.doc_id = d.id AND v.edited_by IS DISTINCT FROM d.created_by)
   OR EXISTS (SELECT 1 FROM space_doc_edits e WHERE e.doc_id = d.id AND e.by_user IS DISTINCT FROM d.created_by);
