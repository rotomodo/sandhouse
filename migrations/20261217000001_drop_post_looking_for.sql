-- Posts no longer have "Looking for" tags: who a post wants goes in its
-- description, which is searched and embedded already, and people are found
-- by their skills (Find people). The embed trigger stops reading the column
-- before it goes.

CREATE OR REPLACE FUNCTION posts_queue_embed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM queue_embed('user', OLD.author_id);
        RETURN NULL;
    END IF;
    IF TG_OP = 'INSERT'
       OR (OLD.kind, OLD.title, OLD.body) IS DISTINCT FROM (NEW.kind, NEW.title, NEW.body)
    THEN
        PERFORM queue_embed('post', NEW.id);
    END IF;
    IF TG_OP = 'INSERT'
       OR (OLD.title, OLD.status, OLD.author_id) IS DISTINCT FROM (NEW.title, NEW.status, NEW.author_id)
    THEN
        PERFORM queue_embed('user', NEW.author_id);
        IF TG_OP = 'UPDATE' AND OLD.author_id IS DISTINCT FROM NEW.author_id THEN
            PERFORM queue_embed('user', OLD.author_id);
        END IF;
    END IF;
    RETURN NULL;
END $$;

DROP INDEX IF EXISTS posts_looking_for_idx;
ALTER TABLE posts DROP COLUMN looking_for;
