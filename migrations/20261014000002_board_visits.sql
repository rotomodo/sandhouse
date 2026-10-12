-- When each member last opened a board, so the Boards side of the app (and
-- `/` for anyone on a board) opens on the one they were last in.
ALTER TABLE board_members ADD COLUMN last_visited_at TIMESTAMPTZ;
