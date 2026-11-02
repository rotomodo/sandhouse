-- Everything edited together, in one place (backend::db::docs): pages'
-- bodies and LaTeX files had a pair of tables each (page_docs and
-- page_edits, latex_file_docs and latex_file_edits) with the same columns
-- and the same code over them. Now one pair, for those and for work items'
-- descriptions, each document keyed by what holds its text (`owner`, that
-- row's id). The owner's own text column (board_pages.body,
-- latex_files.body, work_items.description) stays what everything else
-- reads, written as each edit lands; its `version` says when it was
-- written some other way, to be made into an edit.

CREATE TYPE doc_kind AS ENUM ('page', 'latex_file', 'work_item');

CREATE TABLE docs (
    -- The row holding the text: a page, a LaTeX file, a work item.
    owner    UUID     PRIMARY KEY,
    kind     doc_kind NOT NULL,
    -- What the owner is found within, with it: a page's or work item's
    -- board, a LaTeX file's document.
    scope    UUID     NOT NULL,
    -- The document up to edit `folded`, as one yrs update.
    snapshot BYTEA    NOT NULL,
    folded   BIGINT   NOT NULL DEFAULT 0,
    -- The last edit's number.
    head     BIGINT   NOT NULL DEFAULT 0,
    -- The owner's `version` its text was at when it last matched the
    -- document.
    version  INTEGER  NOT NULL DEFAULT 0,
    CHECK (folded <= head)
);

-- The edits since the snapshot, numbered from 1 per document; kept until
-- they're folded into it.
CREATE TABLE doc_edits (
    owner      UUID        NOT NULL REFERENCES docs (owner) ON DELETE CASCADE,
    seq        BIGINT      NOT NULL,
    edit       BYTEA       NOT NULL,
    -- Who made it; NULL for the server's own (text written some other way,
    -- made into an edit) or once they've deleted their account.
    by_user    UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (owner, seq)
);

-- What's there already moves over as it is, so editors with a page or file
-- open carry on from the same edit numbers.
INSERT INTO docs (owner, kind, scope, snapshot, folded, head, version)
SELECT d.page_id, 'page', p.board_id, d.snapshot, d.folded, d.head, d.version
FROM page_docs d JOIN board_pages p ON p.id = d.page_id;
INSERT INTO doc_edits (owner, seq, edit, by_user, created_at)
SELECT page_id, seq, edit, by_user, created_at FROM page_edits;

INSERT INTO docs (owner, kind, scope, snapshot, folded, head, version)
SELECT d.file_id, 'latex_file', f.doc_id, d.snapshot, d.folded, d.head, d.version
FROM latex_file_docs d JOIN latex_files f ON f.id = d.file_id;
INSERT INTO doc_edits (owner, seq, edit, by_user, created_at)
SELECT file_id, seq, edit, by_user, created_at FROM latex_file_edits;

-- A page's editors heard of new edits from page_edits too; its body being
-- written (board_pages_body_written) already tells them, as each edit
-- writes it, and is all LaTeX files ever had.
DROP TABLE page_edits;
DROP TABLE page_docs;
DROP FUNCTION page_edited();
DROP TABLE latex_file_edits;
DROP TABLE latex_file_docs;

-- An owner going takes its document with it.
CREATE FUNCTION forget_doc() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM docs WHERE owner = OLD.id;
    RETURN NULL;
END $$;

CREATE TRIGGER board_pages_forget_doc AFTER DELETE ON board_pages
    FOR EACH ROW EXECUTE FUNCTION forget_doc();
CREATE TRIGGER latex_files_forget_doc AFTER DELETE ON latex_files
    FOR EACH ROW EXECUTE FUNCTION forget_doc();
CREATE TRIGGER work_items_forget_doc AFTER DELETE ON work_items
    FOR EACH ROW EXECUTE FUNCTION forget_doc();

-- Work items' descriptions, edited together: a `version` that goes up each
-- time the description's written, as pages' and LaTeX files' do.
ALTER TABLE work_items ADD COLUMN version INTEGER NOT NULL DEFAULT 0;

CREATE FUNCTION work_item_bump() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.description IS DISTINCT FROM OLD.description THEN
        NEW.version := OLD.version + 1;
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER work_items_bump BEFORE UPDATE OF description ON work_items
    FOR EACH ROW EXECUTE FUNCTION work_item_bump();

-- An item's own page hears about any change to it
-- (models::gateway::Topic::WorkItem): its description's edits, and anyone
-- changing its other fields.
CREATE FUNCTION work_item_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('work_item', NEW.id);
    RETURN NULL;
END $$;

CREATE TRIGGER work_items_heard AFTER UPDATE ON work_items
    FOR EACH ROW EXECUTE FUNCTION work_item_changed();
