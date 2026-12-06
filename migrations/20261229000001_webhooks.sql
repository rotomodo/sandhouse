-- Webhooks: apps and services (monitoring, CI, anything that speaks
-- Discord's or Slack's incoming webhooks) posting into a board's text
-- channel. Each webhook posts as an app: a users row of its own
-- (`is_app`), which carries its name and picture, so its messages read
-- like anyone's, in old apps too. An app has no email and no way to sign
-- in, isn't on any board, and is nobody's friend; its username needn't be
-- unique (two boards may each have a "Deploys"). Deleting a webhook keeps
-- its app, so what it posted stays (see `db::webhooks`).

ALTER TABLE users ADD COLUMN is_app BOOLEAN NOT NULL DEFAULT false;

-- Apps have no email either, so only accounts' emails are unique, and
-- only people's usernames.
DROP INDEX users_email_key;
CREATE UNIQUE INDEX users_email_key ON users (lower(email)) WHERE email <> '';
ALTER TABLE users DROP CONSTRAINT users_guest_email_check;
ALTER TABLE users ADD CONSTRAINT users_guest_email_check
    CHECK ((is_guest OR is_app) = (email = '') AND NOT (is_guest AND is_app));
DROP INDEX users_username_key;
CREATE UNIQUE INDEX users_username_key ON users (lower(username)) WHERE NOT is_app;

-- A webhook: whoever has its address can post in `channel_id` as `app_id`.
-- Only a hash of its secret is kept (as for sessions and API tokens); it's
-- shown once, when made or reset.
CREATE TABLE channel_webhooks (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    channel_id   UUID        NOT NULL REFERENCES board_channels (id) ON DELETE CASCADE,
    app_id       UUID        NOT NULL UNIQUE REFERENCES users (id) ON DELETE CASCADE,
    token_hash   BYTEA       NOT NULL UNIQUE,
    created_by   UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ
);

CREATE INDEX channel_webhooks_channel_idx ON channel_webhooks (channel_id);

-- Messages a webhook sent with a thread key (`thread_key`): the first
-- with each key starts a thread, and the rest are replies in it, so an
-- incident's updates stay under the alert that opened it.
CREATE TABLE channel_webhook_threads (
    webhook_id UUID NOT NULL REFERENCES channel_webhooks (id) ON DELETE CASCADE,
    key        TEXT NOT NULL CHECK (char_length(key) BETWEEN 1 AND 200),
    message_id UUID NOT NULL REFERENCES channel_messages (id) ON DELETE CASCADE,
    PRIMARY KEY (webhook_id, key)
);

-- Managing a board's webhooks is a permission of its own,
-- `integrations.manage`: admins' (and the owner's) by default.
CREATE OR REPLACE FUNCTION builtin_role_permissions(role board_role) RETURNS TEXT[]
    LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE role
        WHEN 'viewer' THEN ARRAY[]::TEXT[]
        WHEN 'collaborator' THEN ARRAY['content.edit', 'spaces.manage', 'meetings.schedule', 'mcp.read', 'mcp.write']
        WHEN 'editor' THEN ARRAY['content.edit', 'spaces.manage', 'meetings.schedule', 'content.delete', 'mcp.read', 'mcp.write']
        ELSE ARRAY['content.edit', 'spaces.manage', 'meetings.schedule', 'content.delete',
                   'members.invite', 'members.manage', 'roles.manage', 'channels.manage', 'wiki.publish',
                   'board.customize', 'board.settings', 'board.post', 'mcp.read', 'mcp.write',
                   'integrations.manage']
    END
$$;

-- Roles a board changed keep their set; those that could change the
-- board's settings could have looked after its integrations, so they get it.
UPDATE board_role_permissions
SET permissions = array_append(permissions, 'integrations.manage')
WHERE 'board.settings' = ANY(permissions) AND NOT 'integrations.manage' = ANY(permissions);

UPDATE board_custom_roles
SET permissions = array_append(permissions, 'integrations.manage')
WHERE 'board.settings' = ANY(permissions) AND NOT 'integrations.manage' = ANY(permissions);
