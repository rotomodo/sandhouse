-- Boards: where a project's people work together. For now a board is a name,
-- an owner and its members, made along with a post (the "create a board"
-- box when posting); people ask to join from the post and the owner lets
-- them in.

CREATE TABLE boards (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    owner_id   UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX boards_owner_id_idx ON boards (owner_id);

CREATE TRIGGER boards_set_updated_at
    BEFORE UPDATE ON boards
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- Members, and requests to become one: a row with NULL joined_at is a
-- pending request. The owner has a row too, so counting members is counting
-- joined rows. declined_at hides a declined request from the owner; the
-- person who asked isn't told and can't ask again.
CREATE TABLE board_members (
    board_id     UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    user_id      UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    requested_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    joined_at    TIMESTAMPTZ,
    declined_at  TIMESTAMPTZ,
    PRIMARY KEY (board_id, user_id)
);

CREATE INDEX board_members_user_id_idx ON board_members (user_id);

-- The board a post is about, if any. A board outlives its posts, and a post
-- outlives its board (it just loses the link).
ALTER TABLE posts ADD COLUMN board_id UUID REFERENCES boards (id) ON DELETE SET NULL;

CREATE INDEX posts_board_id_idx ON posts (board_id) WHERE board_id IS NOT NULL;
