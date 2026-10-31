-- Editing pages together (models::collab, backend::db::page_docs): each
-- page's body as a shared document, kept as a snapshot and the edits made
-- since, in order. `board_pages.body` stays the plain text everything else
-- reads; each edit writes it as it lands.
--
-- A page gets its document the first time someone opens it to edit
-- (made from its body), so there's nothing to fill in here.

CREATE TABLE page_docs (
    page_id  UUID    PRIMARY KEY REFERENCES board_pages(id) ON DELETE CASCADE,
    -- The document up to edit `folded`, as one yrs update.
    snapshot BYTEA   NOT NULL,
    folded   BIGINT  NOT NULL DEFAULT 0,
    -- The last edit's number.
    head     BIGINT  NOT NULL DEFAULT 0,
    -- The page's `version` its body was at when it last matched the
    -- document: a body written some other way (an assistant, a restored
    -- revision, an older app) bumps the version past it, and the
    -- difference is made into edits the next time anyone syncs.
    version  INTEGER NOT NULL DEFAULT 0,
    CHECK (folded <= head)
);

-- The edits since the snapshot, numbered from 1 per page. Kept until
-- they're folded into the snapshot (`fold`), after which an editor that's
-- further behind gets the whole document instead.
CREATE TABLE page_edits (
    page_id    UUID        NOT NULL REFERENCES page_docs(page_id) ON DELETE CASCADE,
    seq        BIGINT      NOT NULL,
    edit       BYTEA       NOT NULL,
    -- Who made it; NULL for the server's own (a whole body made into
    -- edits) or once they've deleted their account.
    by_user    UUID        REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (page_id, seq)
);

-- Editors showing the page pull what's new (models::gateway::Topic::Page):
-- on every edit, and on any other write to the body (which they'll get as
-- edits once it's been made into some).
CREATE FUNCTION page_edited() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('page', NEW.page_id);
    RETURN NULL;
END $$;

CREATE TRIGGER page_edits_added AFTER INSERT ON page_edits
    FOR EACH ROW EXECUTE FUNCTION page_edited();

CREATE FUNCTION page_body_written() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('page', NEW.id);
    RETURN NULL;
END $$;

CREATE TRIGGER board_pages_body_written AFTER UPDATE OF body ON board_pages
    FOR EACH ROW WHEN (OLD.body IS DISTINCT FROM NEW.body)
    EXECUTE FUNCTION page_body_written();
