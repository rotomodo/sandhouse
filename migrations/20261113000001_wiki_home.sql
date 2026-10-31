-- A wiki's home page: where it opens, for an overview and the way to its
-- other pages. One of its own pages (backend::db::spaces::set_home checks
-- that); with none, or once it's deleted for good, a wiki opens on its
-- first page in reading order (models::wiki::home).
ALTER TABLE spaces ADD COLUMN home_page_id UUID REFERENCES board_pages (id) ON DELETE SET NULL;
