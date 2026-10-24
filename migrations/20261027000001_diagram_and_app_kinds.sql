-- Two more kinds of space (models::space):
--   diagram  boxes and arrows drawn on a canvas, draw.io style (diagrams,
--            next migration)
--   app      a small web app the board writes itself, run sandboxed in
--            the space (space_apps and space_app_data, next migration)
--
-- On their own: a value added to an enum can't be used in the transaction
-- that adds it.
ALTER TYPE space_kind ADD VALUE IF NOT EXISTS 'diagram';
ALTER TYPE space_kind ADD VALUE IF NOT EXISTS 'app';
