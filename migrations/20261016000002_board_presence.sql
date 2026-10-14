-- When each member's browser last checked in while they had the board open,
-- for the faces along the top of a board: who's around right now. The side
-- panel's poll is the check-in (see api::boards::board_nav), so this is
-- refreshed every few seconds and counts as "active" only for a short while
-- (ACTIVE_TIMEOUT_SECS in models::board).
ALTER TABLE board_members ADD COLUMN last_seen_at TIMESTAMPTZ;
