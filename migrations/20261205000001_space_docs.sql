-- Space documents: what a space holds (decks and quizzes first; pages,
-- diagrams, slides and LaTeX to follow), each a Loro document everyone
-- edits together (`models::space_doc`), saved as a snapshot plus the edits
-- since. See docs/plans/document-store.md.
CREATE TABLE space_docs (
    id         UUID        PRIMARY KEY,
    board_id   UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    space_id   UUID        NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    -- `models::space_doc::Kind::name`: 'deck', 'quiz', ...
    kind       TEXT        NOT NULL CHECK (kind ~ '^[a-z_]{1,32}$'),
    -- The document up to edit `folded`, as a Loro snapshot.
    snapshot   BYTEA       NOT NULL,
    folded     BIGINT      NOT NULL DEFAULT 0,
    -- The last edit's number.
    head       BIGINT      NOT NULL DEFAULT 0,
    -- Taken from the document with every edit, for SQL to read (lists,
    -- search, links); never written any other way.
    title      TEXT        NOT NULL DEFAULT '',
    plain_text TEXT        NOT NULL DEFAULT '',
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    -- Set by edits only (not by a trigger): folding isn't a change.
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    trashed_at TIMESTAMPTZ,
    trashed_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    CHECK (folded <= head)
);

CREATE INDEX space_docs_space_idx ON space_docs (space_id, kind);
CREATE INDEX space_docs_board_idx ON space_docs (board_id, kind);

-- Edits after the snapshot, in order: each as Loro encodes it, with who
-- made it. Folded into the snapshot now and then (`db::space_docs::fold`).
CREATE TABLE space_doc_edits (
    doc_id  UUID        NOT NULL REFERENCES space_docs (id) ON DELETE CASCADE,
    seq     BIGINT      NOT NULL,
    edit    BYTEA       NOT NULL,
    by_user UUID        REFERENCES users (id) ON DELETE SET NULL,
    made_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (doc_id, seq)
);

-- Apps with a document open hear when it has edits to pull
-- (`Topic::SpaceDoc`): every edit moves `head`.
CREATE FUNCTION space_doc_edited() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('space_doc', NEW.id);
    RETURN NULL;
END $$;

CREATE TRIGGER space_docs_edited AFTER UPDATE OF head ON space_docs
    FOR EACH ROW WHEN (OLD.head IS DISTINCT FROM NEW.head)
    EXECUTE FUNCTION space_doc_edited();
