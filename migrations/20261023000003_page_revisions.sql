-- Page history: what a page said after each stretch of editing, and who
-- wrote it. Pages save themselves as people type, so one person's saves
-- within a few minutes of each other update one revision rather than
-- adding one per keystroke pause (db::pages::save). The newest revision is
-- the page as it is now. Restoring an old one saves its text as a new
-- revision, so nothing is lost.

CREATE TABLE page_revisions (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    page_id    UUID        NOT NULL REFERENCES board_pages (id) ON DELETE CASCADE,
    title      TEXT        NOT NULL,
    body       TEXT        NOT NULL,
    edited_by  UUID        REFERENCES users (id) ON DELETE SET NULL,
    -- When this stretch of editing started, and its last save.
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX page_revisions_page_id_idx ON page_revisions (page_id, created_at DESC);

-- History starts with what pages say now.
INSERT INTO page_revisions (page_id, title, body, edited_by, created_at, updated_at)
SELECT id, title, body, updated_by, updated_at, updated_at FROM board_pages
WHERE title <> '' OR body <> '';
