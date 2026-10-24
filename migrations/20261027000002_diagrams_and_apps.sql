-- What diagram and app spaces hold (models::diagram, models::app).

-- A diagram space's diagrams. Each is one canvas, kept whole as JSON
-- (models::diagram::DiagramDoc: shapes and the arrows between them), since
-- it's always read and saved all at once.
--
-- `version` goes up by one on every save. A save says which version it
-- started from; if someone else saved since, it's refused and the browser
-- merges the two (DiagramDoc::merge) and tries again, so two people
-- drawing at once don't undo each other.
CREATE TABLE diagrams (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID        NOT NULL,
    space_id   UUID        NOT NULL,
    title      TEXT        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 120),
    doc        JSONB       NOT NULL DEFAULT '{"shapes": [], "edges": []}',
    version    INTEGER     NOT NULL DEFAULT 0,
    position   INTEGER     NOT NULL DEFAULT 0,
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    updated_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    trashed_at TIMESTAMPTZ,
    trashed_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id) ON DELETE CASCADE
);

CREATE INDEX diagrams_space_id_idx ON diagrams (space_id, position);

CREATE TRIGGER diagrams_set_updated_at
    BEFORE UPDATE OF title, doc ON diagrams
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- An app space's app: one HTML file, run in a sandboxed frame with no
-- access to the rest of the site (ui::pages::board::app). No row means
-- nobody's written it yet.
CREATE TABLE space_apps (
    space_id   UUID        PRIMARY KEY,
    board_id   UUID        NOT NULL,
    source     TEXT        NOT NULL CHECK (octet_length(source) <= 524288),
    version    INTEGER     NOT NULL DEFAULT 1,
    updated_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id) ON DELETE CASCADE
);

CREATE TRIGGER space_apps_set_updated_at
    BEFORE UPDATE OF source ON space_apps
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- What an app keeps: JSON values by key, shared by everyone on the board,
-- written through the frame's `sandhouse` object (models::app).
CREATE TABLE space_app_data (
    space_id   UUID        NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    key        TEXT        NOT NULL CHECK (char_length(key) BETWEEN 1 AND 200),
    value      JSONB       NOT NULL CHECK (octet_length(value::text) <= 65536),
    updated_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (space_id, key)
);
