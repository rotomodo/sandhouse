-- What LaTeX spaces hold (models::latex, backend::db::latex): documents,
-- each a small project of files compiled together by the LaTeX service
-- (crates/latex), and a library of references the space's documents cite.

-- A document: a paper, a thesis, a report. `main_file` is the file that's
-- compiled (the others are \input, \include'd, cited or shown from it).
CREATE TABLE latex_docs (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID        NOT NULL,
    space_id   UUID        NOT NULL,
    title      TEXT        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 120),
    main_file  TEXT        NOT NULL DEFAULT 'main.tex',
    position   INTEGER     NOT NULL DEFAULT 0,
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    updated_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    trashed_at TIMESTAMPTZ,
    trashed_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id) ON DELETE CASCADE
);

CREATE INDEX latex_docs_space_id_idx ON latex_docs (space_id, position);

CREATE TRIGGER latex_docs_set_updated_at
    BEFORE UPDATE OF title, main_file ON latex_docs
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- A document's files, by path (`chapters/intro.tex`; folders are only in
-- the paths). Source files (.tex, .bib, .cls…) are text, edited together
-- (latex_file_docs below); figures and fonts are bytes, uploaded.
-- `version` goes up on every write of `body`, so a body written other than
-- through the shared document (an assistant, an upload over it) is made
-- into edits the next time someone opens it.
CREATE TABLE latex_files (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    doc_id     UUID        NOT NULL REFERENCES latex_docs (id) ON DELETE CASCADE,
    path       TEXT        NOT NULL CHECK (char_length(path) BETWEEN 1 AND 255),
    body       TEXT        CHECK (octet_length(body) <= 2097152),
    data       BYTEA       CHECK (octet_length(data) <= 20971520),
    version    INTEGER     NOT NULL DEFAULT 0,
    updated_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (doc_id, path),
    CHECK ((body IS NULL) <> (data IS NULL))
);

CREATE FUNCTION latex_file_bump() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.body IS DISTINCT FROM OLD.body OR NEW.data IS DISTINCT FROM OLD.data THEN
        NEW.version := OLD.version + 1;
        NEW.updated_at := now();
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER latex_files_bump BEFORE UPDATE ON latex_files
    FOR EACH ROW EXECUTE FUNCTION latex_file_bump();

-- Each text file as a shared document, like pages' (page_docs, page_edits;
-- see 20261109000001_page_docs.sql): a snapshot and the edits since.
CREATE TABLE latex_file_docs (
    file_id  UUID    PRIMARY KEY REFERENCES latex_files (id) ON DELETE CASCADE,
    snapshot BYTEA   NOT NULL,
    folded   BIGINT  NOT NULL DEFAULT 0,
    head     BIGINT  NOT NULL DEFAULT 0,
    -- The file's `version` its body was at when it last matched.
    version  INTEGER NOT NULL DEFAULT 0,
    CHECK (folded <= head)
);

CREATE TABLE latex_file_edits (
    file_id    UUID        NOT NULL REFERENCES latex_file_docs (file_id) ON DELETE CASCADE,
    seq        BIGINT      NOT NULL,
    edit       BYTEA       NOT NULL,
    by_user    UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (file_id, seq)
);

-- The last compile of each document: its PDF, if it made one, and what
-- the service said (models::latex::CompileResult without the PDF).
CREATE TABLE latex_builds (
    doc_id   UUID        PRIMARY KEY REFERENCES latex_docs (id) ON DELETE CASCADE,
    pdf      BYTEA,
    result   JSONB       NOT NULL,
    built_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    built_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A LaTeX space's library of references: one BibTeX entry each, by its
-- citation key, with what's shown about it pulled out. Every document in
-- the space can \cite them; the .bib is made at compile time.
CREATE TABLE latex_refs (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID        NOT NULL,
    space_id   UUID        NOT NULL,
    key        TEXT        NOT NULL CHECK (char_length(key) BETWEEN 1 AND 100),
    entry      TEXT        NOT NULL CHECK (octet_length(entry) <= 65536),
    title      TEXT        NOT NULL DEFAULT '',
    authors    TEXT        NOT NULL DEFAULT '',
    year       TEXT        NOT NULL DEFAULT '',
    doi        TEXT,
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (space_id, key),
    FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id) ON DELETE CASCADE
);

-- Editors and the document's page hear about its changes
-- (models::gateway::Topic::Latex): a file added, renamed, removed or
-- edited, a compile done.
CREATE FUNCTION latex_doc_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM notify_changed('latex', OLD.doc_id);
    ELSE
        PERFORM notify_changed('latex', NEW.doc_id);
    END IF;
    RETURN NULL;
END $$;

-- A file's row changes on every edit (its body), so this covers edits too.
CREATE TRIGGER latex_files_changed AFTER INSERT OR UPDATE OR DELETE ON latex_files
    FOR EACH ROW EXECUTE FUNCTION latex_doc_changed();
CREATE TRIGGER latex_builds_changed AFTER INSERT OR UPDATE ON latex_builds
    FOR EACH ROW EXECUTE FUNCTION latex_doc_changed();

CREATE FUNCTION latex_doc_renamed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('latex', NEW.id);
    PERFORM notify_changed('space', NEW.space_id);
    RETURN NULL;
END $$;

CREATE TRIGGER latex_docs_changed AFTER INSERT OR UPDATE ON latex_docs
    FOR EACH ROW EXECUTE FUNCTION latex_doc_renamed();

-- LaTeX documents can be linked to and embedded from pages, like diagrams
-- (20261107000001_item_links.sql): one more kind in `items`, and in what
-- `relink_item` reads.
CREATE OR REPLACE VIEW items AS
    SELECT 'page' AS kind, id, board_id, space_id, title, NULL::integer AS number, trashed_at, updated_at
    FROM board_pages
    UNION ALL
    SELECT 'work-item', id, board_id, space_id, title, number, trashed_at, updated_at FROM work_items
    UNION ALL
    SELECT 'diagram', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM diagrams
    UNION ALL
    SELECT 'slides', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM presentations
    UNION ALL
    SELECT 'deck', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM study_decks
    UNION ALL
    SELECT 'latex', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM latex_docs;

CREATE OR REPLACE FUNCTION relink_item(kind TEXT, id UUID, text TEXT) RETURNS void AS $$
BEGIN
    DELETE FROM item_links WHERE source_id = id;
    INSERT INTO item_links (source_kind, source_id, target_kind, target_id, embed)
    SELECT DISTINCT kind, id, m[2], m[3]::uuid, m[1] = '!'
    FROM regexp_matches(
        text,
        '(!?)\[[^]]*\]\(item:(page|work-item|diagram|slides|deck|latex)/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\)',
        'g'
    ) AS m
    ON CONFLICT DO NOTHING;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER latex_docs_forget_links AFTER DELETE ON latex_docs
    FOR EACH ROW EXECUTE FUNCTION forget_item_links();
