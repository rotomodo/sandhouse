-- Interests: what people said they're after when they signed up (the
-- /welcome page), as post kinds and free tags. They go into the person's
-- profile text for embedding, so they rank Discover for them.
--
-- A row also means the person has been through onboarding, skipped or not;
-- sign-in sends people without one to /welcome. Limits match
-- OnboardingInput in models::onboarding.
CREATE TABLE user_interests (
    user_id    UUID        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    kinds      post_kind[] NOT NULL DEFAULT '{}',
    tags       TEXT[]      NOT NULL DEFAULT '{}' CHECK (cardinality(tags) <= 10),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TRIGGER user_interests_set_updated_at
    BEFORE UPDATE ON user_interests
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- Onboarding is for new accounts: everyone who signed up before it counts
-- as done, with nothing picked.
INSERT INTO user_interests (user_id) SELECT id FROM users;
