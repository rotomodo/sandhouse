-- Pages (wikis', pages spaces', study notes) and LaTeX documents as space
-- documents (`models::page::PAGE`, `models::latex::LATEX`;
-- docs/plans/document-store.md), as decks, diagrams and slides became.
-- Rust moves the old rows over (`ant-worker migrate`, `backend::migrate`);
-- the old tables (`board_pages`, `page_revisions`, `page_members`,
-- `latex_docs`, `latex_files`) stay, unread, until a later migration drops
-- them. Dropping them fires no row triggers, so the stored files the new
-- tables share keys with stay.

-- Where a document sits among its siblings (pages and LaTeX documents are
-- dragged into order), beside where it sits (`space_id`, `parent_id`).
ALTER TABLE space_docs ADD COLUMN position INTEGER NOT NULL DEFAULT 0;

-- What lists show beside the title, kept from the document like the
-- title is (`Kind::summary`): a page's icon and whether it's a template.
ALTER TABLE space_docs ADD COLUMN summary JSONB NOT NULL DEFAULT '{}';

-- Every document's history: one row per stretch of someone's editing,
-- pointing at the Loro version it ended at (`space_doc::version`). The
-- document keeps its whole history, so any of them can be read back.
CREATE TABLE space_doc_versions (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    doc_id     UUID        NOT NULL REFERENCES space_docs (id) ON DELETE CASCADE,
    version    TEXT        NOT NULL,
    title      TEXT        NOT NULL,
    edited_by  UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX space_doc_versions_doc ON space_doc_versions (doc_id, created_at DESC, id DESC);

-- A LaTeX document's uploaded files (figures, fonts): stored objects by
-- path. Its text files are in the document.
CREATE TABLE latex_uploads (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    doc_id     UUID        NOT NULL REFERENCES space_docs (id) ON DELETE CASCADE DEFERRABLE,
    path       TEXT        NOT NULL CHECK (char_length(path) BETWEEN 1 AND 255),
    object_key TEXT        NOT NULL,
    data_size  BIGINT      NOT NULL,
    updated_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (doc_id, path)
);
CREATE TRIGGER latex_uploads_object_gone AFTER DELETE OR UPDATE OF object_key ON latex_uploads
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('object_key');
CREATE TRIGGER latex_uploads_changed AFTER INSERT OR UPDATE OR DELETE ON latex_uploads
    FOR EACH ROW EXECUTE FUNCTION latex_doc_changed();
CREATE TRIGGER latex_uploads_history AFTER INSERT OR UPDATE OR DELETE ON latex_uploads
    FOR EACH ROW EXECUTE FUNCTION note_board_content_changed();

-- A stored object is in use while an upload (or, until they're dropped,
-- an old file row) or a board snapshot has it.
CREATE OR REPLACE FUNCTION object_in_use(key TEXT) RETURNS boolean AS $$
    SELECT EXISTS (SELECT 1 FROM latex_uploads WHERE object_key = key)
        OR EXISTS (SELECT 1 FROM latex_files WHERE object_key = key)
        OR EXISTS (SELECT 1 FROM board_snapshot_objects WHERE object_key = key)
$$ LANGUAGE sql STABLE;

-- Marking the board's history changed, for uploads too (their board is
-- their document's).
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
    ELSIF TG_TABLE_NAME = 'page_members' THEN
        SELECT board_id INTO board FROM board_pages WHERE id = r.page_id;
    ELSIF TG_TABLE_NAME = 'work_item_subitems' THEN
        SELECT board_id INTO board FROM work_items WHERE id = r.work_item_id;
    ELSIF TG_TABLE_NAME = 'study_cards' THEN
        SELECT board_id INTO board FROM study_decks WHERE id = r.deck_id;
    ELSIF TG_TABLE_NAME = 'latex_files' THEN
        SELECT board_id INTO board FROM latex_docs WHERE id = r.doc_id;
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

-- A document's last compile belongs to the document now. NOT VALID: the
-- rows there point at LaTeX documents not yet moved (they keep their ids,
-- so they will be valid once moved); new rows are checked.
ALTER TABLE latex_builds DROP CONSTRAINT latex_builds_doc_id_fkey;
ALTER TABLE latex_builds
    ADD CONSTRAINT latex_builds_doc_id_fkey
    FOREIGN KEY (doc_id) REFERENCES space_docs (id) ON DELETE CASCADE NOT VALID;

-- A wiki's home page is a document too (same ids, NOT VALID as above).
ALTER TABLE spaces DROP CONSTRAINT spaces_home_page_id_fkey;
ALTER TABLE spaces
    ADD CONSTRAINT spaces_home_page_id_fkey
    FOREIGN KEY (home_page_id) REFERENCES space_docs (id) ON DELETE SET NULL DEFERRABLE INITIALLY IMMEDIATE NOT VALID;

-- The board's page tree (and its LaTeX list) changes when a page comes or
-- goes, or what the tree shows of it changes.
CREATE OR REPLACE FUNCTION space_doc_nav_changed() RETURNS trigger AS $$
BEGIN
    IF TG_OP <> 'INSERT' AND OLD.kind IN ('page', 'latex') THEN
        PERFORM notify_changed('board_nav', OLD.board_id);
    END IF;
    IF TG_OP <> 'DELETE' AND NEW.kind IN ('page', 'latex') THEN
        PERFORM notify_changed('board_nav', NEW.board_id);
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER space_docs_added_or_removed AFTER INSERT OR DELETE ON space_docs
    FOR EACH ROW EXECUTE FUNCTION space_doc_nav_changed();
CREATE TRIGGER space_docs_nav_changed AFTER UPDATE ON space_docs
    FOR EACH ROW WHEN (
        OLD.title IS DISTINCT FROM NEW.title OR OLD.summary IS DISTINCT FROM NEW.summary
        OR OLD.parent_id IS DISTINCT FROM NEW.parent_id OR OLD.position IS DISTINCT FROM NEW.position
        OR OLD.trashed_at IS DISTINCT FROM NEW.trashed_at OR OLD.space_id IS DISTINCT FROM NEW.space_id
    )
    EXECUTE FUNCTION space_doc_nav_changed();

-- What links and embeds can point at: everything but work items is a
-- document now.
CREATE OR REPLACE VIEW items AS
    SELECT 'work-item' AS kind, id, board_id, space_id, title, number, trashed_at, updated_at FROM work_items
    UNION ALL
    SELECT kind, id, board_id, space_id, title, NULL::integer, trashed_at, updated_at FROM space_docs
    WHERE kind IN ('page', 'deck', 'diagram', 'slides', 'latex');

-- A document's links are those in its text: a page's body too.
CREATE OR REPLACE FUNCTION relink_space_doc() RETURNS trigger AS $$
BEGIN
    IF NEW.kind IN ('page', 'deck', 'diagram', 'slides') THEN
        PERFORM relink_item(NEW.kind, NEW.id, NEW.plain_text);
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;
