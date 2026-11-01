-- Who sees a page, when it's fewer than see its space: a page (and every
-- page under it) can be limited to the board's members (in a public wiki:
-- kept off the public site), to chosen people, or to whoever limited it.
-- NULL is no limit of its own: it's seen as the page above it is, or the
-- space. Limits only ever narrow: a page is seen by those who see its
-- space and every page above it (page_visible), so one limited wider than
-- the page above it is as narrow as that page. backend::actions::pages::
-- set_visibility only offers levels below what's above it; the space's
-- own levels are spaces.private_to / members_only (20261110000001).
CREATE TYPE page_limit AS ENUM ('private', 'members', 'board');

ALTER TABLE board_pages
    ADD COLUMN limit_level page_limit,
    -- A page limited to whoever limited it: them. Deleting the account
    -- deletes it, as their private spaces are, rather than showing it.
    ADD COLUMN private_to  UUID REFERENCES users (id) ON DELETE CASCADE,
    ADD CONSTRAINT board_pages_private_to_check
        CHECK ((limit_level IS NOT DISTINCT FROM 'private') = (private_to IS NOT NULL));

-- A page limited to chosen people: them. Whoever chose them is always on
-- it; only the board's members go on it, and leaving the board takes you
-- off (as space_members).
CREATE TABLE page_members (
    page_id UUID NOT NULL REFERENCES board_pages (id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (page_id, user_id)
);

CREATE INDEX page_members_user_id_idx ON page_members (user_id);

CREATE FUNCTION leave_page_lists() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM page_members m USING board_pages p
    WHERE m.page_id = p.id AND p.board_id = OLD.board_id AND m.user_id = OLD.user_id;
    RETURN NULL;
END $$;

CREATE TRIGGER board_members_leave_pages AFTER DELETE ON board_members
    FOR EACH ROW EXECUTE FUNCTION leave_page_lists();

-- The page and those above it with a limit of their own, nearest first.
-- Bounded, in case of a cycle.
CREATE FUNCTION page_limits(page UUID) RETURNS TABLE (id UUID, limit_level page_limit, private_to UUID)
LANGUAGE sql STABLE AS $$
    WITH RECURSIVE up (id, parent_id, limit_level, private_to, depth) AS (
        SELECT p.id, p.parent_id, p.limit_level, p.private_to, 0 FROM board_pages p WHERE p.id = page
        UNION ALL
        SELECT p.id, p.parent_id, p.limit_level, p.private_to, up.depth + 1
        FROM board_pages p JOIN up ON p.id = up.parent_id
        WHERE up.depth < 64
    )
    SELECT up.id, up.limit_level, up.private_to FROM up WHERE up.limit_level IS NOT NULL ORDER BY up.depth
$$;

-- Whether `viewer`, who sees the page's space, sees the page: on the list
-- of every page above it (or it) limited to chosen people, and the one
-- each one limited to its own is limited to. Being on the board is the
-- space's check (space_visible), not this.
CREATE FUNCTION page_visible(page UUID, viewer UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT NOT EXISTS (
        SELECT 1 FROM page_limits(page) l
        WHERE (l.limit_level = 'private' AND l.private_to IS DISTINCT FROM viewer)
           OR (l.limit_level = 'members'
               AND NOT EXISTS (SELECT 1 FROM page_members m WHERE m.page_id = l.id AND m.user_id = viewer))
    )
$$;

-- Whether the page, or one above it, has a limit: if so, it's never on
-- a public wiki, whatever the limit.
CREATE FUNCTION page_limited(page UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM page_limits(page))
$$;

-- The one member the page is limited to, if it or one above it is limited
-- to its own; the nil id (nobody) if two above it are, to different people.
-- For what links to and from it may show (models::item::Audience).
CREATE FUNCTION page_owner(page UUID) RETURNS UUID
LANGUAGE sql STABLE AS $$
    SELECT CASE count(DISTINCT l.private_to)
        WHEN 0 THEN NULL
        WHEN 1 THEN min(l.private_to::text)::uuid
        ELSE '00000000-0000-0000-0000-000000000000'::uuid
    END
    FROM page_limits(page) l WHERE l.limit_level = 'private'
$$;

-- Who's on every list the page is limited to (it, and those above it),
-- in order; NULL if none is limited to chosen people.
CREATE FUNCTION page_member_ids(page UUID) RETURNS UUID[]
LANGUAGE sql STABLE AS $$
    WITH lists AS (SELECT l.id FROM page_limits(page) l WHERE l.limit_level = 'members')
    SELECT CASE WHEN NOT EXISTS (SELECT 1 FROM lists) THEN NULL ELSE ARRAY(
        SELECT m.user_id FROM page_members m JOIN lists ON lists.id = m.page_id
        GROUP BY m.user_id
        HAVING count(*) = (SELECT count(*) FROM lists)
        ORDER BY m.user_id
    ) END
$$;

-- The side panel hears of a page's new limit, as of a new title; and of
-- a new list, which can hide or show pages.
DROP TRIGGER board_pages_changed ON board_pages;
CREATE TRIGGER board_pages_changed AFTER UPDATE ON board_pages
    FOR EACH ROW
    WHEN ((OLD.title, OLD.emoji, OLD.is_template, OLD.parent_id, OLD.position, OLD.trashed_at, OLD.space_id,
           OLD.limit_level, OLD.private_to)
          IS DISTINCT FROM (NEW.title, NEW.emoji, NEW.is_template, NEW.parent_id, NEW.position, NEW.trashed_at, NEW.space_id,
                            NEW.limit_level, NEW.private_to))
    EXECUTE FUNCTION board_nav_changed();

CREATE FUNCTION page_members_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('board_nav', (SELECT board_id FROM board_pages
                                         WHERE id = CASE WHEN TG_OP = 'DELETE' THEN OLD.page_id ELSE NEW.page_id END));
    RETURN NULL;
END $$;

CREATE TRIGGER page_members_changed AFTER INSERT OR DELETE ON page_members
    FOR EACH ROW EXECUTE FUNCTION page_members_changed();
