-- Fine-grained permissions and custom roles (models::board::Permission).
--
-- What a member may do is now a set of permissions, stored as their slugs
-- (TEXT[], so adding one needs no enum change):
--   content.edit       add and change pages, work items, decks and cards
--   spaces.manage      add, rename and reorder spaces
--   meetings.schedule  schedule and change meetings
--   content.delete     trash, restore and delete; cancel any meeting
--   members.invite     let people in, invite them, turn requests down
--   members.manage     change members' roles, remove them, pick the role
--                      people who join start with
--   roles.manage       create and change roles
--   channels.manage    add and remove channels
--   wiki.publish       make wikis public
--   board.customize    name, image, color, theme, background, overview
--   board.settings     who can find and join the board, posts about it
--   board.post         post about the board on Discover
--   mcp.read           read the board through MCP
--   mcp.write          change it through MCP (still only what the rest allow)
--
-- Each built-in role (board_role) has a default set, the same as
-- Role::default_permissions in Rust (a database test checks they match).
-- A board can change a built-in role's set (board_role_permissions, one row
-- per role it changed; not the owner's, who can always do everything), and
-- add roles of its own (board_custom_roles). A member with a custom role
-- has its permissions instead of their built-in role's; their `role` is
-- then 'viewer', which is what they fall back to if the custom role is
-- deleted.

CREATE FUNCTION builtin_role_permissions(role board_role) RETURNS TEXT[]
    LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE role
        WHEN 'viewer' THEN ARRAY[]::TEXT[]
        WHEN 'collaborator' THEN ARRAY['content.edit', 'spaces.manage', 'meetings.schedule', 'mcp.read', 'mcp.write']
        WHEN 'editor' THEN ARRAY['content.edit', 'spaces.manage', 'meetings.schedule', 'content.delete', 'mcp.read', 'mcp.write']
        ELSE ARRAY['content.edit', 'spaces.manage', 'meetings.schedule', 'content.delete',
                   'members.invite', 'members.manage', 'roles.manage', 'channels.manage', 'wiki.publish',
                   'board.customize', 'board.settings', 'board.post', 'mcp.read', 'mcp.write']
    END
$$;

CREATE TABLE board_role_permissions (
    board_id    UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    role        board_role  NOT NULL CHECK (role <> 'owner'),
    permissions TEXT[]      NOT NULL,
    PRIMARY KEY (board_id, role)
);

CREATE TABLE board_custom_roles (
    id          UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id    UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    name        TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 40),
    description TEXT        NOT NULL DEFAULT '' CHECK (char_length(description) <= 200),
    permissions TEXT[]      NOT NULL DEFAULT '{}',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- For the composite foreign keys below: a member's (and a board's
    -- default) custom role is always one of that board's.
    UNIQUE (id, board_id)
);

CREATE UNIQUE INDEX board_custom_roles_name_idx ON board_custom_roles (board_id, lower(name));

CREATE TRIGGER board_custom_roles_set_updated_at
    BEFORE UPDATE ON board_custom_roles
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

ALTER TABLE board_members ADD COLUMN custom_role_id UUID;
ALTER TABLE board_members ADD CONSTRAINT board_members_custom_role_fkey
    FOREIGN KEY (custom_role_id, board_id) REFERENCES board_custom_roles (id, board_id)
    ON DELETE SET NULL (custom_role_id);
CREATE INDEX board_members_custom_role_idx ON board_members (custom_role_id) WHERE custom_role_id IS NOT NULL;

-- What people who join start as can now be a custom role too; then
-- default_role is ignored.
ALTER TABLE boards ADD COLUMN default_custom_role_id UUID;
ALTER TABLE boards ADD CONSTRAINT boards_default_custom_role_fkey
    FOREIGN KEY (default_custom_role_id, id) REFERENCES board_custom_roles (id, board_id)
    ON DELETE SET NULL (default_custom_role_id);

-- What `user` may do on `board`: nothing unless they've joined; everything
-- for the owner; else their custom role's set, or their built-in role's
-- (as the board changed it, or by default).
CREATE FUNCTION board_member_permissions(board UUID, member UUID) RETURNS TEXT[]
    LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN m.user_id IS NULL THEN ARRAY[]::TEXT[]
        WHEN m.role = 'owner' OR b.owner_id = m.user_id THEN builtin_role_permissions('owner')
        WHEN m.custom_role_id IS NOT NULL THEN c.permissions
        ELSE coalesce(o.permissions, builtin_role_permissions(m.role))
    END
    FROM boards b
    LEFT JOIN board_members m ON m.board_id = b.id AND m.user_id = member AND m.joined_at IS NOT NULL
    LEFT JOIN board_custom_roles c ON c.id = m.custom_role_id
    LEFT JOIN board_role_permissions o ON o.board_id = b.id AND o.role = m.role
    WHERE b.id = board
$$;
