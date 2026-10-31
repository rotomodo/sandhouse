-- LaTeX spaces (models::space::SpaceKind::Latex): research papers written
-- in LaTeX together, each compiled to a PDF beside it. On its own, since a
-- new enum value can't be used in the transaction that adds it; the tables
-- are in 20261111000002.
ALTER TYPE space_kind ADD VALUE 'latex';
