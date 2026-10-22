-- How a board looks, set on its settings page (models::board::BoardLook):
--   description  a line or two about it, on the overview and its posts
--   color        which of the six tile colors its square uses (--tile-0…5);
--                NULL picks one by its id, as before
--   theme        the accent color inside the board (BoardTheme)
--   background   behind the board's panes: a pattern, a gradient, or the
--                uploaded picture ('image')
--
-- Its picture (shown in place of the initials) and background picture are
-- board_images rows, re-encoded by the server like avatars and post
-- pictures, and replaced in place; updated_at goes in their URL, so a new
-- one is never served from a cache.

ALTER TABLE boards
    ADD COLUMN description TEXT NOT NULL DEFAULT '' CHECK (char_length(description) <= 500),
    ADD COLUMN color SMALLINT CHECK (color BETWEEN 0 AND 5),
    ADD COLUMN theme TEXT NOT NULL DEFAULT 'default'
        CHECK (theme IN ('default', 'forest', 'sunset', 'berry', 'grape', 'ember', 'slate')),
    ADD COLUMN background TEXT NOT NULL DEFAULT 'none'
        CHECK (background IN ('none', 'dots', 'grid', 'dawn', 'dusk', 'meadow', 'image'));

CREATE TABLE board_images (
    board_id     UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    kind         TEXT        NOT NULL CHECK (kind IN ('icon', 'background')),
    content_type TEXT        NOT NULL,
    data         BYTEA       NOT NULL,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (board_id, kind)
);
