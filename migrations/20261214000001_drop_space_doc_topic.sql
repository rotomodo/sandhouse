-- Nothing listens for one document's edits any more: apps keeping a
-- board's documents follow `board_docs` (20261213000001).
DROP TRIGGER space_docs_edited ON space_docs;
DROP FUNCTION space_doc_edited();
