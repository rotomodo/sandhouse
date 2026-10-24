-- OAuth for MCP clients (server::oauth, docs/guides/mcp.md). Instead of
-- pasting a personal access token, a client like Claude sends the user here
-- to sign in and pick what it may do, and gets short-lived tokens back.
--
-- Clients register themselves (RFC 7591), so anyone can make one: nothing
-- about a client is trusted but its redirect URIs, the only places a code is
-- ever sent. Its name is shown on the consent page beside where it redirects.
CREATE TABLE oauth_clients (
    -- The client_id we gave it.
    id            TEXT        PRIMARY KEY,
    name          TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    redirect_uris TEXT[]      NOT NULL CHECK (cardinality(redirect_uris) BETWEEN 1 AND 10),
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- When someone first said yes to it. Clients nobody ever approves are
    -- deleted after a day (db::oauth::prune); approved ones are kept, since
    -- the app holds on to its client_id.
    approved_at   TIMESTAMPTZ
);

CREATE INDEX oauth_clients_created_at_idx ON oauth_clients (created_at);

-- Someone saying yes to a client: what it may do (as for a personal token),
-- until they disconnect it on their account page, which deletes the row and
-- with it every token it handed out.
CREATE TABLE oauth_grants (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id      UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    client_id    TEXT        NOT NULL REFERENCES oauth_clients (id) ON DELETE CASCADE,
    access       TEXT        NOT NULL CHECK (access IN ('read', 'write')),
    -- The boards it may touch; NULL for all of the user's.
    board_ids    UUID[]      CHECK (board_ids IS NULL OR cardinality(board_ids) BETWEEN 1 AND 50),
    -- What the tokens are for (RFC 8707): our MCP endpoint's URL.
    resource     TEXT        NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- When one of its tokens was last used (at most once a minute, like
    -- api_tokens.last_used_at).
    last_used_at TIMESTAMPTZ
);

CREATE INDEX oauth_grants_user_id_idx ON oauth_grants (user_id, created_at DESC);
CREATE INDEX oauth_grants_client_id_idx ON oauth_grants (client_id);

-- A sign-in in progress. Made when a signed-in user arrives at
-- /oauth/authorize, approved on the consent page (which gives it a code),
-- and used once at the token endpoint. Using a code twice deletes the grant
-- it made, in case the first use was a thief's.
CREATE TABLE oauth_requests (
    id             UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id        UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    client_id      TEXT        NOT NULL REFERENCES oauth_clients (id) ON DELETE CASCADE,
    redirect_uri   TEXT        NOT NULL,
    -- The client's own state, sent back with the code.
    state          TEXT,
    -- PKCE: base64url(SHA-256(verifier)).
    code_challenge TEXT        NOT NULL,
    resource       TEXT        NOT NULL,
    -- Whether it asked to write, so the consent page starts there.
    wants_write    BOOLEAN     NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Set when they say yes.
    approved_at    TIMESTAMPTZ,
    code_hash      BYTEA       UNIQUE,
    access         TEXT        CHECK (access IN ('read', 'write')),
    board_ids      UUID[]      CHECK (board_ids IS NULL OR cardinality(board_ids) BETWEEN 1 AND 50),
    -- Set when the code is exchanged.
    used_at        TIMESTAMPTZ,
    grant_id       UUID        REFERENCES oauth_grants (id) ON DELETE SET NULL,
    CHECK (approved_at IS NULL OR (code_hash IS NOT NULL AND access IS NOT NULL))
);

CREATE INDEX oauth_requests_created_at_idx ON oauth_requests (created_at);

-- Refresh tokens, hashed. Each is used once and replaced (rotation); one
-- used again means it leaked, so the whole grant goes.
CREATE TABLE oauth_refresh_tokens (
    token_hash BYTEA       PRIMARY KEY,
    grant_id   UUID        NOT NULL REFERENCES oauth_grants (id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    used_at    TIMESTAMPTZ
);

CREATE INDEX oauth_refresh_tokens_grant_id_idx ON oauth_refresh_tokens (grant_id);

-- Access tokens an OAuth client gets live in api_tokens beside personal
-- ones (kind 'oauth', client_id set), so /mcp checks both the same way;
-- each belongs to its grant and goes when it does.
ALTER TABLE api_tokens
    ADD COLUMN grant_id UUID REFERENCES oauth_grants (id) ON DELETE CASCADE,
    ADD CONSTRAINT api_tokens_oauth_has_grant
        CHECK ((kind = 'oauth') = (grant_id IS NOT NULL AND client_id IS NOT NULL));

CREATE INDEX api_tokens_grant_id_idx ON api_tokens (grant_id) WHERE grant_id IS NOT NULL;
