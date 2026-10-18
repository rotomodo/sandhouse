-- Project spaces: what a board holds besides its channels, each added by
-- hand from the board's overview with a title and maybe an emoji
-- (models::space). A board starts with none:
--   pages  Markdown notes that nest (board_pages)
--   todo   work items, as a list or a kanban (work_items)
--   wiki   pages read like a docs site, which can be made public
--          (board_pages)
--   study  flash card decks (study_decks, next migration) and notes
--          (board_pages)
--
-- Boards that already had pages or work items get a space for each, so
-- nothing goes missing.

CREATE TYPE space_kind AS ENUM ('pages', 'todo', 'wiki', 'study');

CREATE TABLE spaces (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    kind       space_kind  NOT NULL,
    title      TEXT        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 80),
    -- Shown in place of the kind's icon; models::space::clean_emoji.
    emoji      TEXT        CHECK (char_length(emoji) BETWEEN 1 AND 16),
    -- Readable by anyone with the link, signed in or not. Wikis only.
    is_public  BOOLEAN     NOT NULL DEFAULT false CHECK (NOT is_public OR kind = 'wiki'),
    -- The order down the side panel and across the overview.
    position   INTEGER     NOT NULL DEFAULT 0,
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- In the trash, with everything in it; see db::spaces.
    trashed_at TIMESTAMPTZ,
    trashed_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    -- For the foreign keys below, which keep a space's contents on its
    -- board.
    UNIQUE (id, board_id)
);

CREATE INDEX spaces_board_id_idx ON spaces (board_id, position);

CREATE TRIGGER spaces_set_updated_at
    BEFORE UPDATE OF title, emoji, is_public ON spaces
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- Work items first, as the side panel had them.
INSERT INTO spaces (board_id, kind, title, position, created_at)
SELECT b.id, 'todo', 'Todo', 0, b.created_at FROM boards b
WHERE EXISTS (SELECT 1 FROM work_items w WHERE w.board_id = b.id);
INSERT INTO spaces (board_id, kind, title, position, created_at)
SELECT b.id, 'pages', 'Pages', 1, b.created_at FROM boards b
WHERE EXISTS (SELECT 1 FROM board_pages p WHERE p.board_id = b.id);

ALTER TABLE work_items ADD COLUMN space_id UUID;
UPDATE work_items w SET space_id = s.id FROM spaces s WHERE s.board_id = w.board_id AND s.kind = 'todo';
ALTER TABLE work_items
    ALTER COLUMN space_id SET NOT NULL,
    ADD FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id) ON DELETE CASCADE;
CREATE INDEX work_items_space_id_idx ON work_items (space_id, state, position);

ALTER TABLE board_pages ADD COLUMN space_id UUID;
UPDATE board_pages p SET space_id = s.id FROM spaces s WHERE s.board_id = p.board_id AND s.kind = 'pages';
ALTER TABLE board_pages
    ALTER COLUMN space_id SET NOT NULL,
    ADD FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id) ON DELETE CASCADE;
CREATE INDEX board_pages_space_id_idx ON board_pages (space_id, position);
