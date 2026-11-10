-- Diagrams and presentations as space documents (`models::diagram::DIAGRAM`,
-- `models::slides::PRESENTATION`; docs/plans/document-store.md), as
-- decks became in 20261206000001_study_documents.sql. Rust moves the old
-- rows over (`ant-worker migrate`, `backend::migrate`); the old tables
-- stay, unread, until a later migration drops them.

-- What links and embeds can point at, from documents now.
CREATE OR REPLACE VIEW items AS
    SELECT 'page' AS kind, id, board_id, space_id, title, NULL::integer AS number, trashed_at, updated_at
    FROM board_pages
    UNION ALL
    SELECT 'work-item', id, board_id, space_id, title, number, trashed_at, updated_at FROM work_items
    UNION ALL
    SELECT kind, id, board_id, space_id, title, NULL, trashed_at, updated_at FROM space_docs
    WHERE kind IN ('deck', 'diagram', 'slides')
    UNION ALL
    SELECT 'latex', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM latex_docs;

-- A document's links are those in its text: a deck's cards, a diagram's
-- shapes' (its kind puts them in as Markdown), a presentation's slides.
CREATE OR REPLACE FUNCTION relink_space_doc() RETURNS trigger AS $$
BEGIN
    IF NEW.kind IN ('deck', 'diagram', 'slides') THEN
        PERFORM relink_item(NEW.kind, NEW.id, NEW.plain_text);
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

-- Pointers on a diagram, now a document. They're only shown while recent,
-- so those there now can go.
DELETE FROM diagram_cursors;
ALTER TABLE diagram_cursors DROP CONSTRAINT diagram_cursors_diagram_id_fkey;
ALTER TABLE diagram_cursors
    ADD CONSTRAINT diagram_cursors_diagram_id_fkey
    FOREIGN KEY (diagram_id) REFERENCES space_docs (id) ON DELETE CASCADE;
