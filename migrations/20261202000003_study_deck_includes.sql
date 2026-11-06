-- Decks inside decks: a deck includes others on its board, and studies
-- their cards as its own, the same cards (so progress on one is progress
-- on both), alongside cards of its own. A deck can be in any number of
-- others, and those in others, but never in itself, however far round
-- (db::study::include_deck checks before adding one).
CREATE TABLE study_deck_includes (
    board_id    UUID        NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    deck_id     UUID        NOT NULL REFERENCES study_decks (id) ON DELETE CASCADE
                            -- As the other tables in a snapshot (board history).
                            DEFERRABLE INITIALLY IMMEDIATE,
    included_id UUID        NOT NULL REFERENCES study_decks (id) ON DELETE CASCADE
                            DEFERRABLE INITIALLY IMMEDIATE,
    position    INTEGER     NOT NULL DEFAULT 0,
    added_by    UUID        REFERENCES users (id) ON DELETE SET NULL,
    added_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (deck_id, included_id),
    CHECK (deck_id <> included_id)
);

CREATE INDEX study_deck_includes_included_idx ON study_deck_includes (included_id);

-- Part of a board's snapshots (history::scope::TABLES).
CREATE TRIGGER study_deck_includes_history AFTER INSERT OR UPDATE OR DELETE ON study_deck_includes
    FOR EACH ROW EXECUTE FUNCTION note_board_content_changed();

-- The decks whose cards `root` has for `viewer`: itself, and every deck
-- it includes, and they include, and so on, but those in the trash (or in
-- a space that is) and those `viewer` can't see, nor what's under them.
-- Each once, with `via`: the deck `root` includes itself that it's
-- reached through (the first, in `root`'s order, if more than one), or
-- NULL for `root`. Stops however the includes loop, though they never
-- should.
CREATE FUNCTION study_deck_reach(root UUID, viewer UUID)
RETURNS TABLE (deck_id UUID, via UUID)
LANGUAGE sql STABLE AS $$
    WITH RECURSIVE reach (deck_id, via) AS (
        SELECT root, NULL::uuid
        UNION
        SELECT i.included_id, coalesce(r.via, i.included_id)
        FROM reach r
        JOIN study_deck_includes i ON i.deck_id = r.deck_id
        JOIN study_decks d ON d.id = i.included_id AND d.trashed_at IS NULL
        JOIN spaces s ON s.id = d.space_id AND s.trashed_at IS NULL
        WHERE space_visible(s.id, s.private_to, s.members_only, viewer)
    )
    SELECT DISTINCT ON (r.deck_id) r.deck_id, r.via
    FROM reach r
    LEFT JOIN study_deck_includes top ON top.deck_id = root AND top.included_id = r.via
    ORDER BY r.deck_id, r.via IS NOT NULL, top.position, top.added_at, r.via
$$;
