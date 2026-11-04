-- Notifications outside the app (backend::push): the iOS app's pushes, and
-- the desktop apps' system notifications.

-- The iOS devices to push to: one row per device, for whoever last signed
-- in on it. Tied to that sign-in's session, so signing out (which deletes
-- the session) stops the pushes, and so does the session expiring.
CREATE TABLE push_devices (
    -- APNs' device token, in hex.
    token        TEXT        PRIMARY KEY,
    user_id      UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    session_hash BYTEA       NOT NULL REFERENCES sessions (token_hash) ON DELETE CASCADE,
    -- A development build's token, which only APNs' sandbox takes.
    sandbox      BOOLEAN     NOT NULL DEFAULT false,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX push_devices_user_id_idx ON push_devices (user_id);
CREATE INDEX push_devices_session_hash_idx ON push_devices (session_hash);

-- What's worth telling someone about, one row per person to tell: filled by
-- the triggers below as messages, notices and friend requests arrive, so no
-- code path that makes one can forget. The push job sends each to the
-- person's iOS devices (`pushed_at`); the desktop apps read the latest
-- (`api::push::recent`). Pruned after a few days.
CREATE TABLE push_notices (
    id              BIGSERIAL   PRIMARY KEY,
    user_id         UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    message_id      UUID        REFERENCES messages (id) ON DELETE CASCADE,
    notification_id UUID        REFERENCES notifications (id) ON DELETE CASCADE,
    -- A friend request: who asked.
    friend_id       UUID        REFERENCES users (id) ON DELETE CASCADE,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Sent to APNs, or found not worth sending (read already, no devices).
    pushed_at       TIMESTAMPTZ,
    CHECK (num_nonnulls(message_id, notification_id, friend_id) = 1)
);

CREATE INDEX push_notices_user_id_idx ON push_notices (user_id, id);
CREATE INDEX push_notices_unpushed_idx ON push_notices (id) WHERE pushed_at IS NULL;
CREATE INDEX push_notices_created_at_idx ON push_notices (created_at);

-- Each wakes the push job (LISTEN push_notices), which also looks every
-- half minute in case it missed one.
CREATE FUNCTION push_message() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO push_notices (user_id, message_id)
    SELECT user_id, NEW.id
      FROM conversation_members
     WHERE conversation_id = NEW.conversation_id
       AND user_id <> NEW.sender_id
       -- A declined request stays quiet.
       AND declined_at IS NULL;
    PERFORM pg_notify('push_notices', '');
    RETURN NULL;
END $$;

CREATE TRIGGER push_message AFTER INSERT ON messages
    FOR EACH ROW EXECUTE FUNCTION push_message();

CREATE FUNCTION push_notification() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO push_notices (user_id, notification_id) VALUES (NEW.user_id, NEW.id);
    PERFORM pg_notify('push_notices', '');
    RETURN NULL;
END $$;

CREATE TRIGGER push_notification AFTER INSERT ON notifications
    FOR EACH ROW EXECUTE FUNCTION push_notification();

CREATE FUNCTION push_friend_request() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.accepted_at IS NULL THEN
        INSERT INTO push_notices (user_id, friend_id)
        VALUES (CASE WHEN NEW.requested_by = NEW.user_low THEN NEW.user_high ELSE NEW.user_low END, NEW.requested_by);
        PERFORM pg_notify('push_notices', '');
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER push_friend_request AFTER INSERT ON friendships
    FOR EACH ROW EXECUTE FUNCTION push_friend_request();
