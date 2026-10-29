-- Match profiles: the match card `/welcome` asks for (who you are, what
-- you're here to do, what you bring and need, time and stage), which
-- Discover's Matches view pairs people by (see models::matching).
--
-- A side table, not columns on users, because users is read with SELECT *
-- into the shared User. Values are TEXT with CHECKs rather than enums, so
-- the lists can change without ALTER TYPE (see docs/guides/model-changes.md).
-- Slugs match the slug_enum!s in models::matching; limits match
-- MatchProfileInput.
CREATE TABLE user_match_profiles (
    user_id         UUID        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    member          TEXT        CHECK (member IN ('student', 'founder', 'builder', 'professional', 'between')),
    school          TEXT        NOT NULL DEFAULT '' CHECK (char_length(school) <= 100),
    major           TEXT        NOT NULL DEFAULT '' CHECK (char_length(major) <= 100),
    grad_year       SMALLINT    CHECK (grad_year BETWEEN 1950 AND 2100),
    goals           TEXT[]      NOT NULL DEFAULT '{}' CHECK (cardinality(goals) <= 5),
    brings          TEXT[]      NOT NULL DEFAULT '{}' CHECK (cardinality(brings) <= 3),
    seeks           TEXT[]      NOT NULL DEFAULT '{}' CHECK (cardinality(seeks) <= 3),
    hours           TEXT        CHECK (hours IN ('under_5', '5_10', '10_20', 'full_time')),
    stage           TEXT        CHECK (stage IN ('idea', 'building', 'launched', 'any')),
    ambition        TEXT        CHECK (ambition IN ('passion', 'side_income', 'venture')),
    -- Minutes east of UTC, from the browser when they answered; for "3h
    -- ahead" and the time zone filter. NULL until known.
    utc_offset      SMALLINT    CHECK (utc_offset BETWEEN -720 AND 840),
    -- Off: they stay out of everyone's matches.
    open_to_partner BOOLEAN     NOT NULL DEFAULT true,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TRIGGER user_match_profiles_set_updated_at
    BEFORE UPDATE ON user_match_profiles
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();
