-- Board history: snapshots of what's in a board's spaces, kept in the file
-- store (R2), to bring a board back to how it was at some time
-- (backend::history, docs/guides/board-history.md).
--
-- A snapshot is a manifest listing every row of the board's space tables
-- (backend::history::scope) by key and content hash, pointing into packs:
-- zstd-compressed runs of rows. A snapshot only writes the rows that
-- changed since the one it builds on, so most are small. Postgres keeps
-- the index: which snapshots there are, which packs each reads, and which
-- uploaded files (LaTeX files' objects) each needs, so nothing they use is
-- deleted.

CREATE TABLE board_snapshots (
    id             UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id       UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    -- 'recent': taken after changes, at most every 15 minutes, kept two
    --   weeks; 'daily': the first one each day, kept for good;
    -- 'before_restore': what a restore replaced, kept like a daily one.
    kind           TEXT        NOT NULL CHECK (kind IN ('recent', 'daily', 'before_restore')),
    taken_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    manifest_key   TEXT        NOT NULL UNIQUE,
    -- Rows in it, and bytes it added (its new pack, compressed).
    row_count      INTEGER     NOT NULL CHECK (row_count >= 0),
    added_bytes    BIGINT      NOT NULL CHECK (added_bytes >= 0),
    -- The schema it was taken under: the latest migration's version.
    schema_version BIGINT      NOT NULL,
    -- For 'before_restore': who restored, and to which snapshot (taken when).
    by_user        UUID        REFERENCES users (id) ON DELETE SET NULL,
    restored_to    UUID        REFERENCES board_snapshots (id) ON DELETE SET NULL,
    restored_to_at TIMESTAMPTZ
);

CREATE INDEX board_snapshots_board ON board_snapshots (board_id, taken_at DESC);
CREATE INDEX board_snapshots_recent ON board_snapshots (taken_at) WHERE kind = 'recent';

-- Packs, by the key of their object.
CREATE TABLE board_snapshot_packs (
    key        TEXT        PRIMARY KEY,
    board_id   UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    bytes      BIGINT      NOT NULL CHECK (bytes >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- The packs each snapshot reads. A pack nothing reads any more goes
-- (db::history::prune).
CREATE TABLE board_snapshot_refs (
    snapshot_id UUID NOT NULL REFERENCES board_snapshots (id) ON DELETE CASCADE,
    pack_key    TEXT NOT NULL REFERENCES board_snapshot_packs (key),
    PRIMARY KEY (snapshot_id, pack_key)
);

CREATE INDEX board_snapshot_refs_pack ON board_snapshot_refs (pack_key);

-- Uploaded files each snapshot's rows point at, kept while it is.
CREATE TABLE board_snapshot_objects (
    snapshot_id UUID NOT NULL REFERENCES board_snapshots (id) ON DELETE CASCADE,
    object_key  TEXT NOT NULL,
    PRIMARY KEY (snapshot_id, object_key)
);

CREATE INDEX board_snapshot_objects_key ON board_snapshot_objects (object_key);

-- Whether a board's spaces changed since its last snapshot, and when the
-- last ones were taken; the background job snapshots changed boards.
CREATE TABLE board_history_state (
    board_id      UUID        PRIMARY KEY REFERENCES boards (id) ON DELETE CASCADE,
    changed       BOOLEAN     NOT NULL DEFAULT true,
    last_taken_at TIMESTAMPTZ,
    last_daily_at TIMESTAMPTZ
);

-- Every board with spaces gets its first (daily) snapshot.
INSERT INTO board_history_state (board_id) SELECT DISTINCT board_id FROM spaces;

-- Marks a row's board changed. Cheap when it's marked already: the UPDATE
-- finds nothing to do and takes no lock. A row going with its board (the
-- board deleted) marks nothing.
CREATE FUNCTION note_board_content_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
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
END $$;

DO $$
DECLARE
    t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY[
        'spaces', 'space_members', 'space_apps', 'space_app_data', 'board_pages', 'page_members',
        'work_item_cycles', 'work_items', 'work_item_subitems', 'study_decks', 'study_cards',
        'diagrams', 'presentations', 'latex_docs', 'latex_files', 'latex_refs'
    ] LOOP
        EXECUTE format(
            'CREATE TRIGGER %I AFTER INSERT OR UPDATE OR DELETE ON %I
             FOR EACH ROW EXECUTE FUNCTION note_board_content_changed()',
            t || '_history', t
        );
    END LOOP;
END $$;

-- A restore writes every table at once, in any order, and checks the keys
-- between them when it commits (SET CONSTRAINTS ALL DEFERRED). Everything
-- else still checks them at once.
DO $$
DECLARE
    c RECORD;
BEGIN
    FOR c IN
        SELECT conrelid::regclass::text AS tab, conname
        FROM pg_constraint
        WHERE contype = 'f' AND NOT condeferrable
          AND conrelid::regclass::text IN (
              'spaces', 'space_members', 'space_apps', 'space_app_data', 'board_pages', 'page_members',
              'work_item_cycles', 'work_items', 'work_item_subitems', 'study_decks', 'study_cards',
              'diagrams', 'presentations', 'latex_docs', 'latex_files', 'latex_refs')
          AND confrelid::regclass::text IN (
              'spaces', 'space_members', 'space_apps', 'space_app_data', 'board_pages', 'page_members',
              'work_item_cycles', 'work_items', 'work_item_subitems', 'study_decks', 'study_cards',
              'diagrams', 'presentations', 'latex_docs', 'latex_files', 'latex_refs')
    LOOP
        EXECUTE format('ALTER TABLE %I ALTER CONSTRAINT %I DEFERRABLE INITIALLY IMMEDIATE', c.tab, c.conname);
    END LOOP;
END $$;

-- An object nothing uses any more is no longer deleted at once: a restore
-- may bring back a LaTeX file whose row is gone, or a snapshot may still
-- need it. Every key that goes is queued instead (stored_files_gone), and
-- the background job deletes it, wherever it is, once it's been queued a
-- while and nothing points at it (object_in_use); one still in use just
-- leaves the queue, and is queued again when what used it goes.
CREATE OR REPLACE FUNCTION stored_object_gone() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    old_key TEXT := to_jsonb(OLD) ->> TG_ARGV[0];
BEGIN
    IF old_key IS NULL OR (TG_OP = 'UPDATE' AND old_key IS NOT DISTINCT FROM to_jsonb(NEW) ->> TG_ARGV[0]) THEN
        RETURN NULL;
    END IF;
    INSERT INTO stored_files_gone (object_key) VALUES (old_key) ON CONFLICT DO NOTHING;
    RETURN NULL;
END $$;

-- Whether anything that can come back still points at `key`: a LaTeX
-- file, or a snapshot. (Other uploads' keys never come back once their
-- row is gone.)
CREATE FUNCTION object_in_use(key TEXT) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM latex_files WHERE object_key = key)
        OR EXISTS (SELECT 1 FROM board_snapshot_objects WHERE object_key = key)
$$;

-- Snapshots' own objects go with them, and the files a snapshot kept are
-- looked at again when it goes.
CREATE TRIGGER board_snapshots_object_gone AFTER DELETE ON board_snapshots
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('manifest_key');
CREATE TRIGGER board_snapshot_packs_object_gone AFTER DELETE ON board_snapshot_packs
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('key');
CREATE TRIGGER board_snapshot_objects_gone AFTER DELETE ON board_snapshot_objects
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('object_key');
