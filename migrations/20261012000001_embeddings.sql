-- Vectors for discovery: one space for posts, one for people, both from the
-- same model so a person can be compared with a post.
--
-- Kept in their own tables, not as columns on posts and users, so those
-- still read straight into their structs, and so `model` can be part of the
-- key: moving to another model fills its rows in beside the old ones while
-- the old ones keep serving, then the old rows are dropped. The rows are
-- written by the embedding worker (server::embed::worker), never by hand.
--
-- HALFVEC(768): the model's full output, at half precision. It's a
-- Matryoshka model, so an index can later be built on a prefix
-- (subvector(embedding, 1, 256)) without re-embedding anything. No index
-- yet: below a few tens of thousands of rows an exact scan is fast, and
-- exact.

CREATE TABLE post_embeddings (
    post_id        UUID         NOT NULL REFERENCES posts (id) ON DELETE CASCADE,
    -- server::embed::MODEL_ID: model, precision and prompt format.
    model          TEXT         NOT NULL,
    -- sha256 of the exact text embedded; a source that changed in ways that
    -- don't touch it (say, closing the post) is checked, not re-embedded.
    content_hash   BYTEA        NOT NULL,
    -- The post's updated_at when it was last checked. The worker picks up
    -- posts updated since, and an edit made while one is being embedded
    -- still counts as newer.
    source_version TIMESTAMPTZ  NOT NULL,
    embedding      HALFVEC(768) NOT NULL,
    embedded_at    TIMESTAMPTZ  NOT NULL DEFAULT now(),
    PRIMARY KEY (post_id, model)
);

-- People: their bio, plus what their open posts are about. Users with
-- neither have no row.
CREATE TABLE user_embeddings (
    user_id        UUID         NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    model          TEXT         NOT NULL,
    content_hash   BYTEA        NOT NULL,
    -- The newest of the user's and their posts' updated_at at the last check.
    source_version TIMESTAMPTZ  NOT NULL,
    -- Also re-checked daily, which catches what source_version can't see,
    -- like a deleted post.
    checked_at     TIMESTAMPTZ  NOT NULL DEFAULT now(),
    embedding      HALFVEC(768) NOT NULL,
    embedded_at    TIMESTAMPTZ  NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, model)
);
