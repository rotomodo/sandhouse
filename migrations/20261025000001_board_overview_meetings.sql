-- Whether the board's overview shows the "Coming up" card of meetings.
-- Off unless the owner or an admin turns it on in the board's settings:
-- the meetings page is always one click away in the side panel.
ALTER TABLE boards ADD COLUMN show_meetings BOOLEAN NOT NULL DEFAULT false;
