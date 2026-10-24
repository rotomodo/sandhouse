-- Richer flash cards (models::study): each side is Markdown, with pictures
-- (card_images) and, if wanted, a drawing (models::diagram::DiagramDoc, as
-- JSON). A side needs text or a drawing; the text can be longer now that
-- it can hold Markdown and picture links.
ALTER TABLE study_cards
    DROP CONSTRAINT study_cards_front_check,
    DROP CONSTRAINT study_cards_back_check,
    ADD COLUMN front_diagram JSONB,
    ADD COLUMN back_diagram JSONB,
    ADD CONSTRAINT study_cards_front_check
        CHECK (char_length(front) <= 5000 AND (char_length(front) >= 1 OR front_diagram IS NOT NULL)),
    ADD CONSTRAINT study_cards_back_check
        CHECK (char_length(back) <= 10000 AND (char_length(back) >= 1 OR back_diagram IS NOT NULL));

DROP TRIGGER study_cards_set_updated_at ON study_cards;
CREATE TRIGGER study_cards_set_updated_at
    BEFORE UPDATE OF front, back, front_diagram, back_diagram ON study_cards
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- Pictures put on cards, stored already re-encoded (server::images), and
-- only shown to the board's members (server::routes::card_images). They
-- belong to the board, not a card: a card's Markdown links to them, and a
-- copied card or link keeps working.
CREATE TABLE card_images (
    id           UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    board_id     UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    uploader_id  UUID        REFERENCES users (id) ON DELETE SET NULL,
    content_type TEXT        NOT NULL,
    data         BYTEA       NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Counting someone's recent uploads, for the hourly limit.
CREATE INDEX card_images_uploader_id_idx ON card_images (uploader_id, created_at DESC);
CREATE INDEX card_images_board_id_idx ON card_images (board_id);
