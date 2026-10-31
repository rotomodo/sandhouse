-- Links between things on boards (models::item): pages, work items,
-- diagrams, presentations and decks, linked from Markdown as
-- `[](item:<kind>/<id>)`.
--
-- `items` is everything a link can point at, one row each, with its board,
-- space and title. A view rather than a table, so it can't drift from the
-- tables it reads. Who may see an item comes from its space (`is_public`,
-- `private_to`); join `spaces` for that.

CREATE VIEW items AS
    SELECT 'page' AS kind, id, board_id, space_id, title, NULL::integer AS number, trashed_at, updated_at
    FROM board_pages
    UNION ALL
    SELECT 'work-item', id, board_id, space_id, title, number, trashed_at, updated_at FROM work_items
    UNION ALL
    SELECT 'diagram', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM diagrams
    UNION ALL
    SELECT 'slides', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM presentations
    UNION ALL
    SELECT 'deck', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM study_decks;

-- What each text links to, for backlinks and for saying what a change of
-- visibility would hide. Kept by the triggers below on every write to a
-- page's body or a work item's description, however it's made. The
-- pattern is the form `ItemRef::markdown` writes (lowercase ids, a label
-- without brackets); one typed inside a code block counts too, which only
-- makes a backlink too many.
CREATE TABLE item_links (
    source_kind TEXT    NOT NULL,
    source_id   UUID    NOT NULL,
    target_kind TEXT    NOT NULL,
    target_id   UUID    NOT NULL,
    -- `![…](item:…)`: shown in place rather than linked.
    embed       BOOLEAN NOT NULL,
    PRIMARY KEY (source_id, target_id, embed)
);

CREATE INDEX item_links_target_id_idx ON item_links (target_id);

CREATE FUNCTION relink_item(kind TEXT, id UUID, text TEXT) RETURNS void AS $$
BEGIN
    DELETE FROM item_links WHERE source_id = id;
    INSERT INTO item_links (source_kind, source_id, target_kind, target_id, embed)
    SELECT DISTINCT kind, id, m[2], m[3]::uuid, m[1] = '!'
    FROM regexp_matches(
        text,
        '(!?)\[[^]]*\]\(item:(page|work-item|diagram|slides|deck)/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\)',
        'g'
    ) AS m
    ON CONFLICT DO NOTHING;
END;
$$ LANGUAGE plpgsql;

CREATE FUNCTION relink_page() RETURNS trigger AS $$
BEGIN
    PERFORM relink_item('page', NEW.id, NEW.body);
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER board_pages_relink
    AFTER INSERT OR UPDATE OF body ON board_pages
    FOR EACH ROW EXECUTE FUNCTION relink_page();

CREATE FUNCTION relink_work_item() RETURNS trigger AS $$
BEGIN
    PERFORM relink_item('work-item', NEW.id, NEW.description);
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER work_items_relink
    AFTER INSERT OR UPDATE OF description ON work_items
    FOR EACH ROW EXECUTE FUNCTION relink_work_item();

-- Something deleted for good takes its links along, both ways. (Its links
-- from texts that still mention it stay in those texts, and show as no
-- longer there.)
CREATE FUNCTION forget_item_links() RETURNS trigger AS $$
BEGIN
    DELETE FROM item_links WHERE source_id = OLD.id OR target_id = OLD.id;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER board_pages_forget_links AFTER DELETE ON board_pages
    FOR EACH ROW EXECUTE FUNCTION forget_item_links();
CREATE TRIGGER work_items_forget_links AFTER DELETE ON work_items
    FOR EACH ROW EXECUTE FUNCTION forget_item_links();
CREATE TRIGGER diagrams_forget_links AFTER DELETE ON diagrams
    FOR EACH ROW EXECUTE FUNCTION forget_item_links();
CREATE TRIGGER presentations_forget_links AFTER DELETE ON presentations
    FOR EACH ROW EXECUTE FUNCTION forget_item_links();
CREATE TRIGGER study_decks_forget_links AFTER DELETE ON study_decks
    FOR EACH ROW EXECUTE FUNCTION forget_item_links();
