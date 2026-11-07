-- Decks and quizzes no longer include others (20261202000003 and
-- 20261202000004): copying cards or questions into another is the way to
-- put them together. Board snapshots that still hold these tables' rows
-- restore without them (history::restore only walks scope::TABLES).
DROP FUNCTION study_quiz_reach(UUID, UUID);
DROP TABLE study_quiz_includes;
DROP FUNCTION study_deck_reach(UUID, UUID);
DROP TABLE study_deck_includes;
