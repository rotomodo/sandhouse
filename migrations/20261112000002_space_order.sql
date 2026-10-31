-- Ordering the new space menu (backend::space_order): the kinds of space a
-- board is likely to want first, from what it uses itself and what boards
-- like it use.
--
-- * Boards get a vector of their name and description (`board_embeddings`),
--   queued like posts' (`embed_jobs`) when either changes.
-- * A nightly job groups the vectors into clusters (`board_clusters`) and
--   keeps each cluster's average use of each kind (`board_cluster_kinds`);
--   each board keeps its nearest clusters and how near.
-- * Which days each space was worked in (`space_activity`), kept by
--   triggers on what's in spaces, so a board's own use is read live.

CREATE TABLE board_embeddings (
    board_id       UUID         NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    model          TEXT         NOT NULL,
    content_hash   BYTEA        NOT NULL,
    -- The board's updated_at when it was last checked, as for posts.
    source_version TIMESTAMPTZ  NOT NULL,
    embedding      HALFVEC(768) NOT NULL,
    embedded_at    TIMESTAMPTZ  NOT NULL DEFAULT now(),
    -- Its nearest clusters (`board_clusters.number`), nearest first, and
    -- their weights (adding up to 1): set when it's embedded, and when the
    -- clusters are made again. Empty before there are any.
    clusters       SMALLINT[]   NOT NULL DEFAULT '{}',
    weights        REAL[]       NOT NULL DEFAULT '{}',
    PRIMARY KEY (board_id, model)
);

CREATE FUNCTION boards_queue_embed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM queue_embed('board', NEW.id);
    RETURN NULL;
END $$;

CREATE TRIGGER boards_queue_embed_new AFTER INSERT ON boards
    FOR EACH ROW EXECUTE FUNCTION boards_queue_embed();

CREATE TRIGGER boards_queue_embed AFTER UPDATE OF name, description ON boards
    FOR EACH ROW WHEN ((OLD.name, OLD.description) IS DISTINCT FROM (NEW.name, NEW.description))
    EXECUTE FUNCTION boards_queue_embed();

-- Clusters of boards' vectors, made again nightly. Number 0 is everyone:
-- its centroid is empty, and its kinds are every board's average, for
-- boards without a cluster.
CREATE TABLE board_clusters (
    model    TEXT        NOT NULL,
    number   SMALLINT    NOT NULL CHECK (number >= 0),
    -- The first `space_order::DIMS` numbers of its boards' vectors,
    -- averaged and scaled to length 1.
    centroid REAL[]      NOT NULL,
    -- How many boards are in it.
    boards   INTEGER     NOT NULL,
    built_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (model, number)
);

-- Each cluster's average share of use per kind (a board's shares add up to
-- 1, so a big board counts as one), evened out towards everyone's.
CREATE TABLE board_cluster_kinds (
    model  TEXT       NOT NULL,
    number SMALLINT   NOT NULL,
    kind   space_kind NOT NULL,
    share  REAL       NOT NULL,
    PRIMARY KEY (model, number, kind),
    FOREIGN KEY (model, number) REFERENCES board_clusters (model, number) ON DELETE CASCADE
);

-- One row per space per day something in it was added or changed. Kept
-- for `space_order::ACTIVE_DAYS`, then pruned.
CREATE TABLE space_activity (
    space_id UUID NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    day      DATE NOT NULL,
    PRIMARY KEY (space_id, day)
);

CREATE INDEX space_activity_day_idx ON space_activity (day);

-- For tables with a `space_id`.
CREATE FUNCTION note_space_activity() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO space_activity (space_id, day) VALUES (NEW.space_id, current_date)
    ON CONFLICT DO NOTHING;
    RETURN NULL;
END $$;

CREATE TRIGGER board_pages_activity AFTER INSERT OR UPDATE ON board_pages
    FOR EACH ROW EXECUTE FUNCTION note_space_activity();
CREATE TRIGGER work_items_activity AFTER INSERT OR UPDATE ON work_items
    FOR EACH ROW EXECUTE FUNCTION note_space_activity();
CREATE TRIGGER diagrams_activity AFTER INSERT OR UPDATE ON diagrams
    FOR EACH ROW EXECUTE FUNCTION note_space_activity();
CREATE TRIGGER presentations_activity AFTER INSERT OR UPDATE ON presentations
    FOR EACH ROW EXECUTE FUNCTION note_space_activity();
CREATE TRIGGER study_decks_activity AFTER INSERT OR UPDATE ON study_decks
    FOR EACH ROW EXECUTE FUNCTION note_space_activity();
CREATE TRIGGER latex_docs_activity AFTER INSERT OR UPDATE ON latex_docs
    FOR EACH ROW EXECUTE FUNCTION note_space_activity();
CREATE TRIGGER space_apps_activity AFTER INSERT OR UPDATE ON space_apps
    FOR EACH ROW EXECUTE FUNCTION note_space_activity();
CREATE TRIGGER space_app_data_activity AFTER INSERT OR UPDATE ON space_app_data
    FOR EACH ROW EXECUTE FUNCTION note_space_activity();

-- Cards and LaTeX files are a deck's and a document's, which are a space's.
CREATE FUNCTION note_card_activity() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO space_activity (space_id, day)
    SELECT d.space_id, current_date FROM study_decks d WHERE d.id = NEW.deck_id
    ON CONFLICT DO NOTHING;
    RETURN NULL;
END $$;

CREATE TRIGGER study_cards_activity AFTER INSERT OR UPDATE ON study_cards
    FOR EACH ROW EXECUTE FUNCTION note_card_activity();

CREATE FUNCTION note_latex_file_activity() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO space_activity (space_id, day)
    SELECT d.space_id, current_date FROM latex_docs d WHERE d.id = NEW.doc_id
    ON CONFLICT DO NOTHING;
    RETURN NULL;
END $$;

CREATE TRIGGER latex_files_activity AFTER INSERT OR UPDATE ON latex_files
    FOR EACH ROW EXECUTE FUNCTION note_latex_file_activity();

-- What's there already counts as of its last change, so boards don't start
-- out looking unused.
INSERT INTO space_activity (space_id, day)
SELECT space_id, updated_at::date FROM (
    SELECT space_id, updated_at FROM board_pages
    UNION ALL SELECT space_id, updated_at FROM work_items
    UNION ALL SELECT space_id, updated_at FROM diagrams
    UNION ALL SELECT space_id, updated_at FROM presentations
    UNION ALL SELECT space_id, updated_at FROM study_decks
    UNION ALL SELECT space_id, updated_at FROM latex_docs
    UNION ALL SELECT space_id, updated_at FROM space_apps
) touched
WHERE updated_at > now() - interval '60 days'
ON CONFLICT DO NOTHING;
