-- Find people lists partial profiles too: anyone who has said who they
-- are, what they want to work on, or what they're good at, rather than
-- only those who have said all three. The same rule as
-- MatchProfile::is_listed; tests/db/match_profiles.rs keeps them in step.
-- Replaces match_card_ready, which nothing reads any more ("finished" is
-- now only Rust's MatchProfile::is_ready, for the nudges to finish).
DROP FUNCTION match_card_ready(user_match_profiles);

CREATE FUNCTION match_card_listed(m user_match_profiles) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT m.member IS NOT NULL OR m.works_on <> '' OR m.good_at <> ''
$$;
