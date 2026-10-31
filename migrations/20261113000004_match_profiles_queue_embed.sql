-- A match card is part of its owner's profile text (embed::text::card),
-- so changing one queues them for embedding, like a bio or interests do
-- (20261112000001_embed_jobs).

CREATE FUNCTION user_match_profiles_queue_embed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM queue_embed('user', NEW.user_id);
    RETURN NULL;
END
$$;

CREATE TRIGGER user_match_profiles_queue_embed AFTER INSERT OR UPDATE ON user_match_profiles
    FOR EACH ROW EXECUTE FUNCTION user_match_profiles_queue_embed();
