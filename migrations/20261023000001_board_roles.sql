-- What each member of a board may do (models::board::Role):
--   viewer        read everything, chat, study
--   collaborator  and add and edit anything (pages, work items, spaces…)
--   editor        and move things to the trash, put them back, delete them
--   admin         and let people in, change members' roles, manage
--                 channels, publish wikis
--   owner         and make admins; the board's owner_id, and only them
--
-- People who join get the board's default role, which the owner or an
-- admin picks: collaborator unless changed.

CREATE TYPE board_role AS ENUM ('viewer', 'collaborator', 'editor', 'admin', 'owner');

-- Set when a request becomes a membership; meaningless before.
ALTER TABLE board_members ADD COLUMN role board_role NOT NULL DEFAULT 'collaborator';

-- Everyone on a board could already do everything but the owner's things,
-- so they keep that.
UPDATE board_members SET role = 'editor' WHERE joined_at IS NOT NULL;
UPDATE board_members m SET role = 'owner'
FROM boards b
WHERE b.id = m.board_id AND b.owner_id = m.user_id;

ALTER TABLE boards ADD COLUMN default_role board_role NOT NULL DEFAULT 'collaborator'
    CHECK (default_role IN ('viewer', 'collaborator', 'editor'));
