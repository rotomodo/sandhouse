-- Diagrams drawn together live: a save tells everyone with the diagram open
-- at once ('diagram' topic), instead of their editors asking every few
-- seconds; and each person's pointer is shown to the others, kept here
-- while they move it ('diagram_cursors' topic, apart so pointers moving
-- don't make editors fetch the drawing again).
--
-- And a diagram's shapes can link to pages and the rest (`item:` links),
-- which item_links keeps like a page's, for backlinks and for warning
-- before a space is hidden.

CREATE FUNCTION diagram_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('diagram', NEW.id);
    RETURN NULL;
END $$;

CREATE TRIGGER diagrams_changed
    AFTER UPDATE ON diagrams
    FOR EACH ROW
    WHEN (OLD.version IS DISTINCT FROM NEW.version)
    EXECUTE FUNCTION diagram_changed();

-- Where someone's pointer is on a diagram, in canvas units. One row per
-- person and diagram, kept: it's only read while recent
-- (models::diagram::CURSOR_SECS).
CREATE TABLE diagram_cursors (
    diagram_id UUID             NOT NULL REFERENCES diagrams (id) ON DELETE CASCADE,
    user_id    UUID             NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    x          DOUBLE PRECISION NOT NULL,
    y          DOUBLE PRECISION NOT NULL,
    at         TIMESTAMPTZ      NOT NULL DEFAULT now(),
    PRIMARY KEY (diagram_id, user_id)
);

CREATE INDEX diagram_cursors_user ON diagram_cursors (user_id);

CREATE FUNCTION diagram_cursor_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('diagram_cursors', CASE TG_OP WHEN 'DELETE' THEN OLD.diagram_id ELSE NEW.diagram_id END);
    RETURN NULL;
END $$;

CREATE TRIGGER diagram_cursors_changed AFTER INSERT OR UPDATE OR DELETE ON diagram_cursors
    FOR EACH ROW EXECUTE FUNCTION diagram_cursor_changed();

-- A diagram's links: its shapes' `link`s that are `item:` ones, as the
-- Markdown links relink_item reads (models::diagram::DiagramDoc::link_text).
CREATE FUNCTION relink_diagram() RETURNS trigger AS $$
BEGIN
    PERFORM relink_item('diagram', NEW.id, COALESCE((
        SELECT string_agg('[](' || (shape ->> 'link') || ')', E'\n')
        FROM jsonb_array_elements(COALESCE(NEW.doc -> 'shapes', '[]'::jsonb)) AS shape
        WHERE shape ->> 'link' LIKE 'item:%'
    ), ''));
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER diagrams_relink
    AFTER INSERT OR UPDATE OF doc ON diagrams
    FOR EACH ROW EXECUTE FUNCTION relink_diagram();
