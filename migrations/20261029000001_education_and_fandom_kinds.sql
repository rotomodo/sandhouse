-- Educational and fandom posts, both offered (see PostKind::OFFERED).
-- BEFORE keeps the enum's order matching PostKind.
--
-- A new enum value can't be used in the transaction that adds it; nothing
-- here does.
ALTER TYPE post_kind ADD VALUE IF NOT EXISTS 'education' BEFORE 'research';
ALTER TYPE post_kind ADD VALUE IF NOT EXISTS 'fandom' BEFORE 'contract';
