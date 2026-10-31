-- Wikis made before home pages (20261113000001_wiki_home) get one, as new
-- wikis do (backend::actions::spaces::create, whose starting text this
-- repeats): a "Home" page at the top of the wiki, ahead of its other pages.
WITH homes AS (
    INSERT INTO board_pages (board_id, space_id, title, body, created_by, updated_by, position)
    SELECT s.board_id, s.id, 'Home',
           'Welcome to ' || s.title || E'. Say here what it''s for and who it''s for.\n\n'
               || E'## Where to start\n\n'
               || E'Link to the main pages by their titles, like `[[Page title]]`.\n',
           s.created_by, s.created_by,
           (SELECT COALESCE(min(p.position), 0) - 1 FROM board_pages p
            WHERE p.space_id = s.id AND p.parent_id IS NULL)
    FROM spaces s
    WHERE s.kind = 'wiki' AND s.home_page_id IS NULL
    RETURNING id, space_id
)
UPDATE spaces s SET home_page_id = homes.id FROM homes WHERE s.id = homes.space_id;
