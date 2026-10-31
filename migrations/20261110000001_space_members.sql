-- Spaces only some of a board's members see (models::space::Visibility):
-- between private (one member, `private_to`) and the whole board. A space
-- is `members_only` with its members in `space_members`; whoever sets the
-- list is always on it (backend::actions::spaces::set_visibility).
--
-- Members on the list do what their role allows in it, as in a shared
-- space; only a private space's owner is free of their role.
ALTER TABLE spaces
    ADD COLUMN members_only BOOLEAN NOT NULL DEFAULT false,
    -- One of: private, members only, the board's, public.
    ADD CONSTRAINT spaces_members_only CHECK (NOT members_only OR (private_to IS NULL AND NOT is_public));

CREATE TABLE space_members (
    space_id UUID NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    user_id  UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (space_id, user_id)
);
CREATE INDEX space_members_user ON space_members (user_id);

-- Whether `viewer` (a member of the space's board) sees a space: the one
-- rule every query that lists across a board filters with.
CREATE FUNCTION space_visible(space UUID, private_to UUID, members_only BOOLEAN, viewer UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN private_to IS NOT NULL THEN coalesce(private_to = viewer, false)
        WHEN members_only THEN EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = space AND m.user_id = viewer)
        ELSE true
    END
$$;

-- A members-only space's members, in order (NULL for any other space): for
-- what a link from or to it may show (models::item::Audience).
CREATE FUNCTION space_member_ids(space UUID, members_only BOOLEAN) RETURNS UUID[]
LANGUAGE sql STABLE AS $$
    SELECT CASE WHEN members_only
        THEN ARRAY(SELECT m.user_id FROM space_members m WHERE m.space_id = space ORDER BY m.user_id)
    END
$$;

-- Someone leaving the board (or being removed) comes off its spaces' lists.
CREATE FUNCTION leave_space_lists() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM space_members m USING spaces s
    WHERE m.space_id = s.id AND s.board_id = OLD.board_id AND m.user_id = OLD.user_id;
    RETURN NULL;
END $$;

CREATE TRIGGER board_members_leave_spaces AFTER DELETE ON board_members
    FOR EACH ROW EXECUTE FUNCTION leave_space_lists();

-- The side panel shows the spaces you see, so a list changing changes it
-- (20261104000001_change_notices.sql).
CREATE FUNCTION space_members_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('board_nav', (SELECT board_id FROM spaces
                                         WHERE id = CASE WHEN TG_OP = 'DELETE' THEN OLD.space_id ELSE NEW.space_id END));
    RETURN NULL;
END $$;

CREATE TRIGGER space_members_changed AFTER INSERT OR DELETE ON space_members
    FOR EACH ROW EXECUTE FUNCTION space_members_changed();

DROP TRIGGER spaces_changed ON spaces;
CREATE TRIGGER spaces_changed AFTER UPDATE ON spaces
    FOR EACH ROW
    WHEN ((OLD.title, OLD.emoji, OLD.position, OLD.trashed_at, OLD.is_public, OLD.private_to, OLD.members_only, OLD.kind)
          IS DISTINCT FROM (NEW.title, NEW.emoji, NEW.position, NEW.trashed_at, NEW.is_public, NEW.private_to, NEW.members_only, NEW.kind))
    EXECUTE FUNCTION board_nav_changed();
