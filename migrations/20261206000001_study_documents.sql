-- Study spaces' decks and quizzes as space documents (`models::study`'s
-- `DECK` and `QUIZ`; docs/plans/document-store.md). Rust moves the old
-- rows over (`ant-worker migrate`, `backend::migrate`), since only it
-- writes Loro; the old tables stay, unread, until a later migration drops
-- them.

-- A document that belongs to another for good (a quiz to its deck): in the
-- trash with it, and deleted with it.
ALTER TABLE space_docs
    ADD COLUMN parent_id UUID REFERENCES space_docs (id) ON DELETE CASCADE DEFERRABLE INITIALLY IMMEDIATE;
CREATE INDEX space_docs_parent_idx ON space_docs (parent_id) WHERE parent_id IS NOT NULL;

-- Taken from the document with every edit, like `title`: the ids of what's
-- in it that people's own records point at (a deck's cards), and how many
-- things it holds (cards, questions).
ALTER TABLE space_docs ADD COLUMN item_ids TEXT[] NOT NULL DEFAULT '{}';
ALTER TABLE space_docs ADD COLUMN size INTEGER NOT NULL DEFAULT 0;

-- Board history snapshots and restores them (`history::scope`), checking
-- keys between tables when a restore commits.
ALTER TABLE space_docs ALTER CONSTRAINT space_docs_space_id_fkey DEFERRABLE INITIALLY IMMEDIATE;
ALTER TABLE space_doc_edits ALTER CONSTRAINT space_doc_edits_doc_id_fkey DEFERRABLE INITIALLY IMMEDIATE;

CREATE TRIGGER space_docs_history AFTER INSERT OR UPDATE OR DELETE ON space_docs
    FOR EACH ROW EXECUTE FUNCTION note_board_content_changed();

-- The new space menu's activity (20261112000002_space_order.sql): every
-- edit moves `head`.
CREATE TRIGGER space_docs_activity AFTER INSERT OR UPDATE OF head ON space_docs
    FOR EACH ROW EXECUTE FUNCTION note_space_activity();

-- Each person's progress through a deck's cards, by the card's id in the
-- deck's document. A row whose card is gone from the deck is left be:
-- reads go through the deck's `item_ids`, and if the card comes back (an
-- undo, a restore) so does its progress.
CREATE TABLE deck_progress (
    user_id          UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    deck_id          UUID        NOT NULL REFERENCES space_docs (id) ON DELETE CASCADE,
    card_id          TEXT        NOT NULL,
    box              SMALLINT    NOT NULL CHECK (box BETWEEN 1 AND 5),
    due_at           TIMESTAMPTZ NOT NULL,
    reviews          INTEGER     NOT NULL DEFAULT 1,
    lapses           INTEGER     NOT NULL DEFAULT 0,
    last_reviewed_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, deck_id, card_id)
);

CREATE INDEX deck_progress_deck_idx ON deck_progress (deck_id);

-- Each quiz someone finished: one of the deck's saved quizzes, or (no
-- `quiz_id`) a quick one made from its cards.
CREATE TABLE quiz_attempts (
    id         UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    deck_id    UUID        NOT NULL REFERENCES space_docs (id) ON DELETE CASCADE,
    quiz_id    UUID        REFERENCES space_docs (id) ON DELETE SET NULL,
    user_id    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    correct    SMALLINT    NOT NULL CHECK (correct >= 0),
    total      SMALLINT    NOT NULL CHECK (total > 0 AND correct <= total),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX quiz_attempts_deck_idx ON quiz_attempts (deck_id, user_id, created_at DESC);
CREATE INDEX quiz_attempts_quiz_idx ON quiz_attempts (quiz_id) WHERE quiz_id IS NOT NULL;

-- Decks in what links and embeds can point at, from their documents now.
CREATE OR REPLACE VIEW items AS
    SELECT 'page' AS kind, id, board_id, space_id, title, NULL::integer AS number, trashed_at, updated_at
    FROM board_pages
    UNION ALL
    SELECT 'work-item', id, board_id, space_id, title, number, trashed_at, updated_at FROM work_items
    UNION ALL
    SELECT 'diagram', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM diagrams
    UNION ALL
    SELECT 'slides', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM presentations
    UNION ALL
    SELECT 'deck', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM space_docs WHERE kind = 'deck'
    UNION ALL
    SELECT 'latex', id, board_id, space_id, title, NULL, trashed_at, updated_at FROM latex_docs;

-- A deck's links are its text's (its cards', all together), as they were
-- when they came from its cards' rows.
CREATE FUNCTION relink_space_doc() RETURNS trigger AS $$
BEGIN
    IF NEW.kind = 'deck' THEN
        PERFORM relink_item('deck', NEW.id, NEW.plain_text);
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER space_docs_relink AFTER INSERT OR UPDATE OF plain_text ON space_docs
    FOR EACH ROW EXECUTE FUNCTION relink_space_doc();

CREATE TRIGGER space_docs_forget_links AFTER DELETE ON space_docs
    FOR EACH ROW EXECUTE FUNCTION forget_item_links();

-- Data moves done in Rust (`backend::migrate`): when each last ran.
CREATE TABLE data_migrations (
    version     BIGINT      PRIMARY KEY,
    description TEXT        NOT NULL,
    ran_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
