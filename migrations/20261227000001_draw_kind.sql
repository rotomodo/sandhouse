-- Draw spaces (models::space::SpaceKind::Draw): freehand sketches, each a
-- space document (`space_docs.kind` 'sketch', models::sketch), so there are
-- no tables of their own. On its own, since a new enum value can't be used
-- in the transaction that adds it.
ALTER TYPE space_kind ADD VALUE IF NOT EXISTS 'draw' BEFORE 'slides';
