-- Where in each board its member was last: the path of the channel, space
-- or page they had open (`/boards/<board>/c/<channel>`). `/` and the Boards
-- switch open there rather than on the board's overview, so coming back
-- picks up where you left off. NULL until they open something in it.
ALTER TABLE board_members
    ADD COLUMN last_place TEXT CHECK (char_length(last_place) <= 300);
