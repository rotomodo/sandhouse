-- Emails about inbox notices left unopened for a day (backend::inbox_emails),
-- and the inbox's dot going once the inbox is opened (db::inbox::counts).

-- When each person last opened their inbox. Its dot counts busy channels
-- and mentions only from after then; notices are marked read instead
-- (notifications.read_at). No row: never opened.
CREATE TABLE inbox_reads (
    user_id UUID        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    read_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Each person's emails about unopened notices: whether they want them
-- (the unsubscribe link and Preferences turn them off), the token the
-- unsubscribe link carries, and when the last one went (at most one a
-- day). No row is the default, on; it's made when the first is sent.
CREATE TABLE inbox_emails (
    user_id      UUID        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    token        UUID        NOT NULL UNIQUE DEFAULT gen_random_uuid(),
    enabled      BOOLEAN     NOT NULL DEFAULT true,
    last_sent_at TIMESTAMPTZ
);

-- Set once an email has told of the notice. Notices already waiting when
-- this came in count as told, so nobody gets a backlog all at once.
ALTER TABLE notifications ADD COLUMN emailed_at TIMESTAMPTZ;
UPDATE notifications SET emailed_at = now() WHERE read_at IS NULL;

CREATE INDEX notifications_unemailed_idx ON notifications (created_at)
    WHERE read_at IS NULL AND emailed_at IS NULL;
