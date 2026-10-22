-- MCP: letting AI assistants and other tools work in a board for a member
-- (server::mcp, docs/guides/mcp.md).
--
-- Off for every board until someone whose role has board.settings turns it
-- on; then what each member's MCP client may do is their role's mcp.read
-- and mcp.write, on top of everything else the role allows.
ALTER TABLE boards ADD COLUMN mcp_enabled BOOLEAN NOT NULL DEFAULT false;

-- Tokens an MCP client sends (Authorization: Bearer …) to act as the user.
-- Only a hash of each is kept; the token itself is shown once, when made.
--   access     read: only tools that read; write: those that change things
--              too (still only what the user's role allows)
--   board_ids  the boards it may touch; NULL for all of the user's
--   kind       personal: made by the user on their account page; oauth:
--              issued to a client through OAuth (not yet; see the guide),
--              which then names it in client_id
CREATE TABLE api_tokens (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id      UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name         TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 60),
    token_hash   BYTEA       NOT NULL UNIQUE,
    -- The token's first characters, so people can tell theirs apart.
    prefix       TEXT        NOT NULL,
    access       TEXT        NOT NULL CHECK (access IN ('read', 'write')),
    board_ids    UUID[]      CHECK (board_ids IS NULL OR cardinality(board_ids) BETWEEN 1 AND 50),
    kind         TEXT        NOT NULL DEFAULT 'personal' CHECK (kind IN ('personal', 'oauth')),
    client_id    TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ,
    expires_at   TIMESTAMPTZ,
    revoked_at   TIMESTAMPTZ
);

CREATE INDEX api_tokens_user_id_idx ON api_tokens (user_id, created_at DESC);
