-- What's inside a board, for its members only: channels to talk in (text,
-- Discord style, and voice rooms that for now only show who's in), work
-- items to track (Plane style: a state, a priority, someone on it) and
-- pages of Markdown notes that nest like a wiki.

CREATE TYPE channel_kind AS ENUM ('text', 'voice');

CREATE TABLE board_channels (
    id         UUID         PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID         NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    kind       channel_kind NOT NULL,
    name       TEXT         NOT NULL CHECK (char_length(name) BETWEEN 1 AND 60),
    created_at TIMESTAMPTZ  NOT NULL DEFAULT now()
);

CREATE INDEX board_channels_board_id_idx ON board_channels (board_id, created_at);

CREATE TABLE channel_messages (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    channel_id UUID        NOT NULL REFERENCES board_channels (id) ON DELETE CASCADE,
    author_id  UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    body       TEXT        NOT NULL CHECK (char_length(body) BETWEEN 1 AND 4000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX channel_messages_channel_id_idx ON channel_messages (channel_id, created_at DESC);

-- Who's in a voice channel: one at a time per person, as in Discord. The
-- browser checks in every few seconds while it's in one; a row not seen
-- for a while is a tab that went away without leaving, and doesn't count
-- (see db::channels).
CREATE TABLE voice_presence (
    user_id    UUID        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    channel_id UUID        NOT NULL REFERENCES board_channels (id) ON DELETE CASCADE,
    muted      BOOLEAN     NOT NULL DEFAULT false,
    joined_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    seen_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX voice_presence_channel_id_idx ON voice_presence (channel_id);

-- Every board starts with one of each; new boards get them in
-- db::boards::create.
INSERT INTO board_channels (board_id, kind, name, created_at)
SELECT id, 'text', 'general', created_at FROM boards;
INSERT INTO board_channels (board_id, kind, name, created_at)
SELECT id, 'voice', 'Lounge', created_at FROM boards;

-- Plane's default states, one per state group, and its priorities.
CREATE TYPE work_item_state AS ENUM ('backlog', 'todo', 'in_progress', 'done', 'cancelled');
CREATE TYPE work_item_priority AS ENUM ('urgent', 'high', 'medium', 'low', 'none');

-- The last work item number handed out on the board, so items read as #1,
-- #2, … and numbers are never reused.
ALTER TABLE boards ADD COLUMN work_item_seq INTEGER NOT NULL DEFAULT 0;

CREATE TABLE work_items (
    id          UUID               PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id    UUID               NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    number      INTEGER            NOT NULL,
    title       TEXT               NOT NULL CHECK (char_length(title) BETWEEN 1 AND 255),
    -- Markdown.
    description TEXT               NOT NULL DEFAULT '' CHECK (char_length(description) <= 20000),
    state       work_item_state    NOT NULL DEFAULT 'backlog',
    priority    work_item_priority NOT NULL DEFAULT 'none',
    -- A member of the board, checked when it's set.
    assignee_id UUID               REFERENCES users (id) ON DELETE SET NULL,
    due_on      DATE,
    created_by  UUID               REFERENCES users (id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ        NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ        NOT NULL DEFAULT now(),
    UNIQUE (board_id, number)
);

CREATE TRIGGER work_items_set_updated_at
    BEFORE UPDATE ON work_items
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- Wiki pages: Markdown, nested under a parent page on the same board (or
-- at the top). Deleting a page deletes the pages under it.
CREATE TABLE board_pages (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    parent_id  UUID        REFERENCES board_pages (id) ON DELETE CASCADE,
    title      TEXT        NOT NULL DEFAULT '' CHECK (char_length(title) <= 200),
    body       TEXT        NOT NULL DEFAULT '' CHECK (char_length(body) <= 100000),
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    updated_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX board_pages_board_id_idx ON board_pages (board_id, created_at);
CREATE INDEX board_pages_parent_id_idx ON board_pages (parent_id) WHERE parent_id IS NOT NULL;

CREATE TRIGGER board_pages_set_updated_at
    BEFORE UPDATE ON board_pages
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();
