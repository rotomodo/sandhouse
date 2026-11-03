-- Find people (models::matching): the profile asks two questions in
-- people's own words instead of role chips, and the first /welcome screen
-- asks how they'll use SandHouse.

-- "How will you use SandHouse?" (models::onboarding::Intent). NULL for
-- accounts from before the question.
ALTER TABLE user_interests
    ADD COLUMN intent TEXT CHECK (intent IN ('personal', 'group', 'find_people', 'looking'));

-- "What do you want to work on?" and "What are you good at?".
ALTER TABLE user_match_profiles
    ADD COLUMN works_on TEXT NOT NULL DEFAULT '' CHECK (char_length(works_on) <= 300),
    ADD COLUMN good_at  TEXT NOT NULL DEFAULT '' CHECK (char_length(good_at) <= 300);

-- What people picked before becomes their "good at", in words. What they
-- were looking for doesn't say what they want to work on, so that one is
-- left for them to fill in.
UPDATE user_match_profiles m SET good_at = left(array_to_string(
    ARRAY(SELECT CASE s
                     WHEN 'frontend' THEN 'Front-end engineering'
                     WHEN 'backend' THEN 'Back-end engineering'
                     WHEN 'mobile' THEN 'Mobile engineering'
                     WHEN 'ai' THEN 'AI and ML'
                     WHEN 'design' THEN 'Design'
                     WHEN 'product' THEN 'Product'
                     WHEN 'marketing' THEN 'Marketing'
                     WHEN 'growth' THEN 'Growth'
                     WHEN 'sales' THEN 'Sales'
                     WHEN 'content' THEN 'Content and video'
                     WHEN 'community' THEN 'Community'
                     WHEN 'research' THEN 'Research'
                     WHEN 'ops' THEN 'Ops and finance'
                     WHEN 'domain' THEN 'Domain expertise'
                     ELSE s
                 END
          FROM unnest(m.brings) AS s)
    || CASE WHEN m.brings_other <> '' THEN ARRAY[m.brings_other] ELSE '{}' END,
    ', '), 300)
WHERE cardinality(m.brings) > 0 OR m.brings_other <> '';

-- Listed in Find people: who they are and both answers. The same rule as
-- MatchProfile::is_ready; tests/db/match_profiles.rs keeps them in step.
DROP FUNCTION match_card_ready(user_match_profiles);

ALTER TABLE user_match_profiles
    DROP COLUMN goals,
    DROP COLUMN brings,
    DROP COLUMN brings_other,
    DROP COLUMN seeks,
    DROP COLUMN seeks_other,
    DROP COLUMN hours,
    DROP COLUMN stage,
    DROP COLUMN ambition,
    DROP COLUMN min_hours;

CREATE FUNCTION match_card_ready(m user_match_profiles) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT m.member IS NOT NULL AND m.works_on <> '' AND m.good_at <> ''
$$;
