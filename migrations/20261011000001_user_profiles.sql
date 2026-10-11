-- Profiles: a short bio and links to people's other profiles, each shown
-- with its site's icon.

-- Limits match ProfileInput in models::user. Plain columns (not JSONB) so
-- users still reads straight into User with SELECT *.
ALTER TABLE users ADD COLUMN bio TEXT
    CONSTRAINT users_bio_length CHECK (char_length(bio) <= 500);
ALTER TABLE users ADD COLUMN social_links TEXT[] NOT NULL DEFAULT '{}'
    CONSTRAINT users_social_links_count CHECK (cardinality(social_links) <= 6);

-- One row per site anyone has linked to (the domain as models::user::
-- link_domain gives it), with its icon once fetched. Saving a profile adds
-- rows for its domains; the icon route (server::link_icons) only fetches for
-- domains listed here, so it can't be used to look up arbitrary sites.
--
-- Icons come from Google's favicon service, never the linked site itself,
-- and are re-encoded like uploads before they're stored.
CREATE TABLE link_sites (
    domain       TEXT        PRIMARY KEY,
    -- The re-encoded icon; both NULL when there's none (or none yet).
    content_type TEXT,
    icon         BYTEA,
    -- When the icon was last looked up; NULL until the first time. Lookups
    -- that find nothing still set it, so a site without an icon isn't asked
    -- about again on every view.
    fetched_at   TIMESTAMPTZ,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((content_type IS NULL) = (icon IS NULL))
);
