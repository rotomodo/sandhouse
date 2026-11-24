-- Invites from outside the app (models::invite): a link someone with
-- members.invite copied, which anyone may use until it expires, or one
-- emailed to an address, which works once. Each "Copy link" makes a new
-- row. Only the token's SHA-256 is kept, like sessions and password resets.
--
-- A link stops working when it expires, once used (emailed ones), or when
-- whoever made it may no longer invite (checked as it's used); expired rows
-- are pruned by the worker.
CREATE TABLE board_invite_links (
    token_hash BYTEA       PRIMARY KEY,
    board_id   UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    created_by UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Set for an emailed invite, which works once.
    email      TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    used_at    TIMESTAMPTZ
);

CREATE INDEX board_invite_links_board_id_idx ON board_invite_links (board_id);
CREATE INDEX board_invite_links_expires_at_idx ON board_invite_links (expires_at);
