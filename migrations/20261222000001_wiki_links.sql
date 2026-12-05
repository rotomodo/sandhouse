-- The wiki titles each document links to (`[[Title]]`, as
-- `models::wiki::title_key`s; `Kind::wiki_links`), kept with the rest of
-- what SQL reads from a document, so a page's "Linked from" is an index
-- lookup instead of reading the text of every page in its wiki.
--
-- NULL until worked out: every write fills it from now on
-- (`db::space_docs`), and data migration 20261222000001
-- (`backend::migrate::wiki_links`) fills in the pages already there.
ALTER TABLE space_docs ADD COLUMN wiki_links TEXT[];

CREATE INDEX space_docs_wiki_links_idx ON space_docs USING GIN (wiki_links);
