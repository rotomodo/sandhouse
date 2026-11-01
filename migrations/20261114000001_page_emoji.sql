-- A page's icon: an emoji shown before its title, in the page tree and
-- wherever else the page is listed, in place of the page icon; NULL for
-- the usual icon. Checked as a space's is (models::space::clean_emoji).
-- Picking one isn't editing the page: it moves neither `version` nor
-- `updated_at` (their triggers are on the title and body), but the side
-- panel hears of it, as it does of a new title.
ALTER TABLE board_pages ADD COLUMN emoji TEXT CHECK (char_length(emoji) BETWEEN 1 AND 16);

DROP TRIGGER board_pages_changed ON board_pages;
CREATE TRIGGER board_pages_changed AFTER UPDATE ON board_pages
    FOR EACH ROW
    WHEN ((OLD.title, OLD.emoji, OLD.parent_id, OLD.position, OLD.trashed_at, OLD.space_id)
          IS DISTINCT FROM (NEW.title, NEW.emoji, NEW.parent_id, NEW.position, NEW.trashed_at, NEW.space_id))
    EXECUTE FUNCTION board_nav_changed();
