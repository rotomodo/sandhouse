-- Study spaces' flash cards (models::study): decks of cards anyone on the
-- board can add to, and each member's own progress through them.
--
-- Progress is a Leitner box per person per card: a card you get right
-- moves up a box and comes back after longer (models::study::interval), one
-- you miss goes back to the first. No row means you haven't seen it yet.

CREATE TABLE study_decks (
    id          UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id    UUID        NOT NULL,
    space_id    UUID        NOT NULL,
    title       TEXT        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 120),
    description TEXT        NOT NULL DEFAULT '' CHECK (char_length(description) <= 2000),
    position    INTEGER     NOT NULL DEFAULT 0,
    created_by  UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    trashed_at  TIMESTAMPTZ,
    trashed_by  UUID        REFERENCES users (id) ON DELETE SET NULL,
    FOREIGN KEY (space_id, board_id) REFERENCES spaces (id, board_id) ON DELETE CASCADE
);

CREATE INDEX study_decks_space_id_idx ON study_decks (space_id, position);

CREATE TRIGGER study_decks_set_updated_at
    BEFORE UPDATE OF title, description ON study_decks
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE study_cards (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    deck_id    UUID        NOT NULL REFERENCES study_decks (id) ON DELETE CASCADE,
    front      TEXT        NOT NULL CHECK (char_length(front) BETWEEN 1 AND 1000),
    back       TEXT        NOT NULL CHECK (char_length(back) BETWEEN 1 AND 2000),
    position   INTEGER     NOT NULL DEFAULT 0,
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX study_cards_deck_id_idx ON study_cards (deck_id, position);

CREATE TRIGGER study_cards_set_updated_at
    BEFORE UPDATE OF front, back ON study_cards
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE study_progress (
    user_id          UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    card_id          UUID        NOT NULL REFERENCES study_cards (id) ON DELETE CASCADE,
    box              SMALLINT    NOT NULL CHECK (box BETWEEN 1 AND 5),
    due_at           TIMESTAMPTZ NOT NULL,
    reviews          INTEGER     NOT NULL DEFAULT 1,
    -- Times it was missed after first being got right.
    lapses           INTEGER     NOT NULL DEFAULT 0,
    last_reviewed_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, card_id)
);

CREATE INDEX study_progress_card_id_idx ON study_progress (card_id);

-- Finished quizzes, for "your last score" and members' progress.
CREATE TABLE study_quiz_attempts (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    deck_id    UUID        NOT NULL REFERENCES study_decks (id) ON DELETE CASCADE,
    user_id    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    correct    SMALLINT    NOT NULL CHECK (correct >= 0),
    total      SMALLINT    NOT NULL CHECK (total > 0 AND correct <= total),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX study_quiz_attempts_deck_idx ON study_quiz_attempts (deck_id, user_id, created_at DESC);
