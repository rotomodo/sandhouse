-- Safety: blocking people, reporting content, and suspending accounts.

-- One row per block. Blocking works both ways (see db::blocks): neither
-- side can message, friend, comment on or respond to the other, and each
-- stops seeing the other's posts.
CREATE TABLE user_blocks (
    blocker_id UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    blocked_id UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (blocker_id, blocked_id),
    CHECK (blocker_id <> blocked_id)
);

CREATE INDEX user_blocks_blocked_id_idx ON user_blocks (blocked_id);

-- Reports go to the admins (users.is_superuser). `excerpt` keeps the text
-- as it was when reported, so editing or deleting it afterwards doesn't
-- hide what was reported. `subject_id` is whose content it is: the user
-- reported, or the author of the post, comment or message.
CREATE TYPE report_target AS ENUM ('user', 'post', 'comment', 'message');
CREATE TYPE report_reason AS ENUM ('spam', 'harassment', 'inappropriate', 'impersonation', 'other');
CREATE TYPE report_status AS ENUM ('open', 'dismissed', 'actioned');

CREATE TABLE reports (
    id          UUID          PRIMARY KEY DEFAULT gen_random_uuid(),
    reporter_id UUID          NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    target_kind report_target NOT NULL,
    target_id   UUID          NOT NULL,
    subject_id  UUID          REFERENCES users (id) ON DELETE SET NULL,
    reason      report_reason NOT NULL,
    note        TEXT          CHECK (char_length(note) <= 1000),
    excerpt     TEXT          NOT NULL CHECK (char_length(excerpt) <= 2000),
    status      report_status NOT NULL DEFAULT 'open',
    created_at  TIMESTAMPTZ   NOT NULL DEFAULT now(),
    resolved_at TIMESTAMPTZ,
    resolved_by UUID          REFERENCES users (id) ON DELETE SET NULL,
    -- One report per person per thing; reporting again updates it.
    UNIQUE (reporter_id, target_kind, target_id)
);

CREATE INDEX reports_open_idx ON reports (created_at) WHERE status = 'open';
CREATE INDEX reports_reporter_created_idx ON reports (reporter_id, created_at);

-- Set by an admin. A suspended account's sessions stop working, it can't
-- sign in, and its posts and profile are hidden. NULL means in good standing.
ALTER TABLE users ADD COLUMN suspended_at TIMESTAMPTZ;
