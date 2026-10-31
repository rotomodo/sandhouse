-- Page versions, so a save can't overwrite someone else's: `version` goes
-- up by one whenever a page's title or body changes, whichever way it
-- changed (a save, a rename, a restored revision, an assistant's edit).
-- The editor saves over the version it started from
-- (db::pages::save_over); if someone saved in between, it's refused with
-- theirs, and the editor merges the two and tries again.

ALTER TABLE board_pages ADD COLUMN version INTEGER NOT NULL DEFAULT 0;

CREATE FUNCTION bump_page_version() RETURNS trigger AS $$
BEGIN
    NEW.version := OLD.version + 1;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER board_pages_bump_version
    BEFORE UPDATE OF title, body ON board_pages
    FOR EACH ROW
    WHEN (OLD.title IS DISTINCT FROM NEW.title OR OLD.body IS DISTINCT FROM NEW.body)
    EXECUTE FUNCTION bump_page_version();
