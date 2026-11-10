-- The tables spaces' content lived in before it was documents
-- (docs/plans/document-store.md), with what only they used. Their rows were
-- moved into `space_docs` by `ant-worker migrate` (`backend::migrate`),
-- which a release before this one ran; this refuses to run while any row is
-- still unmoved, so nothing is lost by deploying it too early.

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM study_decks d WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = d.id))
        OR EXISTS (SELECT 1 FROM study_quizzes q WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = q.id))
        OR EXISTS (SELECT 1 FROM diagrams g WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = g.id))
        OR EXISTS (SELECT 1 FROM presentations p WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = p.id))
        OR EXISTS (SELECT 1 FROM board_pages p WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = p.id))
        OR EXISTS (SELECT 1 FROM latex_docs l WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = l.id))
        OR EXISTS (SELECT 1 FROM work_items w WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = w.id))
    THEN
        RAISE EXCEPTION 'spaces'' content hasn''t all been moved into documents: deploy the release before '
            'this migration and run `ant-worker migrate` first (docs/plans/document-store.md)';
    END IF;
END $$;

-- LaTeX files' stored objects that no upload took over, for the job that
-- clears out stored objects nothing uses (dropping a table fires no row
-- triggers).
INSERT INTO stored_files_gone (object_key)
SELECT object_key FROM latex_files WHERE object_key IS NOT NULL
ON CONFLICT DO NOTHING;

DROP TRIGGER board_members_leave_pages ON board_members;

DROP TABLE
    page_members, page_revisions, board_pages,
    latex_files, latex_docs,
    study_progress, study_quiz_attempts, study_quizzes, study_cards, study_decks,
    diagrams, presentations,
    work_item_subitems, work_item_checklists;

DROP FUNCTION leave_page_lists();
DROP FUNCTION page_visible(uuid, uuid);
DROP FUNCTION page_member_ids(uuid);
DROP FUNCTION page_limited(uuid);
DROP FUNCTION page_owner(uuid);
DROP FUNCTION page_limits(uuid);
DROP FUNCTION page_members_changed();
DROP FUNCTION bump_page_version();
DROP FUNCTION page_body_written();
DROP FUNCTION relink_page();
DROP FUNCTION latex_doc_renamed();
DROP FUNCTION latex_file_bump();
DROP FUNCTION note_latex_file_activity();
DROP FUNCTION note_card_activity();
DROP FUNCTION relink_card();
DROP FUNCTION relink_deck(uuid);
DROP FUNCTION diagram_changed();
DROP FUNCTION relink_diagram();
DROP FUNCTION relink_presentation();
DROP TYPE page_limit;

-- A stored object is in use while an upload or a board snapshot has it.
CREATE OR REPLACE FUNCTION object_in_use(key TEXT) RETURNS boolean AS $$
    SELECT EXISTS (SELECT 1 FROM latex_uploads WHERE object_key = key)
        OR EXISTS (SELECT 1 FROM board_snapshot_objects WHERE object_key = key)
$$ LANGUAGE sql STABLE;

-- Marking the board's history changed, without the old tables' branches.
CREATE OR REPLACE FUNCTION note_board_content_changed() RETURNS trigger AS $$
DECLARE
    r RECORD;
    board UUID;
BEGIN
    IF TG_OP = 'DELETE' THEN r := OLD; ELSE r := NEW; END IF;
    -- One branch per way to the board: each reads only its own table's
    -- columns.
    IF TG_TABLE_NAME IN ('space_members', 'space_app_data') THEN
        SELECT board_id INTO board FROM spaces WHERE id = r.space_id;
    ELSIF TG_TABLE_NAME = 'latex_uploads' THEN
        SELECT board_id INTO board FROM space_docs WHERE id = r.doc_id;
    ELSE
        board := r.board_id;
    END IF;
    IF board IS NULL THEN
        RETURN NULL;
    END IF;
    UPDATE board_history_state SET changed = true WHERE board_id = board AND NOT changed;
    IF NOT FOUND THEN
        INSERT INTO board_history_state (board_id)
        SELECT board WHERE EXISTS (SELECT 1 FROM boards WHERE id = board)
        ON CONFLICT (board_id) DO NOTHING;
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

-- Keys that pointed at the old tables' rows, which the documents kept the
-- ids of: checked now. Anything a deleted document left behind goes first.
DELETE FROM latex_builds b WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = b.doc_id);
ALTER TABLE latex_builds VALIDATE CONSTRAINT latex_builds_doc_id_fkey;
UPDATE spaces SET home_page_id = NULL
WHERE home_page_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = home_page_id);
ALTER TABLE spaces VALIDATE CONSTRAINT spaces_home_page_id_fkey;

-- A work item's body is its document (`models::work_item::WORK_ITEM`, the
-- same id): never one without the other. Checked at commit, so either can
-- be written first.
ALTER TABLE work_items
    ADD CONSTRAINT work_items_body_fkey
    FOREIGN KEY (id) REFERENCES space_docs (id) DEFERRABLE INITIALLY DEFERRED;
