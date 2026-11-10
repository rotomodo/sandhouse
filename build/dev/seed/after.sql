-- Dev seed, last part: what points into the documents in files/, so it
-- runs after they're made (backend::seed). Like seed.sql, it runs on every
-- start and skips what exists.
--
-- A card's id is the one in its deck's file (files/…/study/<deck>.sdek).

-- Wikis open on their home pages: the puzzle board's How to play, and the
-- showcase board's Field guide.
UPDATE spaces SET home_page_id = v.page
FROM (VALUES ('5eed000c-0000-4000-8000-000000000003'::uuid, '5eed000a-0000-4000-8000-000000000006'::uuid),
             ('5eed000c-0000-4000-8000-000000000012'::uuid, '5eed000a-0000-4000-8000-000000000031'::uuid)) AS v (space, page)
WHERE spaces.id = v.space AND spaces.home_page_id IS NULL;

-- priya, partway through Godot 4 basics: Node learned, Scene and Signal
-- waiting, _ready() missed and due again now, the rest not seen yet.
INSERT INTO deck_progress (user_id, deck_id, card_id, box, due_at, reviews, lapses, last_reviewed_at)
SELECT '5eed0000-0000-4000-8000-000000000003', '5eed0011-0000-4000-8000-000000000001', v.card, v.box, v.due_at,
       v.reviews, v.lapses, now() - interval '5 hours'
FROM (VALUES
    ('tf4dryls', 5, now() + interval '30 days', 5, 0),  -- Node
    ('426bljr7', 3, now() + interval '5 days', 3, 0),   -- Scene
    ('inhgv2dj', 2, now() + interval '2 days', 2, 1),   -- Signal
    ('m3qcwt4z', 1, now() - interval '5 hours', 2, 1)   -- _ready()
) AS v (card, box, due_at, reviews, lapses)
ON CONFLICT DO NOTHING;

-- Her scores: a quick quiz from the cards, then maya's saved one.
INSERT INTO quiz_attempts (id, deck_id, quiz_id, user_id, correct, total, created_at) VALUES
    ('5eed0011-0000-4000-8000-000000000101', '5eed0011-0000-4000-8000-000000000001', NULL,
     '5eed0000-0000-4000-8000-000000000003', 6, 8, now() - interval '4 hours'),
    ('5eed0011-0000-4000-8000-000000000102', '5eed0011-0000-4000-8000-000000000001', '5eed0011-0000-4000-8000-000000000201',
     '5eed0000-0000-4000-8000-000000000003', 2, 3, now() - interval '3 hours')
ON CONFLICT DO NOTHING;

-- The showcase board: every real account (not 5eed…, not a guest) partway
-- through Reef species ID and Ocean chemistry.
INSERT INTO deck_progress (user_id, deck_id, card_id, box, due_at, reviews, lapses, last_reviewed_at)
SELECT u.id, v.deck, v.card, v.box, v.due_at, v.reviews, v.lapses, now() - interval '20 hours'
FROM users u
CROSS JOIN (VALUES
    ('5eed0011-0000-4000-8000-000000000011'::uuid, 'ugtbyxjk', 5, now() + interval '24 days', 5, 0),     -- Brain coral
    ('5eed0011-0000-4000-8000-000000000011'::uuid, 'fj6yly5q', 4, now() + interval '9 days', 4, 0),      -- Staghorn coral
    ('5eed0011-0000-4000-8000-000000000011'::uuid, 'rtcqtbxs', 4, now() + interval '7 days', 4, 1),      -- Zooxanthellae
    ('5eed0011-0000-4000-8000-000000000011'::uuid, '66boftte', 3, now() + interval '3 days', 3, 0),      -- Parrotfish
    ('5eed0011-0000-4000-8000-000000000011'::uuid, 'mysptexv', 2, now() + interval '1 day', 2, 1),       -- Butterflyfish
    ('5eed0011-0000-4000-8000-000000000011'::uuid, 'ejpq73ja', 1, now() - interval '2 hours', 2, 1),     -- Clownfish
    ('5eed0011-0000-4000-8000-000000000011'::uuid, 'nv267qpg', 1, now() - interval '1 hour', 1, 1),      -- Crown-of-thorns starfish
    ('5eed0011-0000-4000-8000-000000000011'::uuid, 'jwpk6vj2', 2, now() - interval '30 minutes', 2, 0),  -- Giant clam
    ('5eed0011-0000-4000-8000-000000000012'::uuid, 'w5ordun4', 3, now() + interval '4 days', 3, 0),      -- pH of the ocean
    ('5eed0011-0000-4000-8000-000000000012'::uuid, 'iltcb322', 2, now() + interval '2 days', 2, 0)       -- CO2 in seawater
) AS v (deck, card, box, due_at, reviews, lapses)
WHERE u.id::text NOT LIKE '5eed%' AND NOT u.is_guest
ON CONFLICT DO NOTHING;

-- priya and sam through every card of Reef species ID too, for the deck's
-- Progress page.
INSERT INTO deck_progress (user_id, deck_id, card_id, box, due_at, reviews, lapses, last_reviewed_at)
SELECT v.user_id, d.id, card, v.box, now() + interval '3 days', v.box, 0, now() - interval '1 day'
FROM (VALUES ('5eed0000-0000-4000-8000-000000000003'::uuid, 4), ('5eed0000-0000-4000-8000-000000000005'::uuid, 2)) AS v (user_id, box)
CROSS JOIN space_docs d
CROSS JOIN unnest(d.item_ids) AS card
WHERE d.id = '5eed0011-0000-4000-8000-000000000011'
ON CONFLICT DO NOTHING;

-- Their scores on its practice quiz.
INSERT INTO quiz_attempts (id, deck_id, quiz_id, user_id, correct, total, created_at) VALUES
    ('5eed0011-0000-4000-8000-000000000111', '5eed0011-0000-4000-8000-000000000011', '5eed0011-0000-4000-8000-000000000211',
     '5eed0000-0000-4000-8000-000000000005', 3, 4, now() - interval '3 days'),
    ('5eed0011-0000-4000-8000-000000000112', '5eed0011-0000-4000-8000-000000000011', '5eed0011-0000-4000-8000-000000000211',
     '5eed0000-0000-4000-8000-000000000003', 4, 4, now() - interval '2 days')
ON CONFLICT DO NOTHING;
