-- Hits counted against hourly caps (`db::rate_limits`): the contact form,
-- new OAuth apps. In postgres rather than each server's memory, so every
-- server shares one count and a restart doesn't reset it. A row only
-- matters for an hour; the background jobs prune older ones.
CREATE TABLE rate_limit_hits (
    -- What's being capped ("contact", "oauth_register").
    bucket TEXT NOT NULL,
    -- Whose allowance it comes out of (a user id, or "" for everyone).
    key TEXT NOT NULL,
    at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX rate_limit_hits_bucket_key_at ON rate_limit_hits (bucket, key, at);
