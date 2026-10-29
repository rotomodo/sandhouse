-- Change notices for the gateway (`backend::bus`, `models::gateway`): once a
-- write commits, postgres tells every server listening on `ant_changes`
-- which topic changed, and each server tells its clients showing that topic
-- to fetch it again.
--
-- Triggers rather than a call at each write, so every way in (the app, MCP,
-- background jobs, a cascade) is covered, and a notice only goes out if the
-- transaction commits. Postgres drops repeats of the same notice within a
-- transaction. Only changes a page shows notify: not heartbeats, page
-- bodies or `updated_at`.
--
-- The payload is a `models::gateway::Topic` as JSON:
--   {"kind": "channel", "id": "<uuid>"}

CREATE FUNCTION notify_changed(topic_kind TEXT, topic_id UUID) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    IF topic_id IS NOT NULL THEN
        PERFORM pg_notify('ant_changes', json_build_object('kind', topic_kind, 'id', topic_id)::text);
    END IF;
END $$;

-- The board a channel is in, for its side panel. NULL once the channel is
-- gone (its board's nav hears about that from board_channels).
CREATE FUNCTION channel_board(channel UUID) RETURNS UUID
LANGUAGE sql STABLE AS $$
    SELECT board_id FROM board_channels WHERE id = channel
$$;

-- A text channel's messages; and its board's unread markers.
CREATE FUNCTION channel_messages_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    channel UUID := CASE TG_OP WHEN 'DELETE' THEN OLD.channel_id ELSE NEW.channel_id END;
BEGIN
    PERFORM notify_changed('channel', channel);
    PERFORM notify_changed('board_nav', channel_board(channel));
    RETURN NULL;
END $$;

CREATE TRIGGER channel_messages_changed AFTER INSERT OR DELETE ON channel_messages
    FOR EACH ROW EXECUTE FUNCTION channel_messages_changed();

-- A board's channels, spaces and pages, as its side panel lists them.
CREATE FUNCTION board_nav_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM notify_changed('board_nav', OLD.board_id);
    END IF;
    IF TG_OP <> 'DELETE' THEN
        PERFORM notify_changed('board_nav', NEW.board_id);
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER board_channels_changed AFTER INSERT OR UPDATE OR DELETE ON board_channels
    FOR EACH ROW EXECUTE FUNCTION board_nav_changed();

CREATE TRIGGER spaces_added_or_removed AFTER INSERT OR DELETE ON spaces
    FOR EACH ROW EXECUTE FUNCTION board_nav_changed();
CREATE TRIGGER spaces_changed AFTER UPDATE ON spaces
    FOR EACH ROW
    WHEN ((OLD.title, OLD.emoji, OLD.position, OLD.trashed_at, OLD.is_public, OLD.private_to, OLD.kind)
          IS DISTINCT FROM (NEW.title, NEW.emoji, NEW.position, NEW.trashed_at, NEW.is_public, NEW.private_to, NEW.kind))
    EXECUTE FUNCTION board_nav_changed();

-- Pages show in the nav by title and place, so editing a body doesn't count.
CREATE TRIGGER board_pages_added_or_removed AFTER INSERT OR DELETE ON board_pages
    FOR EACH ROW EXECUTE FUNCTION board_nav_changed();
CREATE TRIGGER board_pages_changed AFTER UPDATE ON board_pages
    FOR EACH ROW
    WHEN ((OLD.title, OLD.parent_id, OLD.position, OLD.trashed_at, OLD.space_id)
          IS DISTINCT FROM (NEW.title, NEW.parent_id, NEW.position, NEW.trashed_at, NEW.space_id))
    EXECUTE FUNCTION board_nav_changed();

-- Who's in which voice channel, and muted. The heartbeat's `seen_at`
-- doesn't count; joining again does (it sets `joined_at`).
CREATE FUNCTION voice_presence_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM notify_changed('board_nav', channel_board(OLD.channel_id));
    END IF;
    IF TG_OP <> 'DELETE' THEN
        PERFORM notify_changed('board_nav', channel_board(NEW.channel_id));
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER voice_presence_added_or_removed AFTER INSERT OR DELETE ON voice_presence
    FOR EACH ROW EXECUTE FUNCTION voice_presence_changed();
CREATE TRIGGER voice_presence_changed AFTER UPDATE ON voice_presence
    FOR EACH ROW
    WHEN ((OLD.channel_id, OLD.muted, OLD.joined_at) IS DISTINCT FROM (NEW.channel_id, NEW.muted, NEW.joined_at))
    EXECUTE FUNCTION voice_presence_changed();

-- A space's contents: a todo board's work items, an app's data.
CREATE FUNCTION space_contents_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM notify_changed('space', OLD.space_id);
    END IF;
    IF TG_OP <> 'DELETE' THEN
        PERFORM notify_changed('space', NEW.space_id);
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER work_items_changed AFTER INSERT OR UPDATE OR DELETE ON work_items
    FOR EACH ROW EXECUTE FUNCTION space_contents_changed();
CREATE TRIGGER space_app_data_changed AFTER INSERT OR UPDATE OR DELETE ON space_app_data
    FOR EACH ROW EXECUTE FUNCTION space_contents_changed();

-- A direct message: the conversation, and everyone else's unread count.
CREATE FUNCTION messages_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM notify_changed('conversation', NEW.conversation_id);
    PERFORM notify_changed('inbox', user_id)
       FROM conversation_members
      WHERE conversation_id = NEW.conversation_id AND user_id <> NEW.sender_id;
    RETURN NULL;
END $$;

CREATE TRIGGER messages_changed AFTER INSERT ON messages
    FOR EACH ROW EXECUTE FUNCTION messages_changed();

-- A user's badge counts: conversations read, requests answered, notices,
-- friend requests.
CREATE FUNCTION inbox_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM notify_changed('inbox', OLD.user_id);
    END IF;
    IF TG_OP <> 'DELETE' THEN
        PERFORM notify_changed('inbox', NEW.user_id);
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER conversation_members_changed AFTER INSERT OR UPDATE OR DELETE ON conversation_members
    FOR EACH ROW EXECUTE FUNCTION inbox_changed();
CREATE TRIGGER notifications_changed AFTER INSERT OR UPDATE OR DELETE ON notifications
    FOR EACH ROW EXECUTE FUNCTION inbox_changed();

CREATE FUNCTION friendships_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    pair friendships := CASE TG_OP WHEN 'DELETE' THEN OLD ELSE NEW END;
BEGIN
    PERFORM notify_changed('inbox', pair.user_low);
    PERFORM notify_changed('inbox', pair.user_high);
    RETURN NULL;
END $$;

CREATE TRIGGER friendships_changed AFTER INSERT OR UPDATE OR DELETE ON friendships
    FOR EACH ROW EXECUTE FUNCTION friendships_changed();
