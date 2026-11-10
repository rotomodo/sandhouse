-- Which link brought someone to SandHouse: the `?src=` tag on the link they
-- first arrived by (`blog`, `tiktok`, `reddit`...), noted when they make an
-- account, so the marketing can be measured by where people came from. Its
-- own table, not a users column, so it never travels with `User` to the
-- browser. No row: they came without a tag (typed the address, a search,
-- the apps).
--
-- How the tag gets here: `backend::signup_source`, and
-- docs/guides/signup-sources.md for tagging links and the numbers.
CREATE TABLE signup_sources (
    user_id    UUID        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    -- Lowercase letters, digits, - and _, as `signup_source::parse` keeps them.
    source     TEXT        NOT NULL CHECK (source ~ '^[a-z0-9_-]{1,40}$'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX signup_sources_source_idx ON signup_sources (source);
