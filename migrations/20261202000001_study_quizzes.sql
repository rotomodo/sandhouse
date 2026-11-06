-- Saved quizzes on a study deck (models::study::Quiz): written in the app,
-- imported, made from the deck's cards, or written by an assistant over
-- MCP. Each question is Markdown with its choices and which is right
-- (models::study::QuizQuestion), kept together as JSON, like a diagram.
-- They go with their deck: trashed, restored and deleted along with it.
CREATE TABLE study_quizzes (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id   UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    deck_id    UUID        NOT NULL REFERENCES study_decks (id) ON DELETE CASCADE
                           -- As the other tables in a snapshot (board history).
                           DEFERRABLE INITIALLY IMMEDIATE,
    title      TEXT        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 120),
    questions  JSONB       NOT NULL CHECK (jsonb_typeof(questions) = 'array'),
    position   INTEGER     NOT NULL DEFAULT 0,
    created_by UUID        REFERENCES users (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX study_quizzes_deck_id_idx ON study_quizzes (deck_id, position);

CREATE TRIGGER study_quizzes_set_updated_at
    BEFORE UPDATE OF title, questions ON study_quizzes
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- Part of a board's snapshots (history::scope::TABLES).
CREATE TRIGGER study_quizzes_history AFTER INSERT OR UPDATE OR DELETE ON study_quizzes
    FOR EACH ROW EXECUTE FUNCTION note_board_content_changed();

-- Which quiz a score was for: none for a quick quiz, made from the cards
-- as it was taken. A quiz deleted keeps its scores, for the deck's
-- members' progress.
ALTER TABLE study_quiz_attempts
    ADD COLUMN quiz_id UUID REFERENCES study_quizzes (id) ON DELETE SET NULL;

CREATE INDEX study_quiz_attempts_quiz_idx ON study_quiz_attempts (quiz_id, user_id, created_at DESC);
