-- `boards.show_meetings` now turns meetings on for the board as a whole:
-- the Meetings link in the side panel as well as the overview's "Coming
-- up" card. It stays off for new boards. Boards that already have
-- meetings keep them in sight.
UPDATE boards b
SET show_meetings = true
WHERE NOT b.show_meetings
  AND EXISTS (SELECT 1 FROM board_meetings m WHERE m.board_id = b.id);
