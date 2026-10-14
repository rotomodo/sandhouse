-- Password reset links ("Forgot password?"). Same shape as
-- email_verifications: one live link per user, only the token's SHA-256
-- stored, and `email` pins the address it went to so an email change kills
-- it. Short-lived, since it can take over the account.
CREATE TABLE password_resets (
    token_hash BYTEA       PRIMARY KEY,
    user_id    UUID        NOT NULL UNIQUE REFERENCES users (id) ON DELETE CASCADE,
    email      TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL
);
