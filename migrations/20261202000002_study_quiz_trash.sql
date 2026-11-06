-- Saved quizzes go to the board's trash on their own (db::trash), like
-- decks: out of sight, can't be changed or taken, and can be put back or
-- deleted for good. A quiz whose deck is in the trash is in it with the
-- deck, as before.
ALTER TABLE study_quizzes
    ADD COLUMN trashed_at TIMESTAMPTZ,
    ADD COLUMN trashed_by UUID REFERENCES users (id) ON DELETE SET NULL;
