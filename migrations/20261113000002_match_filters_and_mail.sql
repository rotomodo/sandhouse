-- Match filters (Settings → Matching, models::matching::MatchFilters), and
-- the two match emails: the one reminder to finish an incomplete match
-- card, and "Tell me when one joins" (see server::match_mail).

-- Who someone wants in their exact matches. Hours and time zone only
-- decide what's exact (people outside them still show, further out);
-- verified and school leave people out everywhere.
ALTER TABLE user_match_profiles
    ADD COLUMN verified_only    BOOLEAN  NOT NULL DEFAULT false,
    ADD COLUMN same_school_only BOOLEAN  NOT NULL DEFAULT false,
    -- NULL: the default (MAX_OFFSET_GAP).
    ADD COLUMN max_gap_hours    SMALLINT CHECK (max_gap_hours BETWEEN 0 AND 24),
    ADD COLUMN min_hours        TEXT     CHECK (min_hours IN ('under_5', '5_10', '10_20', 'full_time'));

-- One row per person sent the reminder, so nobody gets it twice.
CREATE TABLE match_reminders (
    user_id UUID        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    sent_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- "Tell me when one joins": one email the first time someone has an exact
-- match after asking. Asking again starts over.
CREATE TABLE match_alerts (
    user_id     UUID        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    notified_at TIMESTAMPTZ
);
CREATE INDEX match_alerts_waiting ON match_alerts (created_at) WHERE notified_at IS NULL;
