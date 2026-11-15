-- Which device someone is in a voice channel from. `session` is the app or
-- tab that joined (made fresh each time it starts): only it checks in or
-- leaves, so joining from another device moves you there instead of two
-- devices fighting over one row. `device` is what the others show it as
-- ("Mac app", "Chrome on Windows"): where to "Connect from this device"
-- from. Rows from before have neither, and run out within the timeout.
ALTER TABLE voice_presence
    ADD COLUMN session UUID,
    ADD COLUMN device  TEXT NOT NULL DEFAULT '';

-- Moving to another device is news to the board too: the side panel says
-- where you're connected from.
DROP TRIGGER voice_presence_changed ON voice_presence;
CREATE TRIGGER voice_presence_changed AFTER UPDATE ON voice_presence
    FOR EACH ROW
    WHEN ((OLD.channel_id, OLD.muted, OLD.joined_at, OLD.session, OLD.device)
          IS DISTINCT FROM (NEW.channel_id, NEW.muted, NEW.joined_at, NEW.session, NEW.device))
    EXECUTE FUNCTION voice_presence_changed();
