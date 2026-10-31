-- Whether a match card is match-ready: the first four /welcome screens
-- answered. The same rule as MatchProfile::is_match_ready in Rust; the pool
-- (db::match_profiles::pool) and the reminder (db::match_mail) both use
-- this one, and tests/db/match_profiles.rs checks it agrees with Rust.
CREATE FUNCTION match_card_ready(m user_match_profiles) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT m.member IS NOT NULL
       AND cardinality(m.goals) > 0
       AND (cardinality(m.brings) > 0 OR m.brings_other <> '')
       -- Here only to meet people or look around: no need to say who.
       AND (cardinality(m.seeks) > 0 OR m.seeks_other <> ''
            OR NOT m.goals && ARRAY['find_cofounder', 'join_project', 'find_people'])
       AND m.hours IS NOT NULL AND m.stage IS NOT NULL AND m.ambition IS NOT NULL
$$;

-- When the alert job last looked for someone's exact match. It only looks
-- again once some match card has changed since, and takes the least
-- recently checked first, so a long wait for one person never holds up
-- anyone else's.
ALTER TABLE match_alerts ADD COLUMN checked_at TIMESTAMPTZ;
DROP INDEX match_alerts_waiting;
CREATE INDEX match_alerts_waiting ON match_alerts (checked_at NULLS FIRST, created_at) WHERE notified_at IS NULL;
