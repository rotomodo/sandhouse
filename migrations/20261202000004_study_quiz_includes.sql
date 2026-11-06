-- Quizzes inside quizzes: a saved quiz includes others on its board (on
-- any deck), and asks their questions after its own, as they are and as
-- they change. As with decks (study_deck_includes), a quiz can be in any
-- number of others, but never in itself, however far round
-- (db::study::include_quiz checks before adding one).
CREATE TABLE study_quiz_includes (
    board_id    UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    quiz_id     UUID        NOT NULL REFERENCES study_quizzes (id) ON DELETE CASCADE
                            -- As the other tables in a snapshot (board history).
                            DEFERRABLE INITIALLY IMMEDIATE,
    included_id UUID        NOT NULL REFERENCES study_quizzes (id) ON DELETE CASCADE
                            DEFERRABLE INITIALLY IMMEDIATE,
    position    INTEGER     NOT NULL DEFAULT 0,
    added_by    UUID        REFERENCES users (id) ON DELETE SET NULL,
    added_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (quiz_id, included_id),
    CHECK (quiz_id <> included_id)
);

CREATE INDEX study_quiz_includes_included_idx ON study_quiz_includes (included_id);

-- Part of a board's snapshots (history::scope::TABLES).
CREATE TRIGGER study_quiz_includes_history AFTER INSERT OR UPDATE OR DELETE ON study_quiz_includes
    FOR EACH ROW EXECUTE FUNCTION note_board_content_changed();

-- The quizzes whose questions `root` asks `viewer`, as study_deck_reach
-- has a deck's decks: itself, and everything it includes however far
-- down, each once, with the quiz `root` includes itself it's reached
-- through (`via`, NULL for `root`). Not those in the trash, on a deck
-- that is (or in a space that is), or `viewer` can't see, nor what's
-- under them.
CREATE FUNCTION study_quiz_reach(root UUID, viewer UUID)
RETURNS TABLE (quiz_id UUID, via UUID)
LANGUAGE sql STABLE AS $$
    WITH RECURSIVE reach (quiz_id, via) AS (
        SELECT root, NULL::uuid
        UNION
        SELECT i.included_id, coalesce(r.via, i.included_id)
        FROM reach r
        JOIN study_quiz_includes i ON i.quiz_id = r.quiz_id
        JOIN study_quizzes q ON q.id = i.included_id AND q.trashed_at IS NULL
        JOIN study_decks d ON d.id = q.deck_id AND d.trashed_at IS NULL
        JOIN spaces s ON s.id = d.space_id AND s.trashed_at IS NULL
        WHERE space_visible(s.id, s.private_to, s.members_only, viewer)
    )
    SELECT DISTINCT ON (r.quiz_id) r.quiz_id, r.via
    FROM reach r
    LEFT JOIN study_quiz_includes top ON top.quiz_id = root AND top.included_id = r.via
    ORDER BY r.quiz_id, r.via IS NOT NULL, top.position, top.added_at, r.via
$$;
