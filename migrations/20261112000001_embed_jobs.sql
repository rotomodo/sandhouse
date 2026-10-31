-- A queue of things to embed (backend::embed::worker, backend::db::embed_jobs):
-- a post, a person or a board, put in by triggers in the same transaction as
-- the change, so a change is never saved without its job.
--
-- Any number of workers, in any number of processes, claim jobs with
-- `FOR UPDATE SKIP LOCKED`, so each takes different ones. A claim lasts
-- `claimed_until`, not a transaction: a worker that dies lets its jobs go
-- when that passes. `NOTIFY embed_jobs` wakes them as jobs come in; they
-- also look every so often, in case a notification went missing.
--
-- The table only says what to look at, not what to do: the worker reads
-- the thing as it is then, and doing a job twice changes nothing (vectors
-- are kept by a hash of their text). The old sweep for stale vectors still
-- runs now and then (`db::embed_jobs::sweep`), and queues whatever this
-- missed.

CREATE TYPE embed_target AS ENUM ('post', 'user', 'board');

-- Each queuing gets a new ticket, so a worker that finishes a job queued
-- again meanwhile can tell, and leaves it to run again.
CREATE SEQUENCE embed_jobs_ticket;

CREATE TABLE embed_jobs (
    target        embed_target NOT NULL,
    id            UUID         NOT NULL,
    ticket        BIGINT       NOT NULL DEFAULT nextval('embed_jobs_ticket'),
    queued_at     TIMESTAMPTZ  NOT NULL DEFAULT now(),
    -- Not before: now, or later after a failure.
    run_after     TIMESTAMPTZ  NOT NULL DEFAULT now(),
    claimed_until TIMESTAMPTZ,
    attempts      INTEGER      NOT NULL DEFAULT 0,
    last_error    TEXT,
    -- Given up on, after too many attempts; queuing it again starts over.
    failed_at     TIMESTAMPTZ,
    PRIMARY KEY (target, id)
);

CREATE INDEX embed_jobs_ready_idx ON embed_jobs (run_after) WHERE failed_at IS NULL;

-- Queues `which` (once: queuing it again while it waits just renews it).
CREATE FUNCTION queue_embed(what embed_target, which UUID) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO embed_jobs (target, id) VALUES (what, which)
    ON CONFLICT (target, id) DO UPDATE
        SET ticket = nextval('embed_jobs_ticket'), queued_at = now(), run_after = now(),
            attempts = 0, last_error = NULL, failed_at = NULL;
    -- One per transaction, however many it queues: Postgres folds
    -- identical notifications together.
    PERFORM pg_notify('embed_jobs', '');
END $$;

-- A post's text is its kind, title, tags and body; its author's profile text
-- has the titles and tags of their open posts.
CREATE FUNCTION posts_queue_embed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM queue_embed('user', OLD.author_id);
        RETURN NULL;
    END IF;
    IF TG_OP = 'INSERT'
       OR (OLD.kind, OLD.title, OLD.body, OLD.looking_for) IS DISTINCT FROM (NEW.kind, NEW.title, NEW.body, NEW.looking_for)
    THEN
        PERFORM queue_embed('post', NEW.id);
    END IF;
    IF TG_OP = 'INSERT'
       OR (OLD.title, OLD.looking_for, OLD.status, OLD.author_id) IS DISTINCT FROM (NEW.title, NEW.looking_for, NEW.status, NEW.author_id)
    THEN
        PERFORM queue_embed('user', NEW.author_id);
        IF TG_OP = 'UPDATE' AND OLD.author_id IS DISTINCT FROM NEW.author_id THEN
            PERFORM queue_embed('user', OLD.author_id);
        END IF;
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER posts_queue_embed AFTER INSERT OR UPDATE OR DELETE ON posts
    FOR EACH ROW EXECUTE FUNCTION posts_queue_embed();

CREATE FUNCTION users_queue_embed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM queue_embed('user', NEW.id);
    RETURN NULL;
END $$;

CREATE TRIGGER users_queue_embed AFTER UPDATE OF bio ON users
    FOR EACH ROW WHEN (OLD.bio IS DISTINCT FROM NEW.bio)
    EXECUTE FUNCTION users_queue_embed();

CREATE FUNCTION user_interests_queue_embed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM queue_embed('user', NEW.user_id);
    RETURN NULL;
END $$;

CREATE TRIGGER user_interests_queue_embed AFTER INSERT OR UPDATE ON user_interests
    FOR EACH ROW EXECUTE FUNCTION user_interests_queue_embed();
