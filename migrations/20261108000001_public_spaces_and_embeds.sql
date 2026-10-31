-- Diagram, slides and study spaces can be public too, as wikis already
-- could (`SpaceKind::can_be_public`): anyone with the link can see their
-- diagrams, presentations, and decks and notes.
ALTER TABLE spaces DROP CONSTRAINT spaces_check;
ALTER TABLE spaces ADD CONSTRAINT spaces_public_kinds
    CHECK (NOT is_public OR kind IN ('wiki', 'diagram', 'slides', 'study'));

-- Flash cards and slides can link to and embed other things too, so their
-- links are kept in `item_links` like pages' (see 20261107000001). A
-- deck's links are its cards', all together: the deck is what a link
-- from a card comes from, as it's what readers open.
CREATE FUNCTION relink_deck(deck UUID) RETURNS void AS $$
BEGIN
    -- A deck being deleted takes its cards with it; nothing to keep then.
    IF NOT EXISTS (SELECT 1 FROM study_decks WHERE id = deck) THEN
        RETURN;
    END IF;
    PERFORM relink_item(
        'deck',
        deck,
        coalesce((SELECT string_agg(front || E'\n\n' || back, E'\n\n') FROM study_cards WHERE deck_id = deck), '')
    );
END;
$$ LANGUAGE plpgsql;

CREATE FUNCTION relink_card() RETURNS trigger AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM relink_deck(OLD.deck_id);
    END IF;
    IF TG_OP <> 'DELETE' AND (TG_OP = 'INSERT' OR NEW.deck_id <> OLD.deck_id) THEN
        PERFORM relink_deck(NEW.deck_id);
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER study_cards_relink
    AFTER INSERT OR DELETE OR UPDATE OF front, back, deck_id ON study_cards
    FOR EACH ROW EXECUTE FUNCTION relink_card();

-- A presentation's slides are JSON, which leaves a link's Markdown as it
-- was (nothing in `[label](item:kind/id)` needs escaping), so the pattern
-- reads it straight from the document.
CREATE FUNCTION relink_presentation() RETURNS trigger AS $$
BEGIN
    PERFORM relink_item('slides', NEW.id, NEW.doc::text);
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER presentations_relink
    AFTER INSERT OR UPDATE OF doc ON presentations
    FOR EACH ROW EXECUTE FUNCTION relink_presentation();
