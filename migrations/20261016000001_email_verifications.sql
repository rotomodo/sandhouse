-- Email verification links, for password sign-ups and email changes (Google
-- vouches for its own addresses). One live link per user: sending a new one
-- replaces the old.
--
-- Like sessions, the link carries a random token and only its SHA-256 is
-- stored. `email` is the address the link went to, so a link stops working
-- once the account's email changes.
CREATE TABLE email_verifications (
    token_hash BYTEA       PRIMARY KEY,
    user_id    UUID        NOT NULL UNIQUE REFERENCES users (id) ON DELETE CASCADE,
    email      TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL
);
