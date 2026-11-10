-- Text edited together (`models::collab`) is on Loro now, not yrs. The
-- stored documents can't be read any more, so they go: what holds each
-- text (`board_pages.body`, a LaTeX file's `body`, a work item's
-- description) has it all, and the server makes a new document from it
-- the next time it's opened (`backend::db::docs::open`).
DELETE FROM doc_edits;
DELETE FROM docs;
