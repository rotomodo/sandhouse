-- Friends, and message requests.
--
-- Anyone signed in can message anyone. A conversation with someone who isn't
-- your friend lands in your Requests until you accept it (or reply, which
-- accepts it); until then its sender can't send a second message. Friends'
-- conversations always land in Messages.

-- One row per pair, whoever asked: pending until the other accepts.
CREATE TABLE friendships (
    -- The pair, lower id first, so a pair can't have two rows.
    user_low     UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    user_high    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    requested_by UUID        NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- NULL while the request is pending.
    accepted_at  TIMESTAMPTZ,
    PRIMARY KEY (user_low, user_high),
    CHECK (user_low < user_high),
    CHECK (requested_by IN (user_low, user_high))
);

CREATE INDEX friendships_user_high_idx ON friendships (user_high);

-- NULL accepted_at: the conversation is still a request for this member.
-- declined_at hides a declined request from them; messaging the other person
-- later accepts it again.
ALTER TABLE conversation_members
    ADD COLUMN accepted_at TIMESTAMPTZ,
    ADD COLUMN declined_at TIMESTAMPTZ;

-- Conversations so far all came from accepted responses, which both sides
-- asked for.
UPDATE conversation_members SET accepted_at = joined_at;
