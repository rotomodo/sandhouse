-- What people do on the site: which posts they were shown, opened, liked
-- and responded to, and how responses were answered. It's history, not
-- state (post_likes and post_responses hold that), for recommendations to
-- learn from and for checking whether they work.
--
-- Signed-in users only, deleted with the account, and kept two years (the
-- server prunes older rows); see the privacy policy. No search text.

CREATE TYPE event_kind AS ENUM (
    'impression',  -- a post or person was shown
    'open',        -- and clicked into
    'like',
    'respond',     -- sent a response to a post
    'accept',      -- a post's author accepted a response (subject: responder)
    'decline'      -- or declined one
);

-- Where on the site it happened, so "ignored" can be told apart from "never
-- scrolled that far".
CREATE TYPE event_surface AS ENUM ('feed', 'search', 'similar', 'recommended', 'people', 'responses');

CREATE TABLE events (
    id         BIGINT        GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id    UUID          NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind       event_kind    NOT NULL,
    post_id    UUID          REFERENCES posts (id) ON DELETE CASCADE,
    -- A person the event is about: one shown as a match, a responder.
    subject_id UUID          REFERENCES users (id) ON DELETE CASCADE,
    surface    event_surface,
    -- 0-based rank in the list it was shown in.
    position   SMALLINT      CHECK (position >= 0),
    created_at TIMESTAMPTZ   NOT NULL DEFAULT now(),
    CHECK (post_id IS NOT NULL OR subject_id IS NOT NULL)
);

CREATE INDEX events_user_id_idx    ON events (user_id, created_at DESC);
CREATE INDEX events_post_id_idx    ON events (post_id, created_at DESC);
CREATE INDEX events_subject_id_idx ON events (subject_id) WHERE subject_id IS NOT NULL;
-- Pruning by age.
CREATE INDEX events_created_at_idx ON events (created_at);
