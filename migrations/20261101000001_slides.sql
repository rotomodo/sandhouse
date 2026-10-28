-- Slide spaces (models::space::SpaceKind::Slides) and their presentations
-- (models::slides).
--
-- A new enum value can't be used in the transaction that adds it; nothing
-- here does.
ALTER TYPE space_kind ADD VALUE IF NOT EXISTS 'slides' BEFORE 'app';

-- A slide space's presentations. Each is kept whole as JSON
-- (models::slides::SlideDoc: its theme and slides), since it's always read
-- and saved all at once.
--
-- `version` goes up by one on every save. A save says which version it
-- started from; if someone else saved since, it's refused and the browser
-- merges the two (SlideDoc::merge) and tries again, as for diagrams.
CREATE TABLE presentations (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID        NOT NULL,
    space_id   UUID        NOT NULL,
    title      TEXT        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 120),
    doc        JSONB       NOT NULL DEFAULT '{"theme": "paper", "slides": []}',
    version    INTEGER     NOT NULL DEFAULT 0,
    position   INTEGER     NOT NULL DEFAULT 0,
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    updated_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    trashed_at TIMESTAMPTZ,
    trashed_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    -- Checked at commit, as for the other kinds' contents (see
    -- 20261030000001_space_fks_deferred.sql).
    FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED
);

CREATE INDEX presentations_space_id_idx ON presentations (space_id, position);

CREATE TRIGGER presentations_set_updated_at
    BEFORE UPDATE OF title, doc ON presentations
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();
