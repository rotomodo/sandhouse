-- The pages' trash: a page moved there leaves the page tree, along with the
-- pages under it, and can be put back or deleted for good. Everything moved
-- at once shares one trashed_at, which is how putting it back finds what
-- came with it (see db::pages::trash and restore).
--
-- IF NOT EXISTS so it can be applied by hand on a dev database before the
-- app's own run records it.
ALTER TABLE board_pages
    ADD COLUMN IF NOT EXISTS trashed_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS trashed_by UUID REFERENCES users (id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS board_pages_trashed_idx ON board_pages (board_id, trashed_at) WHERE trashed_at IS NOT NULL;

-- Moving a page to the trash and back isn't editing it: only a new title or
-- body moves its "edited" time.
DROP TRIGGER IF EXISTS board_pages_set_updated_at ON board_pages;
CREATE TRIGGER board_pages_set_updated_at
    BEFORE UPDATE OF title, body ON board_pages
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();
