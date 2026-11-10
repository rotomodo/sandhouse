-- Dev-only example data: users (with bios and links), posts, comments,
-- likes, responses, direct chats (two from accepted responses, one message
-- request), friendships and boards, with what's inside two of them:
-- channels and their messages, project spaces (a todo board, pages and a
-- public wiki) and what's in them, with some page history, and meetings.
-- Last, a showcase board for screenshots (a marine biology study group)
-- with every kind of space filled and meetings on, which every real
-- account joins.
--
-- Not a migration: sqlx would record it in _sqlx_migrations, the app's
-- embedded migrator (which only knows migrations/) would then refuse to
-- start, and every edit here would break its checksum. Instead the dev
-- entrypoint runs it after `sqlx migrate run` on every start. That's safe
-- because every row has a fixed id and inserts skip rows that exist, so edit
-- freely; to see an edit to an existing row, delete the row (or the whole
-- database volume) first.
--
-- Run by hand (piped in, since the container's mounted copy can lag behind
-- edits that replace the file, like `sed -i`, until it restarts):
--   docker exec -i ant_dev_app sh -c 'psql "$DATABASE_URL" -v ON_ERROR_STOP=1' < build/dev/seed.sql
--
-- Ids are fixed so they're recognisable, and grouped by table:
--   users 5eed0000-…, posts 5eed0001-…, responses 5eed0002-…,
--   comments 5eed0003-…, direct chats 5eed0004-…, their messages 5eed0005-…,
--   boards 5eed0006-…, channels 5eed0007-…, channel messages 5eed0008-…,
--   work items 5eed0009-…, board pages 5eed000a-…, notifications 5eed000b-…,
--   spaces 5eed000c-…, page revisions 5eed000d-…, meetings 5eed0013-…
-- Times are relative to the first run, so the data looks recent.
--
-- The seeded users have no linked Google identity and can't sign in; they're
-- there to fill the pages you browse as yourself.

BEGIN;

INSERT INTO users (id, username, email, bio, social_links, created_at) VALUES
    ('5eed0000-0000-4000-8000-000000000001', 'maya',  'maya@ant.test',
     'Makes small strange games in Godot. Happiest with a co-op idea and someone to argue level design with.',
     '{"https://github.com/maya-makes","https://maya-makes.itch.io"}', now() - interval '40 days'),
    ('5eed0000-0000-4000-8000-000000000002', 'jonah', 'jonah@ant.test',
     'Senior in civil engineering. Buses, open data and charts that city folks can read.',
     '{"https://www.linkedin.com/in/jonah-transit"}', now() - interval '35 days'),
    ('5eed0000-0000-4000-8000-000000000003', 'priya', 'priya@ant.test',
     'Builds offline-first apps. Looking for people who care about the boring parts done well.',
     '{"https://github.com/priya-builds","https://www.linkedin.com/in/priya-builds","https://priya.example/notes"}',
     now() - interval '30 days'),
    ('5eed0000-0000-4000-8000-000000000004', 'leo',   'leo@ant.test',   NULL,
     '{"https://soundcloud.com/leo-field"}', now() - interval '25 days'),
    ('5eed0000-0000-4000-8000-000000000005', 'sam',   'sam@ant.test',   NULL, '{}', now() - interval '20 days'),
    -- Hasn't picked a username: shows as "someone".
    ('5eed0000-0000-4000-8000-000000000006', NULL,    'quiet@ant.test', NULL, '{}', now() - interval '10 days')
ON CONFLICT DO NOTHING;

-- The sites those links point at, as saving a profile would list them (see
-- db::users::set_profile). Icons are looked up on first view.
-- priya.example has none, so it shows the generic link icon.
INSERT INTO link_sites (domain) VALUES
    ('github.com'), ('maya-makes.itch.io'), ('linkedin.com'), ('priya.example'), ('soundcloud.com')
ON CONFLICT DO NOTHING;

-- Find people profiles (models::matching), so Find people has people in
-- it. Sam has none, so isn't listed.
INSERT INTO user_match_profiles
    (user_id, member, school, major, grad_year, works_on, good_at, utc_offset) VALUES
    ('5eed0000-0000-4000-8000-000000000001', 'builder', '', 'Game design', NULL,
     'A co-op puzzle game for two, and finding someone to market it',
     'Godot, level design and front-end code', -300),
    ('5eed0000-0000-4000-8000-000000000002', 'student', 'University of Michigan', 'Civil engineering', 2027,
     'A model that predicts transit delays, maybe a startup after graduation',
     'Research, data analysis and transport planning', -300),
    ('5eed0000-0000-4000-8000-000000000003', 'founder', '', '', NULL,
     'A mobile app for neighbourhood tool sharing',
     'Back-end and mobile engineering, and video editing', -480),
    ('5eed0000-0000-4000-8000-000000000004', 'student', 'UCLA', 'Business', 2028,
     'Something for my portfolio: a consumer app with real users',
     'Marketing, social media and writing', -480)
-- Fills in profiles from before the two questions (their answers empty);
-- leaves any that were answered since alone.
ON CONFLICT (user_id) DO UPDATE SET works_on = EXCLUDED.works_on, good_at = EXCLUDED.good_at
WHERE user_match_profiles.works_on = '';

-- How they said they'd use SandHouse (the first /welcome question).
INSERT INTO user_interests (user_id, intent) VALUES
    ('5eed0000-0000-4000-8000-000000000001', 'find_people'),
    ('5eed0000-0000-4000-8000-000000000002', 'find_people'),
    ('5eed0000-0000-4000-8000-000000000003', 'find_people'),
    ('5eed0000-0000-4000-8000-000000000004', 'find_people')
ON CONFLICT (user_id) DO UPDATE SET intent = EXCLUDED.intent WHERE user_interests.intent IS NULL;

INSERT INTO posts (id, author_id, kind, status, title, body, looking_for, image_url, created_at, updated_at) VALUES
    ('5eed0001-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001', 'game', 'open',
     'Co-op puzzle game for two',
     'Small asymmetric puzzler: one player sees the room, the other sees the rules. The prototype plays well '
     'in Godot and friends keep asking for "one more level". I need someone who enjoys pixel art to give it '
     'a look, and ideally a second brain for level design.',
     '{"Pixel art","Game design"}', NULL,
     now() - interval '2 days', now() - interval '2 days'),
    ('5eed0001-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000002', 'school', 'open',
     'Senior capstone: transit delay model',
     'Predicting bus bunching from open GTFS-realtime feeds for my senior capstone. The data is cleaned and '
     'I have a baseline gradient-boosted model. Looking for a second pair of hands on modelling and on '
     'making the results readable for the city transit folks.',
     '{"Python","ML","Data viz"}', NULL,
     now() - interval '5 days', now() - interval '5 days'),
    ('5eed0001-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003', 'startup', 'open',
     'Local-first invoicing for freelancers',
     'Invoicing app for freelancers that works offline and syncs when it can. A small group of friends use '
     'it every month; I want a design-minded collaborator to rework onboarding and the invoice editor with me.',
     '{"Design","Frontend"}', 'https://picsum.photos/seed/ant-invoicing/1200/630',
     now() - interval '1 day', now() - interval '1 day'),
    ('5eed0001-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000004', 'passion', 'open',
     'Field recording archive',
     'Mapping a year of city soundscapes: one recording a week from the same twelve corners. I have the '
     'recordings and a rough map; I need someone who enjoys audio tooling to build the playback and '
     'comparison views.',
     '{"Rust","Audio","Maps"}', 'https://picsum.photos/seed/ant-field-recording/1200/630',
     now() - interval '8 days', now() - interval '8 days'),
    ('5eed0001-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000005', 'art', 'open',
     'Zine about neighbourhood corner shops',
     'Twenty-four pages of drawings and short interviews with the people who run corner shops around here. '
     'The drawings are half done. Looking for a writer who likes talking to strangers.',
     '{"Writing","Interviews"}', NULL,
     now() - interval '3 days', now() - interval '3 days'),
    -- Closed: out of browse, still on leo's profile.
    ('5eed0001-0000-4000-8000-000000000006', '5eed0000-0000-4000-8000-000000000004', 'music', 'closed',
     'EP needs a mixer',
     'Four tracks recorded at home, ambient-ish with field recordings layered in. Looking for someone who '
     'enjoys mixing and can explain what they changed and why.',
     '{"Mixing","Mastering"}', NULL,
     now() - interval '20 days', now() - interval '6 days'),
    ('5eed0001-0000-4000-8000-000000000007', '5eed0000-0000-4000-8000-000000000003', 'contract', 'open',
     'Two-week Flutter contract',
     'Paid, fixed scope: finish the mobile companion app for the invoicing product (receipt capture and '
     'sync status). Designs are done; the API exists.',
     '{"Flutter","Mobile"}', NULL,
     now() - interval '6 hours', now() - interval '6 hours'),
    ('5eed0001-0000-4000-8000-000000000008', '5eed0000-0000-4000-8000-000000000005', 'travel', 'open',
     'Cycle the Danube, source to sea',
     'Roughly 2,800 km over ten weeks next summer, camping most nights. I have done a couple of week-long '
     'tours but never anything this long, and I would rather do it with someone who wants to plan the route '
     'properly and keep a shared journal of it.',
     '{"Bike touring","Route planning","Photography"}', 'https://picsum.photos/seed/ant-danube/1200/630',
     now() - interval '4 hours', now() - interval '4 hours'),
    ('5eed0001-0000-4000-8000-000000000009', '5eed0000-0000-4000-8000-000000000002', 'research', 'open',
     'Open replication of a sleep and memory study',
     'A widely cited result about naps and memory consolidation has never been replicated with a '
     'preregistered design. I have drafted the protocol and have a lab willing to host it; I am looking for '
     'a co-author with stats chops and someone to help recruit participants.',
     '{"Statistics","Study design","Writing"}', NULL,
     now() - interval '30 hours', now() - interval '30 hours')
ON CONFLICT DO NOTHING;

INSERT INTO post_comments (id, post_id, author_id, body, created_at, updated_at) VALUES
    ('5eed0003-0000-4000-8000-000000000001', '5eed0001-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000002',
     'The one-sees-the-room idea is great. Is it local co-op or online?',
     now() - interval '47 hours', now() - interval '47 hours'),
    ('5eed0003-0000-4000-8000-000000000002', '5eed0001-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     'Online for now, local split-screen is on the list.',
     now() - interval '46 hours', now() - interval '46 hours'),
    ('5eed0003-0000-4000-8000-000000000003', '5eed0001-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000004',
     'Our city publishes GTFS-realtime too, happy to share a scraper if it helps.',
     now() - interval '4 days', now() - interval '4 days'),
    ('5eed0003-0000-4000-8000-000000000004', '5eed0001-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000005',
     'Would love to draw the twelve corners for the map.',
     now() - interval '7 days', now() - interval '7 days'),
    ('5eed0003-0000-4000-8000-000000000005', '5eed0001-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000006',
     'Following this one.',
     now() - interval '6 days', now() - interval '6 days')
ON CONFLICT DO NOTHING;

INSERT INTO post_likes (post_id, user_id, created_at) VALUES
    ('5eed0001-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000002', now() - interval '47 hours'),
    ('5eed0001-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003', now() - interval '40 hours'),
    ('5eed0001-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000005', now() - interval '30 hours'),
    ('5eed0001-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000004', now() - interval '4 days'),
    ('5eed0001-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000001', now() - interval '20 hours'),
    ('5eed0001-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000005', now() - interval '7 days'),
    ('5eed0001-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000006', now() - interval '6 days'),
    ('5eed0001-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000001', now() - interval '5 days'),
    ('5eed0001-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000002', now() - interval '2 days')
ON CONFLICT DO NOTHING;

-- One of each state: pending with and without attachments, accepted (each
-- has a conversation below), declined.
INSERT INTO post_responses (id, post_id, responder_id, message, attachment_url, status, created_at, updated_at) VALUES
    ('5eed0002-0000-4000-8000-000000000001', '5eed0001-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000005',
     'I do pixel art for fun and would love a game to aim it at. A few sprites and tilesets attached.',
     'https://picsum.photos/seed/ant-sam-pixels/800/600', 'pending',
     now() - interval '36 hours', now() - interval '36 hours'),
    ('5eed0002-0000-4000-8000-000000000002', '5eed0001-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000004',
     'Not an artist, but I could do the sound design if that is ever on the list.',
     NULL, 'pending',
     now() - interval '30 hours', now() - interval '30 hours'),
    ('5eed0002-0000-4000-8000-000000000003', '5eed0001-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000001',
     'Product designer by day. I redid onboarding for a budgeting app last year; case study attached.',
     'https://picsum.photos/seed/ant-maya-case-study/800/600', 'accepted',
     now() - interval '22 hours', now() - interval '18 hours'),
    ('5eed0002-0000-4000-8000-000000000004', '5eed0001-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000002',
     'I can help with the frontend, mostly React though.',
     NULL, 'declined',
     now() - interval '21 hours', now() - interval '17 hours'),
    ('5eed0002-0000-4000-8000-000000000005', '5eed0001-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000003',
     'I have built a couple of map-heavy apps in Rust and would enjoy an audio one.',
     NULL, 'pending',
     now() - interval '6 days', now() - interval '6 days'),
    ('5eed0002-0000-4000-8000-000000000006', '5eed0001-0000-4000-8000-000000000006', '5eed0000-0000-4000-8000-000000000001',
     'I mix my own band''s stuff and would love to hear these.',
     NULL, 'accepted',
     now() - interval '15 days', now() - interval '14 days'),
    ('5eed0002-0000-4000-8000-000000000007', '5eed0001-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000006',
     'Stats minor, could help with the modelling.',
     NULL, 'pending',
     now() - interval '3 days', now() - interval '3 days')
ON CONFLICT DO NOTHING;

-- Direct chats (channels on no board): the two the accepted responses
-- opened, priya and maya about the invoicing app, leo and maya about the
-- EP; and a message request. direct_key is built the way
-- db::direct::find_or_create builds it.
INSERT INTO board_channels (id, board_id, kind, name, members_only, is_chat, created_by, direct_key, post_id, created_at)
SELECT c.id::uuid, NULL, 'text', '', true, true, c.a::uuid,
       least(c.a::uuid, c.b::uuid)::text || ':' || greatest(c.a::uuid, c.b::uuid)::text,
       c.post_id::uuid, now() - c.age
FROM (VALUES
    ('5eed0004-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000001',
     '5eed0001-0000-4000-8000-000000000003', interval '18 hours'),
    ('5eed0004-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000001',
     '5eed0001-0000-4000-8000-000000000006', interval '14 days'),
    -- A message request: sam wrote to maya, who isn't a friend.
    ('5eed0004-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000001',
     NULL, interval '5 hours')
) AS c (id, a, b, post_id, age)
ON CONFLICT DO NOTHING;

-- Both sides accepted the response chats; sam's request to maya is
-- accepted only on sam's side, so it's in maya's Requests.
INSERT INTO channel_members (channel_id, user_id, added_at, accepted_at) VALUES
    ('5eed0004-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003', now() - interval '18 hours', now() - interval '18 hours'),
    ('5eed0004-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001', now() - interval '18 hours', now() - interval '18 hours'),
    ('5eed0004-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000004', now() - interval '14 days', now() - interval '14 days'),
    ('5eed0004-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000001', now() - interval '14 days', now() - interval '14 days'),
    ('5eed0004-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000005', now() - interval '5 hours', now() - interval '5 hours'),
    ('5eed0004-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000001', now() - interval '5 hours', NULL)
ON CONFLICT DO NOTHING;

INSERT INTO channel_messages (id, channel_id, author_id, body, created_at)
SELECT m.id::uuid, m.chat::uuid, m.author::uuid, m.body, m.at
FROM (VALUES
    ('5eed0005-0000-4000-8000-000000000001', '5eed0004-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003',
     'Loved the case study. Want to do a short call this week?', now() - interval '18 hours'),
    ('5eed0005-0000-4000-8000-000000000002', '5eed0004-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     'Sure! Thursday evening works for me.', now() - interval '16 hours'),
    ('5eed0005-0000-4000-8000-000000000003', '5eed0004-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003',
     'Thursday at 7 then. I''ll send over the current onboarding flow before.', now() - interval '15 hours'),
    ('5eed0005-0000-4000-8000-000000000004', '5eed0004-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003',
     'Here it is: five screens, the third one is where people drop off.', now() - interval '2 hours'),
    ('5eed0005-0000-4000-8000-000000000005', '5eed0004-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000004',
     'Stems are in the shared folder. Track two is the messy one.', now() - interval '14 days'),
    ('5eed0005-0000-4000-8000-000000000006', '5eed0004-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000001',
     'First pass on all four is up. Pulled the field recordings back a bit on two.', now() - interval '9 days'),
    ('5eed0005-0000-4000-8000-000000000007', '5eed0004-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000004',
     'These sound great. Closing the post, thank you!', now() - interval '6 days'),
    ('5eed0005-0000-4000-8000-000000000008', '5eed0004-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000005',
     'Hi Maya! I play a lot of co-op puzzlers and would happily playtest yours. I can also do some level design if you''re still looking.',
     now() - interval '5 hours')
) AS m (id, chat, author, body, at)
ON CONFLICT DO NOTHING;

-- Maya hasn't read priya's latest message, so her inbox shows one unread.
INSERT INTO channel_reads (user_id, channel_id, read_at) VALUES
    ('5eed0000-0000-4000-8000-000000000003', '5eed0004-0000-4000-8000-000000000001', now() - interval '2 hours'),
    ('5eed0000-0000-4000-8000-000000000001', '5eed0004-0000-4000-8000-000000000001', now() - interval '15 hours'),
    ('5eed0000-0000-4000-8000-000000000004', '5eed0004-0000-4000-8000-000000000002', now() - interval '6 days'),
    ('5eed0000-0000-4000-8000-000000000001', '5eed0004-0000-4000-8000-000000000002', now() - interval '6 days'),
    ('5eed0000-0000-4000-8000-000000000005', '5eed0004-0000-4000-8000-000000000003', now() - interval '5 hours')
ON CONFLICT DO NOTHING;

-- Maya is friends with priya and leo, and jonah has asked her. Pairs go
-- lower id first, as db::friends keys them.
INSERT INTO friendships (user_low, user_high, requested_by, created_at, accepted_at) VALUES
    ('5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003',
     now() - interval '20 days', now() - interval '19 days'),
    ('5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000001',
     now() - interval '13 days', now() - interval '13 days'),
    ('5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000002',
     now() - interval '1 day', NULL)
ON CONFLICT DO NOTHING;

-- Boards for three of the posts, as posting with "Create a board" makes
-- them (named after the post, owner as first member). Maya's has priya on
-- it and two people asking to join; maya is on jonah's. Leo's post has
-- none, to show a post without one.
INSERT INTO boards (id, owner_id, name, created_at, updated_at) VALUES
    ('5eed0006-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     'Co-op puzzle game for two', now() - interval '2 days', now() - interval '2 days'),
    ('5eed0006-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000002',
     'Senior capstone: transit delay model', now() - interval '6 days', now() - interval '6 days'),
    ('5eed0006-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003',
     'Local-first invoicing for freelancers', now() - interval '3 days', now() - interval '3 days')
ON CONFLICT DO NOTHING;

-- Owners as owners; priya an editor on maya's board, maya a collaborator
-- (what people who join start as) on jonah's. Those asking to join get
-- the board's default when they're let in.
INSERT INTO board_members (board_id, user_id, role, requested_at, joined_at) VALUES
    ('5eed0006-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001', 'owner', now() - interval '2 days', now() - interval '2 days'),
    ('5eed0006-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003', 'editor', now() - interval '40 hours', now() - interval '36 hours'),
    ('5eed0006-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000005', 'collaborator', now() - interval '5 hours', NULL),
    ('5eed0006-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000002', 'collaborator', now() - interval '2 hours', NULL),
    ('5eed0006-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000002', 'owner', now() - interval '6 days', now() - interval '6 days'),
    ('5eed0006-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000001', 'collaborator', now() - interval '4 days', now() - interval '4 days'),
    ('5eed0006-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003', 'owner', now() - interval '3 days', now() - interval '3 days')
ON CONFLICT DO NOTHING;

-- A role of maya's board's own, for the settings page's Roles tab: people
-- who try builds and file what they find, but can't delete anything.
INSERT INTO board_custom_roles (id, board_id, name, description, permissions) VALUES
    ('5eed0006-0001-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', 'Playtester',
     'Tries builds and files what they find as work items.', ARRAY['content.edit', 'mcp.read'])
ON CONFLICT DO NOTHING;

-- An update rather than a column in the posts insert above, so existing dev
-- databases (whose posts that insert skips) get the links too.
UPDATE posts p SET board_id = b.board_id
FROM (VALUES
    ('5eed0001-0000-4000-8000-000000000001'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid),
    ('5eed0001-0000-4000-8000-000000000002'::uuid, '5eed0006-0000-4000-8000-000000000002'::uuid),
    ('5eed0001-0000-4000-8000-000000000003'::uuid, '5eed0006-0000-4000-8000-000000000003'::uuid)
) AS b (post_id, board_id)
WHERE p.id = b.post_id AND p.board_id IS NULL;

-- Inside maya's and jonah's boards. Every board gets #general and a voice
-- channel when it's made, and the migration that added channels gave them
-- to boards that already existed; a fresh database runs that migration
-- before this file, when there are no boards yet. So channels are matched
-- by board and name, not id: added here only if missing, and messages find
-- theirs the same way.
INSERT INTO board_channels (id, board_id, kind, name, created_at)
SELECT v.id, v.board_id, v.kind::channel_kind, v.name, v.created_at
FROM (VALUES
    ('5eed0007-0000-4000-8000-000000000001'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'text', 'general', now() - interval '2 days'),
    ('5eed0007-0000-4000-8000-000000000002'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'voice', 'Lounge', now() - interval '2 days' + interval '1 second'),
    ('5eed0007-0000-4000-8000-000000000003'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'text', 'level-design', now() - interval '30 hours'),
    ('5eed0007-0000-4000-8000-000000000004'::uuid, '5eed0006-0000-4000-8000-000000000002'::uuid, 'text', 'general', now() - interval '6 days'),
    ('5eed0007-0000-4000-8000-000000000005'::uuid, '5eed0006-0000-4000-8000-000000000002'::uuid, 'voice', 'Lounge', now() - interval '6 days' + interval '1 second'),
    ('5eed0007-0000-4000-8000-000000000006'::uuid, '5eed0006-0000-4000-8000-000000000003'::uuid, 'text', 'general', now() - interval '3 days'),
    ('5eed0007-0000-4000-8000-000000000007'::uuid, '5eed0006-0000-4000-8000-000000000003'::uuid, 'voice', 'Lounge', now() - interval '3 days' + interval '1 second')
) AS v (id, board_id, kind, name, created_at)
WHERE NOT EXISTS (SELECT 1 FROM board_channels c WHERE c.board_id = v.board_id AND c.name = v.name)
ON CONFLICT DO NOTHING;

INSERT INTO channel_messages (id, channel_id, author_id, body, created_at)
SELECT v.id, c.id, v.author_id, v.body, v.created_at
FROM (VALUES
    ('5eed0008-0000-4000-8000-000000000001'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'general',
     '5eed0000-0000-4000-8000-000000000001'::uuid, 'Welcome aboard, priya! The work items have what''s next; grab anything.',
     now() - interval '35 hours'),
    ('5eed0008-0000-4000-8000-000000000002'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'general',
     '5eed0000-0000-4000-8000-000000000003'::uuid, 'Thanks! I''ll take the title screen.',
     now() - interval '34 hours'),
    ('5eed0008-0000-4000-8000-000000000003'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'general',
     '5eed0000-0000-4000-8000-000000000003'::uuid, 'Palette question: are we keeping the four-colour limit for the rooms?',
     now() - interval '34 hours' + interval '2 minutes'),
    ('5eed0008-0000-4000-8000-000000000004'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'general',
     '5eed0000-0000-4000-8000-000000000001'::uuid, 'Yes for rooms, the rules screen can have more. It''s in the Art direction page.',
     now() - interval '3 hours'),
    ('5eed0008-0000-4000-8000-000000000005'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'level-design',
     '5eed0000-0000-4000-8000-000000000001'::uuid, 'Level 3 idea: the rules player can see a door the room player can''t.',
     now() - interval '28 hours'),
    ('5eed0008-0000-4000-8000-000000000006'::uuid, '5eed0006-0000-4000-8000-000000000002'::uuid, 'general',
     '5eed0000-0000-4000-8000-000000000002'::uuid, 'Baseline model is up in the repo. Next is the feature list for the bunching labels.',
     now() - interval '3 days')
) AS v (id, board_id, channel, author_id, body, created_at)
JOIN board_channels c ON c.board_id = v.board_id AND c.name = v.channel
ON CONFLICT DO NOTHING;

-- A few reactions, as in Slack and Discord.
INSERT INTO channel_reactions (message_id, user_id, emoji)
SELECT v.message_id, v.user_id, v.emoji
FROM (VALUES
    ('5eed0008-0000-4000-8000-000000000001'::uuid, '5eed0000-0000-4000-8000-000000000003'::uuid, '👋'),
    ('5eed0008-0000-4000-8000-000000000002'::uuid, '5eed0000-0000-4000-8000-000000000001'::uuid, '🎉'),
    ('5eed0008-0000-4000-8000-000000000004'::uuid, '5eed0000-0000-4000-8000-000000000003'::uuid, '👍'),
    ('5eed0008-0000-4000-8000-000000000005'::uuid, '5eed0000-0000-4000-8000-000000000003'::uuid, '🤯')
) AS v (message_id, user_id, emoji)
WHERE EXISTS (SELECT 1 FROM channel_messages m WHERE m.id = v.message_id)
ON CONFLICT DO NOTHING;

-- Project spaces in maya's and jonah's boards: a todo board and pages in
-- each, and on maya's a public wiki. The invoicing board has none, to show
-- a board that's just started. The migration that added spaces gave a
-- Todo and a Pages space to boards that already had work items or pages;
-- a fresh database runs it before this file, when there are none. So, like
-- channels, they're added only if the board has none of that kind, and
-- what goes in them finds its space by board and kind (space_of).
INSERT INTO spaces (id, board_id, kind, title, emoji, is_public, position, created_by, created_at)
SELECT v.id, v.board_id, v.kind::space_kind, v.title, v.emoji, v.is_public, v.position, v.created_by, v.created_at
FROM (VALUES
    ('5eed000c-0000-4000-8000-000000000001'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'todo', 'Todo', NULL, false, 0,
     '5eed0000-0000-4000-8000-000000000001'::uuid, now() - interval '2 days'),
    ('5eed000c-0000-4000-8000-000000000002'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'pages', 'Pages', NULL, false, 1,
     '5eed0000-0000-4000-8000-000000000001'::uuid, now() - interval '2 days'),
    ('5eed000c-0000-4000-8000-000000000003'::uuid, '5eed0006-0000-4000-8000-000000000001'::uuid, 'wiki', 'Player guide', '🧩', true, 2,
     '5eed0000-0000-4000-8000-000000000001'::uuid, now() - interval '20 hours'),
    ('5eed000c-0000-4000-8000-000000000004'::uuid, '5eed0006-0000-4000-8000-000000000002'::uuid, 'todo', 'Todo', NULL, false, 0,
     '5eed0000-0000-4000-8000-000000000002'::uuid, now() - interval '6 days'),
    ('5eed000c-0000-4000-8000-000000000005'::uuid, '5eed0006-0000-4000-8000-000000000002'::uuid, 'pages', 'Pages', NULL, false, 1,
     '5eed0000-0000-4000-8000-000000000002'::uuid, now() - interval '6 days')
) AS v (id, board_id, kind, title, emoji, is_public, position, created_by, created_at)
WHERE NOT EXISTS (SELECT 1 FROM spaces s WHERE s.board_id = v.board_id AND s.kind = v.kind::space_kind)
ON CONFLICT DO NOTHING;

-- The board's first space of a kind, for this file only (pg_temp lasts as
-- long as the session).
CREATE OR REPLACE FUNCTION pg_temp.space_of(board UUID, wanted space_kind) RETURNS UUID
LANGUAGE sql STABLE AS $$
    SELECT id FROM spaces WHERE board_id = board AND kind = wanted
    ORDER BY trashed_at IS NOT NULL, position, created_at LIMIT 1
$$;

INSERT INTO work_items (id, board_id, space_id, number, title, description, state, priority, assignee_id, due_on, created_by, created_at, updated_at) VALUES
    ('5eed0009-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 1,
     'Prototype the two-screen split', 'Room view on one screen, rules on the other. Godot, local co-op first.',
     'done', 'high', '5eed0000-0000-4000-8000-000000000001', NULL, '5eed0000-0000-4000-8000-000000000001',
     now() - interval '2 days', now() - interval '40 hours'),
    ('5eed0009-0000-4000-8000-000000000002', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 2,
     'Draw the title screen', 'Pixel art, **four colours**. See the Art direction page.',
     'in_progress', 'medium', '5eed0000-0000-4000-8000-000000000003', (now() + interval '5 days')::date,
     '5eed0000-0000-4000-8000-000000000001', now() - interval '40 hours', now() - interval '30 hours'),
    ('5eed0009-0000-4000-8000-000000000003', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 3,
     'Level 3: the hidden door', '', 'todo', 'medium', '5eed0000-0000-4000-8000-000000000001', NULL,
     '5eed0000-0000-4000-8000-000000000001', now() - interval '28 hours', now() - interval '28 hours'),
    ('5eed0009-0000-4000-8000-000000000004', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 4,
     'Fix the crash when both players press reset', 'Happens about one time in five. Probably the scene reload racing the input handler.',
     'todo', 'urgent', NULL, (now() - interval '1 day')::date, '5eed0000-0000-4000-8000-000000000003',
     now() - interval '20 hours', now() - interval '20 hours'),
    ('5eed0009-0000-4000-8000-000000000005', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 5,
     'Online co-op', 'Later, if local co-op plays well.', 'backlog', 'low', NULL, NULL,
     '5eed0000-0000-4000-8000-000000000001', now() - interval '10 hours', now() - interval '10 hours'),
    ('5eed0009-0000-4000-8000-000000000006', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 6,
     'Controller support', '', 'cancelled', 'none', NULL, NULL,
     '5eed0000-0000-4000-8000-000000000001', now() - interval '9 hours', now() - interval '8 hours'),
    ('5eed0009-0000-4000-8000-000000000007', '5eed0006-0000-4000-8000-000000000002', pg_temp.space_of('5eed0006-0000-4000-8000-000000000002', 'todo'), 1,
     'Label bunching events in the GTFS feed', '', 'in_progress', 'high', '5eed0000-0000-4000-8000-000000000002', NULL,
     '5eed0000-0000-4000-8000-000000000002', now() - interval '5 days', now() - interval '4 days'),
    ('5eed0009-0000-4000-8000-000000000008', '5eed0006-0000-4000-8000-000000000002', pg_temp.space_of('5eed0006-0000-4000-8000-000000000002', 'todo'), 2,
     'Charts for the transit office', '', 'todo', 'medium', '5eed0000-0000-4000-8000-000000000001', NULL,
     '5eed0000-0000-4000-8000-000000000002', now() - interval '4 days', now() - interval '4 days')
ON CONFLICT DO NOTHING;

-- One in the trash, so the board's trash has a work item to show.
INSERT INTO work_items (id, board_id, space_id, number, title, description, state, priority, assignee_id, due_on, created_by, created_at, updated_at, trashed_at, trashed_by) VALUES
    ('5eed0009-0000-4000-8000-000000000009', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 7,
     'Write our own level editor', 'Godot''s scene editor turned out to be enough.', 'backlog', 'none', NULL, NULL,
     '5eed0000-0000-4000-8000-000000000001', now() - interval '7 hours', now() - interval '7 hours',
     now() - interval '3 hours', '5eed0000-0000-4000-8000-000000000001')
ON CONFLICT DO NOTHING;

-- So the next item added gets the next number.
UPDATE boards b SET work_item_seq = n.max
FROM (SELECT board_id, max(number) AS max FROM work_items GROUP BY board_id) AS n
WHERE n.board_id = b.id AND b.work_item_seq < n.max;

-- Labels on the game's todo board, and the items that carry them.
INSERT INTO work_item_labels (id, board_id, space_id, name, color, created_by) VALUES
    ('5eed0030-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 'Bug', 'red', '5eed0000-0000-4000-8000-000000000001'),
    ('5eed0030-0000-4000-8000-000000000002', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 'Art', 'purple', '5eed0000-0000-4000-8000-000000000001'),
    ('5eed0030-0000-4000-8000-000000000003', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'todo'), 'Gameplay', 'blue', '5eed0000-0000-4000-8000-000000000001')
ON CONFLICT DO NOTHING;

INSERT INTO work_item_label_links (board_id, work_item_id, label_id) VALUES
    ('5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000002', '5eed0030-0000-4000-8000-000000000002'),
    ('5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000003', '5eed0030-0000-4000-8000-000000000003'),
    ('5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000004', '5eed0030-0000-4000-8000-000000000001'),
    ('5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000004', '5eed0030-0000-4000-8000-000000000003')
ON CONFLICT DO NOTHING;

-- Two checklists on the title screen.
INSERT INTO work_item_checklists (id, board_id, work_item_id, title, position, created_by) VALUES
    ('5eed0031-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000002', 'Art', 1, '5eed0000-0000-4000-8000-000000000003'),
    ('5eed0031-0000-4000-8000-000000000002', '5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000002', 'Before it ships', 2, '5eed0000-0000-4000-8000-000000000001')
ON CONFLICT DO NOTHING;

INSERT INTO work_item_subitems (id, work_item_id, checklist_id, title, done, position, created_by) VALUES
    ('5eed0032-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000002', '5eed0031-0000-4000-8000-000000000001', 'Sketch three layouts', true, 1, '5eed0000-0000-4000-8000-000000000003'),
    ('5eed0032-0000-4000-8000-000000000002', '5eed0009-0000-4000-8000-000000000002', '5eed0031-0000-4000-8000-000000000001', 'Pick the palette', true, 2, '5eed0000-0000-4000-8000-000000000003'),
    ('5eed0032-0000-4000-8000-000000000003', '5eed0009-0000-4000-8000-000000000002', '5eed0031-0000-4000-8000-000000000001', 'Pixel the logo', false, 3, '5eed0000-0000-4000-8000-000000000003'),
    ('5eed0032-0000-4000-8000-000000000004', '5eed0009-0000-4000-8000-000000000002', '5eed0031-0000-4000-8000-000000000002', 'Check it at 720p', false, 1, '5eed0000-0000-4000-8000-000000000001'),
    ('5eed0032-0000-4000-8000-000000000005', '5eed0009-0000-4000-8000-000000000002', '5eed0031-0000-4000-8000-000000000002', 'Get a second opinion', false, 2, '5eed0000-0000-4000-8000-000000000001')
ON CONFLICT DO NOTHING;

-- A short thread on the crash.
INSERT INTO work_item_comments (id, board_id, work_item_id, author_id, body, created_at) VALUES
    ('5eed0033-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000003',
     'Got it again: both pressed reset within a frame. Log is in #bugs.', now() - interval '18 hours'),
    ('5eed0033-0000-4000-8000-000000000002', '5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000001',
     '@priya thanks! I think the reload needs a lock. I''ll try that tonight.', now() - interval '16 hours')
ON CONFLICT DO NOTHING;

-- Pages and LaTeX documents are documents now (space_docs): these go in
-- the old tables, and the dev worker moves them over, revisions and all.
INSERT INTO board_pages (id, board_id, space_id, parent_id, title, body, created_by, updated_by, created_at, updated_at) VALUES
    ('5eed000a-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'pages'), NULL,
     'Game design',
     E'# The idea\n\nTwo players, two screens. One sees **the room**, the other sees **the rules**. ' ||
     E'Neither can solve a level alone.\n\n## Principles\n\n- Every level needs both players to talk\n' ||
     E'- No timers in the first world\n- Fail fast, retry instantly\n\n## Open questions\n\n' ||
     E'- [x] Local co-op first?\n- [ ] Should the rules player ever see the room?\n',
     '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     now() - interval '2 days', now() - interval '30 hours'),
    ('5eed000a-0000-4000-8000-000000000002', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'pages'), '5eed000a-0000-4000-8000-000000000001',
     'Levels',
     E'| # | Name | Trick |\n|---|---|---|\n| 1 | Two keys | Colours only the rules player sees |\n' ||
     E'| 2 | The mirror | Left is right |\n| 3 | Hidden door | A door only one of you can see |\n',
     '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     now() - interval '30 hours', now() - interval '28 hours'),
    ('5eed000a-0000-4000-8000-000000000003', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'pages'), NULL,
     'Art direction',
     E'Four colours per room, picked from the palette below. The rules screen can use more.\n\n' ||
     E'> Keep it readable on a phone held sideways.\n\nReference boards are in `art/refs/`.\n',
     '5eed0000-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003',
     now() - interval '36 hours', now() - interval '20 hours'),
    ('5eed000a-0000-4000-8000-000000000004', '5eed0006-0000-4000-8000-000000000002', pg_temp.space_of('5eed0006-0000-4000-8000-000000000002', 'pages'), NULL,
     'Data sources',
     E'- GTFS-realtime vehicle positions, every 30 s\n- Static GTFS for stop sequences\n',
     '5eed0000-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000002',
     now() - interval '5 days', now() - interval '5 days')
ON CONFLICT DO NOTHING;

-- One page in the puzzle board's trash.
INSERT INTO board_pages (id, board_id, space_id, parent_id, title, body, created_by, updated_by, created_at, updated_at, trashed_at, trashed_by) VALUES
    ('5eed000a-0000-4000-8000-000000000005', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'pages'), NULL,
     'Old pitch',
     E'Single player, one screen. We moved on from this.\n',
     '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     now() - interval '6 days', now() - interval '6 days', now() - interval '1 day', '5eed0000-0000-4000-8000-000000000001')
ON CONFLICT DO NOTHING;

-- The puzzle board's public wiki: how to play, for players. Readable
-- signed out at /w/5eed000c-0000-4000-8000-000000000003. Pages link to
-- each other with [[Title]].
INSERT INTO board_pages (id, board_id, space_id, parent_id, title, body, position, created_by, updated_by, created_at, updated_at) VALUES
    ('5eed000a-0000-4000-8000-000000000006', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'wiki'), NULL,
     'How to play',
     E'Two players, two screens, one puzzle. Sit side by side or call each other: you''ll need to talk.\n\n' ||
     E'## Getting started\n\nOne of you takes **the room**, the other **the rules**. ' ||
     E'Pick who''s who on the title screen; you can swap between levels.\n\n' ||
     E'## What each of you sees\n\nThe room player walks around and touches things. ' ||
     E'The rules player sees what those things mean. See [[The rules screen]].\n\n' ||
     E'## Stuck?\n\nDescribe what you see out loud, even if it seems obvious. The [[Controls]] page lists every button.\n',
     0, '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003',
     now() - interval '20 hours', now() - interval '6 hours'),
    ('5eed000a-0000-4000-8000-000000000007', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'wiki'), NULL,
     'Controls',
     E'## Keyboard\n\n| Key | Room player | Rules player |\n|---|---|---|\n' ||
     E'| Arrows | Walk | Turn pages |\n| Space | Touch | Mark a rule |\n| R | Reset the level | Reset the level |\n\n' ||
     E'## Gamepad\n\nNot yet. It''s on the list.\n\nBack to [[How to play]].\n',
     1, '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     now() - interval '19 hours', now() - interval '19 hours'),
    ('5eed000a-0000-4000-8000-000000000008', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'wiki'), '5eed000a-0000-4000-8000-000000000006',
     'The rules screen',
     E'The rules player''s screen is a book of what everything in the room does.\n\n' ||
     E'## Colours\n\nEach room uses four colours. A colour can mean *safe*, *danger*, *key* or *door*, ' ||
     E'and it changes from room to room.\n\n## Marks\n\nMark a rule to tell the room player you''re sure of it. ' ||
     E'Marks carry over when you retry.\n',
     0, '5eed0000-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003',
     now() - interval '18 hours', now() - interval '18 hours')
ON CONFLICT DO NOTHING;

-- It opens on How to play, its home page.
-- Once the dev worker has made the page a document (space_docs), on the
-- next start after a fresh one.
UPDATE spaces SET home_page_id = '5eed000a-0000-4000-8000-000000000006'
WHERE id = pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'wiki') AND home_page_id IS NULL
  AND EXISTS (SELECT 1 FROM space_docs WHERE id = '5eed000a-0000-4000-8000-000000000006');

-- Icons on a few of the pages, as someone would pick them (only where
-- none's been set, so an existing database gets them too).
UPDATE board_pages SET emoji = v.emoji
FROM (VALUES ('5eed000a-0000-4000-8000-000000000001'::uuid, '🎮'),
             ('5eed000a-0000-4000-8000-000000000006'::uuid, '📖')) AS v (id, emoji)
WHERE board_pages.id = v.id AND board_pages.emoji IS NULL;

-- A template in the puzzle board's pages: "New page from template…" on a
-- page's or the space's ⋯ menu makes a copy with the placeholders filled in.
INSERT INTO board_pages (id, board_id, space_id, parent_id, title, body, emoji, is_template, position, created_by, updated_by, created_at, updated_at) VALUES
    ('5eed000a-0000-4000-8000-000000000009', '5eed0006-0000-4000-8000-000000000001', pg_temp.space_of('5eed0006-0000-4000-8000-000000000001', 'pages'), NULL,
     'Playtest {{date}}',
     E'Run by {{me}}, {{date}} at {{time}}.\n\n## Who played\n\n- \n\n## What got them stuck\n\n- \n\n' ||
     E'## What they said\n\n> \n\n## Follow-ups\n\n- [ ] \n',
     '🧪', true, 10, '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     now() - interval '3 days', now() - interval '3 days')
ON CONFLICT DO NOTHING;

-- History for the pages above, as saving them would have started it (on
-- a fresh database the migration that starts history runs before this
-- file, when there are no pages).
INSERT INTO page_revisions (page_id, title, body, edited_by, created_at, updated_at)
SELECT p.id, p.title, p.body, p.updated_by, p.updated_at, p.updated_at
FROM board_pages p
WHERE p.id::text LIKE '5eed000a-%'
  AND NOT EXISTS (SELECT 1 FROM page_revisions r WHERE r.page_id = p.id);

-- And an earlier version of two of them, so their history has a change to
-- show.
INSERT INTO page_revisions (id, page_id, title, body, edited_by, created_at, updated_at) VALUES
    ('5eed000d-0000-4000-8000-000000000001', '5eed000a-0000-4000-8000-000000000001', 'Game design',
     E'# The idea\n\nTwo players, two screens. One sees **the room**, the other sees **the rules**.\n\n' ||
     E'## Principles\n\n- Every level needs both players to talk\n- No timers, ever\n',
     '5eed0000-0000-4000-8000-000000000001', now() - interval '2 days', now() - interval '2 days' + interval '6 minutes'),
    ('5eed000d-0000-4000-8000-000000000002', '5eed000a-0000-4000-8000-000000000006', 'How to play',
     E'Two players, two screens, one puzzle.\n\n## Getting started\n\nOne of you takes **the room**, the other **the rules**.\n',
     '5eed0000-0000-4000-8000-000000000001', now() - interval '20 hours', now() - interval '20 hours' + interval '4 minutes')
ON CONFLICT DO NOTHING;

-- maya's inbox: the two requests to join her puzzle board waiting above,
-- user 3 joining it, a work item on the capstone board, and an invite onto
-- user 3's invoicing board.
INSERT INTO board_invites (board_id, user_id, invited_by, created_at) VALUES
    ('5eed0006-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000001',
     '5eed0000-0000-4000-8000-000000000003', now() - interval '3 hours')
ON CONFLICT DO NOTHING;

INSERT INTO notifications (id, user_id, kind, board_id, actor_id, work_item_id, created_at, read_at) VALUES
    ('5eed000b-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001', 'member_joined',
     '5eed0006-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003', NULL,
     now() - interval '36 hours', now() - interval '30 hours'),
    ('5eed000b-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000001', 'work_item',
     '5eed0006-0000-4000-8000-000000000002', '5eed0000-0000-4000-8000-000000000002', '5eed0009-0000-4000-8000-000000000007',
     now() - interval '5 days', now() - interval '4 days'),
    ('5eed000b-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000001', 'join_request',
     '5eed0006-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000005', NULL,
     now() - interval '5 hours', NULL),
    ('5eed000b-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000001', 'board_invite',
     '5eed0006-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003', NULL,
     now() - interval '3 hours', NULL),
    ('5eed000b-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000001', 'join_request',
     '5eed0006-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000002', NULL,
     now() - interval '2 hours', NULL)
ON CONFLICT DO NOTHING;

-- A study space on maya's puzzle board: two decks of flash cards for
-- learning the engine and the jargon, with priya partway through the
-- first (a card learned, some waiting, one due now) and a quiz taken.
-- Fixed ids: 5eed0010 the space, 5eed0011 decks (and, from …101, quiz
-- attempts; from …201, saved quizzes), 5eed0012 cards.
--
-- Decks and quizzes are documents now (space_docs), which SQL can't
-- write: these go in the old tables, and the dev worker moves them over
-- once (`DATA_MIGRATIONS=auto`, backend::migrate). Until the old tables
-- are dropped; then the seed's decks move to a Rust seeder.
INSERT INTO spaces (id, board_id, kind, title, emoji, position, created_by, created_at) VALUES
    ('5eed0010-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', 'study',
     'Learning Godot', '🧠', 10, '5eed0000-0000-4000-8000-000000000001', now() - interval '30 hours')
ON CONFLICT DO NOTHING;

INSERT INTO study_decks (id, board_id, space_id, title, description, position, created_by, created_at, updated_at) VALUES
    ('5eed0011-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001',
     '5eed0010-0000-4000-8000-000000000001', 'Godot 4 basics',
     'The engine ideas we keep looking up: nodes, scenes and signals.', 0,
     '5eed0000-0000-4000-8000-000000000001', now() - interval '30 hours', now() - interval '29 hours'),
    ('5eed0011-0000-4000-8000-000000000002', '5eed0006-0000-4000-8000-000000000001',
     '5eed0010-0000-4000-8000-000000000001', 'Puzzle design terms',
     'Words for talking about the levels, so playtest notes mean the same thing to everyone.', 1,
     '5eed0000-0000-4000-8000-000000000003', now() - interval '20 hours', now() - interval '20 hours')
ON CONFLICT DO NOTHING;

INSERT INTO study_cards (id, deck_id, front, back, position, created_by, created_at) VALUES
    ('5eed0012-0000-4000-8000-000000000001', '5eed0011-0000-4000-8000-000000000001',
     'Node', 'The building block: everything in a scene is a tree of nodes.', 0, '5eed0000-0000-4000-8000-000000000001', now() - interval '30 hours'),
    ('5eed0012-0000-4000-8000-000000000002', '5eed0011-0000-4000-8000-000000000001',
     'Scene', 'A saved tree of nodes, reusable as a single node elsewhere.', 1, '5eed0000-0000-4000-8000-000000000001', now() - interval '30 hours'),
    ('5eed0012-0000-4000-8000-000000000003', '5eed0011-0000-4000-8000-000000000001',
     'Signal', 'A message a node sends when something happens, for other nodes to connect to.', 2, '5eed0000-0000-4000-8000-000000000001', now() - interval '30 hours'),
    ('5eed0012-0000-4000-8000-000000000004', '5eed0011-0000-4000-8000-000000000001',
     '_ready()', 'Called once a node and all its children have entered the scene tree.', 3, '5eed0000-0000-4000-8000-000000000001', now() - interval '30 hours'),
    ('5eed0012-0000-4000-8000-000000000005', '5eed0011-0000-4000-8000-000000000001',
     '_process(delta)', 'Called every frame; delta is the seconds since the last one.', 4, '5eed0000-0000-4000-8000-000000000001', now() - interval '30 hours'),
    ('5eed0012-0000-4000-8000-000000000006', '5eed0011-0000-4000-8000-000000000001',
     'Autoload', 'A scene or script loaded at start and reachable from anywhere: a singleton.', 5, '5eed0000-0000-4000-8000-000000000001', now() - interval '30 hours'),
    ('5eed0012-0000-4000-8000-000000000007', '5eed0011-0000-4000-8000-000000000001',
     'SubViewport', 'Renders its own world, which is how each player gets their own screen.', 6, '5eed0000-0000-4000-8000-000000000001', now() - interval '29 hours'),
    ('5eed0012-0000-4000-8000-000000000008', '5eed0011-0000-4000-8000-000000000001',
     '@export', 'Shows a script variable in the inspector, to tweak per instance.', 7, '5eed0000-0000-4000-8000-000000000003', now() - interval '29 hours'),
    ('5eed0012-0000-4000-8000-000000000011', '5eed0011-0000-4000-8000-000000000002',
     'Affordance', 'What an object looks like it lets you do.', 0, '5eed0000-0000-4000-8000-000000000003', now() - interval '20 hours'),
    ('5eed0012-0000-4000-8000-000000000012', '5eed0011-0000-4000-8000-000000000002',
     'Red herring', 'Something that looks like part of the solution but isn''t.', 1, '5eed0000-0000-4000-8000-000000000003', now() - interval '20 hours'),
    ('5eed0012-0000-4000-8000-000000000013', '5eed0011-0000-4000-8000-000000000002',
     'Aha moment', 'When the player suddenly sees the trick; what each level is built around.', 2, '5eed0000-0000-4000-8000-000000000003', now() - interval '20 hours'),
    ('5eed0012-0000-4000-8000-000000000014', '5eed0011-0000-4000-8000-000000000002',
     'Information asymmetry', 'Each player knows something the other doesn''t: the heart of our game.', 3, '5eed0000-0000-4000-8000-000000000003', now() - interval '20 hours'),
    ('5eed0012-0000-4000-8000-000000000015', '5eed0011-0000-4000-8000-000000000002',
     'Soft lock', 'A state the player can''t win from, but the game doesn''t say so.', 4, '5eed0000-0000-4000-8000-000000000003', now() - interval '20 hours'),
    ('5eed0012-0000-4000-8000-000000000016', '5eed0011-0000-4000-8000-000000000002',
     'Difficulty curve', 'How hard levels get, level by level; ours should climb, then dip after each new idea.', 5, '5eed0000-0000-4000-8000-000000000003', now() - interval '20 hours')
ON CONFLICT DO NOTHING;

-- priya, partway through Godot 4 basics: Node learned, Scene and Signal
-- waiting, _ready() missed and due again now, the rest not seen yet.
INSERT INTO study_progress (user_id, card_id, box, due_at, reviews, lapses, last_reviewed_at) VALUES
    ('5eed0000-0000-4000-8000-000000000003', '5eed0012-0000-4000-8000-000000000001', 5,
     now() + interval '30 days', 5, 0, now() - interval '5 hours'),
    ('5eed0000-0000-4000-8000-000000000003', '5eed0012-0000-4000-8000-000000000002', 3,
     now() + interval '5 days', 3, 0, now() - interval '5 hours'),
    ('5eed0000-0000-4000-8000-000000000003', '5eed0012-0000-4000-8000-000000000003', 2,
     now() + interval '2 days', 2, 1, now() - interval '5 hours'),
    ('5eed0000-0000-4000-8000-000000000003', '5eed0012-0000-4000-8000-000000000004', 1,
     now() - interval '5 hours', 2, 1, now() - interval '5 hours')
ON CONFLICT DO NOTHING;

INSERT INTO study_quiz_attempts (id, deck_id, user_id, correct, total, created_at) VALUES
    ('5eed0011-0000-4000-8000-000000000101', '5eed0011-0000-4000-8000-000000000001',
     '5eed0000-0000-4000-8000-000000000003', 6, 8, now() - interval '4 hours')
ON CONFLICT DO NOTHING;

-- A saved quiz on Godot 4 basics, written by maya (models::study::
-- QuizQuestion), and priya's score on it. Fixed ids from …201.
INSERT INTO study_quizzes (id, board_id, deck_id, title, questions, position, created_by, created_at, updated_at) VALUES
    ('5eed0011-0000-4000-8000-000000000201', '5eed0006-0000-4000-8000-000000000001',
     '5eed0011-0000-4000-8000-000000000001', 'Scene tree check',
     '[{"prompt": "Which runs once a node **and all its children** are in the tree?",
        "choices": ["`_init()`", "`_ready()`", "`_process(delta)`"], "answer": 1,
        "explanation": "`_init()` runs when the object is made, before it''s in any tree."},
       {"prompt": "What does `delta` hold in `_process(delta)`?",
        "choices": ["The frame number", "Seconds since the last frame", "Milliseconds since the game started"], "answer": 1},
       {"prompt": "What gives each player their own screen in our split view?",
        "choices": ["SubViewport"], "answer": 0,
        "explanation": "Each SubViewport renders its own world."}]',
     0, '5eed0000-0000-4000-8000-000000000001', now() - interval '6 hours', now() - interval '6 hours')
ON CONFLICT DO NOTHING;

INSERT INTO study_quiz_attempts (id, deck_id, user_id, quiz_id, correct, total, created_at) VALUES
    ('5eed0011-0000-4000-8000-000000000102', '5eed0011-0000-4000-8000-000000000001',
     '5eed0000-0000-4000-8000-000000000003', '5eed0011-0000-4000-8000-000000000201', 2, 3, now() - interval '3 hours')
ON CONFLICT DO NOTHING;

-- Meetings on maya's board: playtest night every Tuesday evening in the
-- Lounge, and priya's one-off level review a few days out (moved on again
-- whenever it's passed, so there's always one coming up). Priya's going to
-- the next playtest; maya to the review, priya maybe. Maya heard of the
-- review in her inbox. Seeding them turns meetings on for the board (only
-- then, so turning them off in Settings sticks across restarts).
WITH added AS (
INSERT INTO board_meetings (id, board_id, title, notes, starts_at, duration_minutes, time_zone, repeat, channel_id, created_by, created_at)
SELECT '5eed0013-0000-4000-8000-000000000001', c.board_id, 'Playtest night',
       'Play the newest build together and note where we get stuck.',
       (date_trunc('week', now() AT TIME ZONE 'Europe/London') + interval '1 day 19 hours') AT TIME ZONE 'Europe/London',
       90, 'Europe/London', 'weekly', c.id, '5eed0000-0000-4000-8000-000000000001', now() - interval '2 days'
FROM board_channels c
WHERE c.board_id = '5eed0006-0000-4000-8000-000000000001' AND c.kind = 'voice' AND c.name = 'Lounge'
ORDER BY c.created_at
LIMIT 1
ON CONFLICT DO NOTHING
RETURNING board_id
)
UPDATE boards SET show_meetings = true WHERE id IN (SELECT board_id FROM added);

INSERT INTO board_meetings (id, board_id, title, notes, starts_at, duration_minutes, time_zone, repeat, created_by, created_at) VALUES
    ('5eed0013-0000-4000-8000-000000000002', '5eed0006-0000-4000-8000-000000000001', 'Level design review',
     'Walk through levels 4 to 6. Bring your notes from playtest night.',
     (date_trunc('day', now() AT TIME ZONE 'Europe/London') + interval '3 days 17 hours') AT TIME ZONE 'Europe/London',
     45, 'Europe/London', 'none', '5eed0000-0000-4000-8000-000000000003', now() - interval '20 hours')
ON CONFLICT DO NOTHING;
UPDATE board_meetings
SET starts_at = (date_trunc('day', now() AT TIME ZONE 'Europe/London') + interval '3 days 17 hours') AT TIME ZONE 'Europe/London'
WHERE id = '5eed0013-0000-4000-8000-000000000002' AND starts_at < now();

INSERT INTO meeting_rsvps (meeting_id, occurs_at, user_id, answer)
SELECT m.id, next.starts, '5eed0000-0000-4000-8000-000000000003', 'going'
FROM board_meetings m
CROSS JOIN LATERAL (
    SELECT s AS starts FROM meeting_starts(m.starts_at, m.time_zone, m.repeat, m.repeat_until, now(), now() + interval '15 days') s
    ORDER BY s LIMIT 1
) next
WHERE m.id = '5eed0013-0000-4000-8000-000000000001'
ON CONFLICT DO NOTHING;

INSERT INTO meeting_rsvps (meeting_id, occurs_at, user_id, answer)
SELECT m.id, m.starts_at, who.user_id, who.answer::meeting_answer
FROM board_meetings m,
     (VALUES ('5eed0000-0000-4000-8000-000000000001'::uuid, 'going'),
             ('5eed0000-0000-4000-8000-000000000003'::uuid, 'maybe')) AS who (user_id, answer)
WHERE m.id = '5eed0013-0000-4000-8000-000000000002'
ON CONFLICT DO NOTHING;

INSERT INTO notifications (id, user_id, kind, board_id, actor_id, meeting_id, occurs_at, created_at)
SELECT '5eed000b-0000-4000-8000-000000000101', '5eed0000-0000-4000-8000-000000000001', 'meeting',
       m.board_id, m.created_by, m.id, m.starts_at, now() - interval '20 hours'
FROM board_meetings m
WHERE m.id = '5eed0013-0000-4000-8000-000000000002'
ON CONFLICT DO NOTHING;


-- A diagram space on the puzzle game's board, with its scene flow.
-- Diagrams and presentations are documents now (space_docs): these go in
-- the old tables, and the dev worker moves them over, as with decks.
INSERT INTO spaces (id, board_id, kind, title, emoji, position, created_by, created_at) VALUES
    ('5eed0020-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', 'diagram',
     'Game design', NULL, 11, '5eed0000-0000-4000-8000-000000000001', now() - interval '20 hours')
ON CONFLICT DO NOTHING;

INSERT INTO diagrams (id, board_id, space_id, title, doc, version, position, created_by, updated_by, created_at, updated_at) VALUES
    ('5eed0021-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001',
     '5eed0020-0000-4000-8000-000000000001', 'Scene flow',
     '{"shapes": [{"id": "5eed0022-0000-4000-8000-000000000001", "kind": "rounded", "x": 0, "y": 40, "w": 140, "h": 60, "text": "Title screen", "fill": "#dbe9fb", "bold": true}, {"id": "5eed0022-0000-4000-8000-000000000002", "kind": "rect", "x": 220, "y": 40, "w": 140, "h": 60, "text": "Level select"}, {"id": "5eed0022-0000-4000-8000-000000000003", "kind": "rect", "x": 440, "y": 40, "w": 140, "h": 60, "text": "Level (two players)"}, {"id": "5eed0022-0000-4000-8000-000000000004", "kind": "diamond", "x": 450, "y": 170, "w": 120, "h": 90, "text": "Solved?"}, {"id": "5eed0022-0000-4000-8000-000000000005", "kind": "rounded", "x": 660, "y": 185, "w": 140, "h": 60, "text": "Next level", "fill": "#d7f2df"}, {"id": "5eed0022-0000-4000-8000-000000000006", "kind": "cylinder", "x": 245, "y": 170, "w": 90, "h": 100, "text": "Save data"}, {"id": "5eed0022-0000-4000-8000-000000000007", "kind": "note", "x": 660, "y": 20, "w": 160, "h": 110, "text": "Both players have to stand on their plates at once to open the door."}], "edges": [{"id": "5eed0023-0000-4000-8000-000000000001", "from": {"shape": "5eed0022-0000-4000-8000-000000000001", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0000-4000-8000-000000000002", "x": 0, "y": 0}, "label": "Play"}, {"id": "5eed0023-0000-4000-8000-000000000002", "from": {"shape": "5eed0022-0000-4000-8000-000000000002", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0000-4000-8000-000000000003", "x": 0, "y": 0}}, {"id": "5eed0023-0000-4000-8000-000000000003", "from": {"shape": "5eed0022-0000-4000-8000-000000000003", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0000-4000-8000-000000000004", "x": 0, "y": 0}}, {"id": "5eed0023-0000-4000-8000-000000000004", "from": {"shape": "5eed0022-0000-4000-8000-000000000004", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0000-4000-8000-000000000005", "x": 0, "y": 0}, "label": "yes"}, {"id": "5eed0023-0000-4000-8000-000000000005", "from": {"shape": "5eed0022-0000-4000-8000-000000000004", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0000-4000-8000-000000000002", "x": 0, "y": 0}, "label": "no, retry", "dashed": true}, {"id": "5eed0023-0000-4000-8000-000000000006", "from": {"shape": "5eed0022-0000-4000-8000-000000000002", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0000-4000-8000-000000000006", "x": 0, "y": 0}, "arrow": "both", "dashed": true, "routing": "straight"}]}'::jsonb,
     1, 0, '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     now() - interval '20 hours', now() - interval '19 hours')
ON CONFLICT DO NOTHING;

-- A slide space on the puzzle game's board, with the playtest pitch.
INSERT INTO spaces (id, board_id, kind, title, emoji, position, created_by, created_at) VALUES
    ('5eed0024-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', 'slides',
     'Slides', NULL, 12, '5eed0000-0000-4000-8000-000000000001', now() - interval '18 hours')
ON CONFLICT DO NOTHING;

INSERT INTO presentations (id, board_id, space_id, title, doc, version, position, created_by, updated_by, created_at, updated_at) VALUES
    ('5eed0025-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001',
     '5eed0024-0000-4000-8000-000000000001', 'Playtest pitch',
     '{"theme": "ocean", "slides": [{"id": "5eed0026-0000-4000-8000-000000000001", "layout": "title", "title": "Pressure Plates", "body": "A co-op puzzle game for two\n\nPlaytest pitch", "aside": "", "notes": "Thank everyone for coming. Keep this under a minute."}, {"id": "5eed0026-0000-4000-8000-000000000002", "layout": "content", "title": "The idea", "body": "- Two players, one level, no talking through walls\n- Every door needs **both** of you on a plate\n- Short levels: 2 to 5 minutes each", "aside": "", "notes": "The hook is the second bullet."}, {"id": "5eed0026-0000-4000-8000-000000000003", "layout": "columns", "title": "What works, what doesn''t", "body": "**Works**\n\n- Levels 1 to 4\n- The swap mechanic", "aside": "**Doesn''t yet**\n\n- Level 5 is too long\n- Nobody finds the hint button", "notes": "Ask the room about level 5."}, {"id": "5eed0026-0000-4000-8000-000000000004", "layout": "section", "title": "Playtest plan", "body": "Saturday, 2pm", "aside": "", "notes": ""}, {"id": "5eed0026-0000-4000-8000-000000000005", "layout": "content", "title": "What we need", "body": "1. Four pairs of players\n2. Someone to take notes\n3. A build with the new hint button", "aside": "", "notes": "Sign-up sheet is on the todo board."}]}'::jsonb,
     1, 0, '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001',
     now() - interval '18 hours', now() - interval '17 hours')
ON CONFLICT DO NOTHING;

-- A showcase board for screenshots (the App Store's, the site's): a study
-- group for a marine biology course, with something in every kind of
-- space: lecture notes, a public field guide wiki, flash cards and a
-- quiz, diagrams, a slide deck and a todo list. Seeded users can't sign
-- in, so every real account (not 5eed…, not a guest) is added as an
-- editor, and gets some study progress: sign in, then restart the stack
-- (or run this file by hand, above) to be added.
-- Fixed ids: the board 5eed0006-…04; spaces 5eed000c-…11 to …16; pages
-- 5eed000a-…21 on; decks 5eed0011-…11 on (its quiz …211); cards
-- 5eed0012-…31 on; diagrams 5eed0021-…11 on (their shapes and arrows
-- 5eed0022-0011-… and 5eed0023-0011-…); the deck 5eed0025-…11 (its slides
-- 5eed0026-0011-…); work items 5eed0009-…21 on; channels 5eed0007-…08 on,
-- their messages 5eed0008-…11 on; meetings 5eed0013-…11 on.
INSERT INTO boards (id, owner_id, name, description, created_at, updated_at) VALUES
    ('5eed0006-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000003', 'Marine Biology 210: Reef Ecology',
     'Our study group for MARB 210: lecture notes, the reef field guide, flash cards for exam 2 and the group presentation.',
     now() - interval '12 days', now() - interval '2 hours')
ON CONFLICT DO NOTHING;

INSERT INTO board_members (board_id, user_id, role, requested_at, joined_at) VALUES
    ('5eed0006-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000003', 'owner', now() - interval '12 days', now() - interval '12 days'),
    ('5eed0006-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000001', 'editor', now() - interval '11 days', now() - interval '11 days'),
    ('5eed0006-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000005', 'editor', now() - interval '10 days', now() - interval '10 days'),
    ('5eed0006-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000002', 'collaborator', now() - interval '6 days', now() - interval '6 days')
ON CONFLICT DO NOTHING;

INSERT INTO board_members (board_id, user_id, role, requested_at, joined_at)
SELECT '5eed0006-0000-4000-8000-000000000004', u.id, 'editor', now() - interval '9 days', now() - interval '9 days'
FROM users u
WHERE u.id::text NOT LIKE '5eed%' AND NOT u.is_guest
ON CONFLICT DO NOTHING;

INSERT INTO board_channels (id, board_id, kind, name, created_at)
SELECT v.id, v.board_id, v.kind::channel_kind, v.name, v.created_at
FROM (VALUES
    ('5eed0007-0000-4000-8000-000000000008'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'text', 'general', now() - interval '12 days'),
    ('5eed0007-0000-4000-8000-000000000009'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'voice', 'Study room', now() - interval '12 days' + interval '1 second'),
    ('5eed0007-0000-4000-8000-00000000000a'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'text', 'exam-2', now() - interval '5 days')
) AS v (id, board_id, kind, name, created_at)
WHERE NOT EXISTS (SELECT 1 FROM board_channels c WHERE c.board_id = v.board_id AND c.name = v.name)
ON CONFLICT DO NOTHING;

INSERT INTO channel_messages (id, channel_id, author_id, body, created_at)
SELECT v.id, c.id, v.author_id, v.body, v.created_at
FROM (VALUES
    ('5eed0008-0000-4000-8000-000000000011'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'general', '5eed0000-0000-4000-8000-000000000003'::uuid, E'Welcome! Lecture notes go in **Lecture notes**, one page a week. I started week 6.', now() - interval '11 days'),
    ('5eed0008-0000-4000-8000-000000000012'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'general', '5eed0000-0000-4000-8000-000000000001'::uuid, E'I''ll keep the field guide going. Anyone have good photos from the lab tank?', now() - interval '10 days'),
    ('5eed0008-0000-4000-8000-000000000013'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'general', '5eed0000-0000-4000-8000-000000000005'::uuid, E'Uploaded mine to the parrotfish page. The blue one is a stoplight parrotfish.', now() - interval '9 days'),
    ('5eed0008-0000-4000-8000-000000000014'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'exam-2', '5eed0000-0000-4000-8000-000000000003'::uuid, E'Exam 2 is on the 18th. I made a deck of the species we have to identify.', now() - interval '5 days'),
    ('5eed0008-0000-4000-8000-000000000015'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'exam-2', '5eed0000-0000-4000-8000-000000000002'::uuid, E'The ocean chemistry deck saved me. Can we do a quiz night on Thursday?', now() - interval '4 days'),
    ('5eed0008-0000-4000-8000-000000000016'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'exam-2', '5eed0000-0000-4000-8000-000000000001'::uuid, E'Yes! Study room, 7pm. I''ll run the reef species quiz.', now() - interval '4 days'),
    ('5eed0008-0000-4000-8000-000000000017'::uuid, '5eed0006-0000-4000-8000-000000000004'::uuid, 'exam-2', '5eed0000-0000-4000-8000-000000000005'::uuid, E'Slides for the presentation are drafted, please check the recovery slide.', now() - interval '3 hours')
) AS v (id, board_id, channel, author_id, body, created_at)
JOIN board_channels c ON c.board_id = v.board_id AND c.name = v.channel
ON CONFLICT DO NOTHING;

INSERT INTO channel_reactions (message_id, user_id, emoji)
SELECT v.message_id, v.user_id, v.emoji
FROM (VALUES
    ('5eed0008-0000-4000-8000-000000000011'::uuid, '5eed0000-0000-4000-8000-000000000001'::uuid, '👋'),
    ('5eed0008-0000-4000-8000-000000000013'::uuid, '5eed0000-0000-4000-8000-000000000003'::uuid, '🐠'),
    ('5eed0008-0000-4000-8000-000000000015'::uuid, '5eed0000-0000-4000-8000-000000000003'::uuid, '👍'),
    ('5eed0008-0000-4000-8000-000000000016'::uuid, '5eed0000-0000-4000-8000-000000000002'::uuid, '🎉'),
    ('5eed0008-0000-4000-8000-000000000016'::uuid, '5eed0000-0000-4000-8000-000000000005'::uuid, '🎉')
) AS v (message_id, user_id, emoji)
WHERE EXISTS (SELECT 1 FROM channel_messages m WHERE m.id = v.message_id)
ON CONFLICT DO NOTHING;

INSERT INTO spaces (id, board_id, kind, title, emoji, is_public, position, created_by, created_at) VALUES
    ('5eed000c-0000-4000-8000-000000000011', '5eed0006-0000-4000-8000-000000000004', 'pages', 'Lecture notes', '📝', false, 0, '5eed0000-0000-4000-8000-000000000003', now() - interval '12 days'),
    ('5eed000c-0000-4000-8000-000000000012', '5eed0006-0000-4000-8000-000000000004', 'wiki', 'Reef field guide', '🐠', true, 1, '5eed0000-0000-4000-8000-000000000003', now() - interval '11 days'),
    ('5eed000c-0000-4000-8000-000000000013', '5eed0006-0000-4000-8000-000000000004', 'study', 'Exam 2 review', '🧠', false, 2, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed000c-0000-4000-8000-000000000014', '5eed0006-0000-4000-8000-000000000004', 'diagram', 'Diagrams', '🗺️', false, 3, '5eed0000-0000-4000-8000-000000000003', now() - interval '8 days'),
    ('5eed000c-0000-4000-8000-000000000015', '5eed0006-0000-4000-8000-000000000004', 'slides', 'Presentations', '🎤', false, 4, '5eed0000-0000-4000-8000-000000000003', now() - interval '5 days'),
    ('5eed000c-0000-4000-8000-000000000016', '5eed0006-0000-4000-8000-000000000004', 'todo', 'Group project', '✅', false, 5, '5eed0000-0000-4000-8000-000000000003', now() - interval '12 days')
ON CONFLICT DO NOTHING;

INSERT INTO board_pages (id, board_id, space_id, parent_id, title, body, emoji, position, created_by, updated_by, created_at, updated_at) VALUES
    ('5eed000a-0000-4000-8000-000000000021', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000011', NULL,
     E'Week 6: Coral reefs', E'Reefs cover **less than 1%** of the ocean floor but hold about **a quarter** of all marine species.\n\n## How a reef is built\n\n- A coral is a colony of tiny animals, the **polyps**, each a few millimetres across\n- Polyps lay down a skeleton of calcium carbonate, $\\mathrm{CaCO_3}$, under themselves\n- Over centuries the skeletons pile up into the reef\n\n> Reef-building corals grow about 1 to 3 cm a year. The Great Barrier Reef took around 8,000 years.\n\n## The partnership\n\nInside the polyps live single-celled algae, the **zooxanthellae**. They photosynthesise and hand the coral up to 90% of the sugar they make; the coral gives them shelter and nutrients. It''s why corals need clear, shallow, sunlit water. See the [[Hard corals]] page in the field guide.\n\n## Three kinds of reef\n\n| Kind | Where | Example |\n|---|---|---|\n| Fringing | Right along the shore | Red Sea coast |\n| Barrier | Offshore, past a lagoon | Great Barrier Reef |\n| Atoll | A ring around a sunken island | Maldives |\n\n## To review\n\n- [x] Read chapter 14\n- [x] Watch the lecture on bleaching\n- [ ] Redo problem set 6, question 3\n- [ ] Flash cards: **Exam 2 review**\n', '🪸', 0, '5eed0000-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000001', now() - interval '11 days', now() - interval '2 days'),
    ('5eed000a-0000-4000-8000-000000000022', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000011', NULL,
     E'Week 5: Kelp forests', E'Kelp is a brown alga, not a plant: no roots, just a **holdfast** gripping the rock.\n\n## Why they matter\n\n- Giant kelp grows up to **60 cm a day** in good conditions\n- A kelp forest shelters hundreds of species, from rockfish to sea otters\n\n## The urchin problem\n\nSea urchins graze kelp. Sea otters eat urchins. Lose the otters and urchins take over, leaving an **urchin barren**: bare rock where a forest was. A textbook **trophic cascade**.\n\n## Questions for section\n\n1. Why do barrens persist even after otters return?\n2. How does warm water make it worse?\n', '🌿', 1, '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003', now() - interval '17 days', now() - interval '9 days'),
    ('5eed000a-0000-4000-8000-000000000023', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000011', NULL,
     E'Lab 3: Plankton tow', E'**Date:** Thursday, at the dock · **Group:** priya, sam, maya\n\n## Method\n\n1. Tow the 80 µm net behind the boat for 5 minutes at walking pace\n2. Rinse the cod end into the sample jar\n3. Count a 1 mL subsample under the scope, three times\n\n## Counts (per mL)\n\n| Group | Count 1 | Count 2 | Count 3 | Mean |\n|---|---|---|---|---|\n| Copepods | 42 | 38 | 45 | 41.7 |\n| Diatoms | 120 | 131 | 114 | 121.7 |\n| Dinoflagellates | 17 | 22 | 19 | 19.3 |\n| Larvae | 6 | 4 | 5 | 5.0 |\n\n## Notes\n\nDiatoms beat everything else by a mile: we were in a spring bloom. Sam spotted a crab **zoea** larva in count 2.\n', '🔬', 2, '5eed0000-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000005', now() - interval '8 days', now() - interval '7 days'),
    ('5eed000a-0000-4000-8000-000000000024', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000011', NULL,
     E'Exam 2 study plan', E'Exam 2 covers **weeks 4 to 7**: kelp forests, coral reefs, the deep sea and ocean chemistry.\n\n## The plan\n\n- [x] Split the topics (priya: reefs, maya: kelp, sam: deep sea, jonah: chemistry)\n- [x] Flash card decks in **Exam 2 review**\n- [ ] Quiz night on Thursday, 7pm in the Study room\n- [ ] Everyone takes the practice quiz twice\n- [ ] Go over the hardest cards together on Sunday\n\n## Likely essay question\n\n*Explain why coral reefs are so productive in nutrient-poor water.* Hint: the zooxanthellae, and nutrients recycled between them and the coral.\n', '📅', 3, '5eed0000-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days', now() - interval '1 day'),
    ('5eed000a-0000-4000-8000-000000000031', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000012', NULL,
     E'Field guide', E'A guide to the reef life we cover in MARB 210, written by the study group. Everything here is on the exam''s identification section.\n\n## Sections\n\n- [[Hard corals]]: the reef builders\n- [[Reef fish]]: who''s who, and what they eat\n- [[Snorkel safety]]: before the field trip\n\n## How to use it\n\nEach page has what the animal looks like, where it lives on the reef and one thing to remember it by. The flash cards in **Exam 2 review** follow the same order.\n', '🐠', 0, '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003', now() - interval '11 days', now() - interval '3 days'),
    ('5eed000a-0000-4000-8000-000000000032', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000012', NULL,
     E'Hard corals', E'Hard (stony) corals build the reef. Their skeletons are calcium carbonate; their colour comes from their zooxanthellae.\n\n## Common ones\n\n| Coral | Looks like | Remember it by |\n|---|---|---|\n| Brain coral | A rounded boulder of winding grooves | It looks like a brain |\n| Staghorn coral | Branches like deer antlers | The fastest growing, and the first to break in storms |\n| Elkhorn coral | Wide, flat branches | Grows in the surf zone, branches facing the waves |\n| Table coral | A flat plate on a stalk | Shades everything under it |\n\n## Why they''re in trouble\n\nWhen the water stays too warm for too long, corals expel their algae and turn white: **bleaching**. See the diagram *Coral bleaching* and [[Reef fish]] for who depends on them.\n', '🪸', 0, '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000001', now() - interval '10 days', now() - interval '4 days'),
    ('5eed000a-0000-4000-8000-000000000033', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000012', NULL,
     E'Reef fish', E'## Parrotfish\n\nBright blue and green, with fused teeth like a beak. They scrape algae off dead coral and grind it up: much of the **white sand** on a reef has been through a parrotfish.\n\n## Butterflyfish\n\nFlat, round and yellow, often in pairs. Many eat only coral polyps, so they''re a sign of a healthy reef.\n\n## Clownfish\n\nOrange with white bands, living among the stinging tentacles of a sea anemone. A slime coat keeps them from being stung.\n\n## Groupers\n\nBig, heavy predators that wait under ledges. The largest can top 300 kg.\n\nBack to the [[Field guide]].\n', '🐟', 1, '5eed0000-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000001', now() - interval '9 days', now() - interval '2 days'),
    ('5eed000a-0000-4000-8000-000000000034', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000012', NULL,
     E'Snorkel safety', E'Read this before the field trip.\n\n1. **Never snorkel alone.** Stay with your buddy and in sight of the boat.\n2. **Don''t touch the coral.** It''s alive, it cuts, and sunscreen and skin oils harm it.\n3. **Use reef-safe sunscreen**, or better, a rash guard.\n4. **Watch the current.** Swim against it first, so it brings you back.\n5. **Signal for help** with one arm waving overhead.\n\n> If you''re tired, float on your back and rest. A snorkel vest makes this easy.\n', '🤿', 2, '5eed0000-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003', now() - interval '8 days', now() - interval '8 days')
ON CONFLICT DO NOTHING;

-- The field guide opens on its home page.
UPDATE spaces SET home_page_id = '5eed000a-0000-4000-8000-000000000031'
WHERE id = '5eed000c-0000-4000-8000-000000000012' AND home_page_id IS NULL
  AND EXISTS (SELECT 1 FROM space_docs WHERE id = '5eed000a-0000-4000-8000-000000000031');

INSERT INTO page_revisions (page_id, title, body, edited_by, created_at, updated_at)
SELECT p.id, p.title, p.body, p.updated_by, p.updated_at, p.updated_at
FROM board_pages p
WHERE p.board_id = '5eed0006-0000-4000-8000-000000000004'
  AND NOT EXISTS (SELECT 1 FROM page_revisions r WHERE r.page_id = p.id);

INSERT INTO study_decks (id, board_id, space_id, title, description, position, created_by, created_at, updated_at) VALUES
    ('5eed0011-0000-4000-8000-000000000011', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000013', 'Reef species ID',
     'Every animal on the identification section of exam 2, in field guide order.', 0,
     '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days', now() - interval '2 days'),
    ('5eed0011-0000-4000-8000-000000000012', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000013', 'Ocean chemistry',
     'Carbonate chemistry, pH and why acidification matters to anything with a shell.', 1,
     '5eed0000-0000-4000-8000-000000000002', now() - interval '5 days', now() - interval '3 days')
ON CONFLICT DO NOTHING;

INSERT INTO study_cards (id, deck_id, front, back, position, created_by, created_at) VALUES
    ('5eed0012-0000-4000-8000-000000000031', '5eed0011-0000-4000-8000-000000000011', E'Brain coral', E'A boulder-shaped hard coral covered in winding grooves. Slow growing, and can live for centuries.', 0, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000032', '5eed0011-0000-4000-8000-000000000011', E'Staghorn coral', E'A branching hard coral with antler-like branches. Grows fast and breaks easily in storms.', 1, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000033', '5eed0011-0000-4000-8000-000000000011', E'Zooxanthellae', E'Single-celled algae living inside coral polyps. They photosynthesise and pass up to **90%** of their sugar to the coral.', 2, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000034', '5eed0011-0000-4000-8000-000000000011', E'Parrotfish', E'Scrapes algae off coral with a beak of fused teeth, and grinds it into **sand**.', 3, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000035', '5eed0011-0000-4000-8000-000000000011', E'Butterflyfish', E'Flat, round and yellow, often in pairs. Eats coral polyps: a sign of a healthy reef.', 4, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000036', '5eed0011-0000-4000-8000-000000000011', E'Clownfish', E'Lives among sea anemone tentacles, protected from their stings by a coat of slime.', 5, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000037', '5eed0011-0000-4000-8000-000000000011', E'Crown-of-thorns starfish', E'A spiny starfish that eats coral polyps. Outbreaks can strip whole reefs.', 6, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000038', '5eed0011-0000-4000-8000-000000000011', E'Giant clam', E'The largest clam, up to 200 kg. Like coral, it farms algae in its tissues.', 7, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000039', '5eed0011-0000-4000-8000-000000000011', E'Reef shark', E'An apex predator. Keeping fish populations in check keeps the whole reef in balance.', 8, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-00000000003a', '5eed0011-0000-4000-8000-000000000011', E'Sea urchin', E'A spiny grazer of algae. Too few and algae smother coral; too many and they strip the reef bare.', 9, '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-00000000003b', '5eed0011-0000-4000-8000-000000000012', E'What''s the pH of today''s surface ocean?', E'About **8.1**, down from about 8.2 before the industrial revolution: roughly **30% more acidic**.', 0, '5eed0000-0000-4000-8000-000000000002', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-00000000003c', '5eed0011-0000-4000-8000-000000000012', E'What happens when $\\mathrm{CO_2}$ dissolves in seawater?', E'It forms carbonic acid, which gives up hydrogen ions:\n\n$$\\mathrm{CO_2 + H_2O \\rightleftharpoons H_2CO_3 \\rightleftharpoons H^+ + HCO_3^-}$$', 1, '5eed0000-0000-4000-8000-000000000002', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-00000000003d', '5eed0011-0000-4000-8000-000000000012', E'Why does acidification hurt corals and shellfish?', E'The extra $\\mathrm{H^+}$ binds carbonate ions, leaving less $\\mathrm{CO_3^{2-}}$ for building $\\mathrm{CaCO_3}$ shells and skeletons.', 2, '5eed0000-0000-4000-8000-000000000002', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-00000000003e', '5eed0011-0000-4000-8000-000000000012', E'pH', E'$\\mathrm{pH} = -\\log_{10}[\\mathrm{H^+}]$. Each step down is **ten times** more acidic.', 3, '5eed0000-0000-4000-8000-000000000002', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-00000000003f', '5eed0011-0000-4000-8000-000000000012', E'Calcite vs aragonite', E'Two forms of $\\mathrm{CaCO_3}$. Corals use **aragonite**, which dissolves more easily.', 4, '5eed0000-0000-4000-8000-000000000002', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000040', '5eed0011-0000-4000-8000-000000000012', E'Upwelling', E'Deep, cold, nutrient-rich water rising to the surface. Feeds the most productive fisheries.', 5, '5eed0000-0000-4000-8000-000000000002', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000041', '5eed0011-0000-4000-8000-000000000012', E'Salinity', E'Salt per kilogram of seawater, about **35 g/kg** on average.', 6, '5eed0000-0000-4000-8000-000000000002', now() - interval '6 days'),
    ('5eed0012-0000-4000-8000-000000000042', '5eed0011-0000-4000-8000-000000000012', E'Thermocline', E'The layer where temperature drops fast with depth, separating warm surface water from the cold deep.', 7, '5eed0000-0000-4000-8000-000000000002', now() - interval '6 days')
ON CONFLICT DO NOTHING;

INSERT INTO study_progress (user_id, card_id, box, due_at, reviews, lapses, last_reviewed_at)
SELECT u.id, v.card_id, v.box, v.due_at, v.reviews, v.lapses, now() - interval '20 hours'
FROM users u
CROSS JOIN (VALUES
    ('5eed0012-0000-4000-8000-000000000031'::uuid, 5, now() + interval '24 days', 5, 0),
    ('5eed0012-0000-4000-8000-000000000032'::uuid, 4, now() + interval '9 days', 4, 0),
    ('5eed0012-0000-4000-8000-000000000033'::uuid, 4, now() + interval '7 days', 4, 1),
    ('5eed0012-0000-4000-8000-000000000034'::uuid, 3, now() + interval '3 days', 3, 0),
    ('5eed0012-0000-4000-8000-000000000035'::uuid, 2, now() + interval '1 day', 2, 1),
    ('5eed0012-0000-4000-8000-000000000036'::uuid, 1, now() - interval '2 hours', 2, 1),
    ('5eed0012-0000-4000-8000-000000000037'::uuid, 1, now() - interval '1 hour', 1, 1),
    ('5eed0012-0000-4000-8000-000000000038'::uuid, 2, now() - interval '30 minutes', 2, 0),
    ('5eed0012-0000-4000-8000-00000000003b'::uuid, 3, now() + interval '4 days', 3, 0),
    ('5eed0012-0000-4000-8000-00000000003c'::uuid, 2, now() + interval '2 days', 2, 0)
) AS v (card_id, box, due_at, reviews, lapses)
WHERE u.id::text NOT LIKE '5eed%' AND NOT u.is_guest
ON CONFLICT DO NOTHING;

-- priya and sam's progress too, for the deck's Progress page.
INSERT INTO study_progress (user_id, card_id, box, due_at, reviews, lapses, last_reviewed_at)
SELECT v.user_id, c.id, v.box, now() + interval '3 days', v.box, 0, now() - interval '1 day'
FROM (VALUES ('5eed0000-0000-4000-8000-000000000003'::uuid, 4), ('5eed0000-0000-4000-8000-000000000005'::uuid, 2)) AS v (user_id, box)
CROSS JOIN study_cards c
WHERE c.deck_id = '5eed0011-0000-4000-8000-000000000011'
ON CONFLICT DO NOTHING;

INSERT INTO study_quizzes (id, board_id, deck_id, title, questions, position, created_by, created_at, updated_at) VALUES
    ('5eed0011-0000-4000-8000-000000000211', '5eed0006-0000-4000-8000-000000000004', '5eed0011-0000-4000-8000-000000000011', 'Reef life practice quiz',
     '[{"prompt": "Where do most corals get their food?", "choices": ["Plankton they catch at night", "Algae living inside their tissues", "Sand they filter", "Fish waste"], "answer": 1, "explanation": "The zooxanthellae pass up to 90% of the sugar they make to the coral. Catching plankton is only a top-up."}, {"prompt": "Which fish makes much of the white sand on a reef?", "choices": ["Butterflyfish", "Grouper", "Parrotfish", "Clownfish"], "answer": 2, "explanation": "Parrotfish scrape algae off coral and grind the coral up with it."}, {"prompt": "Why does a bleached coral turn **white**?", "choices": ["Its skeleton dissolves", "It has expelled its algae, so the skeleton shows through", "It''s covered in salt", "It''s growing new polyps"], "answer": 1}, {"prompt": "Name the spiny starfish whose outbreaks strip whole reefs.", "choices": ["Crown-of-thorns"], "answer": 0}]'::jsonb, 0, '5eed0000-0000-4000-8000-000000000001', now() - interval '4 days', now() - interval '4 days')
ON CONFLICT DO NOTHING;

INSERT INTO study_quiz_attempts (id, deck_id, user_id, quiz_id, correct, total, created_at) VALUES
    ('5eed0011-0000-4000-8000-000000000111', '5eed0011-0000-4000-8000-000000000011', '5eed0000-0000-4000-8000-000000000005', '5eed0011-0000-4000-8000-000000000211', 3, 4, now() - interval '3 days'),
    ('5eed0011-0000-4000-8000-000000000112', '5eed0011-0000-4000-8000-000000000011', '5eed0000-0000-4000-8000-000000000003', '5eed0011-0000-4000-8000-000000000211', 4, 4, now() - interval '2 days')
ON CONFLICT DO NOTHING;

INSERT INTO diagrams (id, board_id, space_id, title, doc, version, position, created_by, updated_by, created_at, updated_at) VALUES
    ('5eed0021-0000-4000-8000-000000000011', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000014', 'Reef food web',
     '{"shapes": [{"id": "5eed0022-0011-4000-8000-000000000001", "kind": "text", "x": 0, "y": -70, "w": 320, "h": 40, "text": "Coral reef food web", "bold": true, "text_size": "large", "align": "left"}, {"id": "5eed0022-0011-4000-8000-000000000002", "kind": "ellipse", "x": 385, "y": 0, "w": 140, "h": 70, "text": "Sunlight", "fill": "#fff1b8", "bold": true}, {"id": "5eed0022-0011-4000-8000-000000000003", "kind": "rounded", "x": 105, "y": 140, "w": 150, "h": 60, "text": "Zooxanthellae", "fill": "#d7f2df"}, {"id": "5eed0022-0011-4000-8000-000000000004", "kind": "rounded", "x": 380, "y": 140, "w": 150, "h": 60, "text": "Phytoplankton", "fill": "#d7f2df"}, {"id": "5eed0022-0011-4000-8000-000000000005", "kind": "rounded", "x": 655, "y": 140, "w": 150, "h": 60, "text": "Turf algae", "fill": "#d7f2df"}, {"id": "5eed0022-0011-4000-8000-000000000006", "kind": "rect", "x": 0, "y": 290, "w": 150, "h": 60, "text": "Coral polyps", "fill": "#dbe9fb"}, {"id": "5eed0022-0011-4000-8000-000000000007", "kind": "rect", "x": 250, "y": 290, "w": 150, "h": 60, "text": "Zooplankton", "fill": "#dbe9fb"}, {"id": "5eed0022-0011-4000-8000-000000000008", "kind": "rect", "x": 500, "y": 290, "w": 150, "h": 60, "text": "Parrotfish", "fill": "#dbe9fb"}, {"id": "5eed0022-0011-4000-8000-000000000009", "kind": "rect", "x": 750, "y": 290, "w": 150, "h": 60, "text": "Sea urchins", "fill": "#dbe9fb"}, {"id": "5eed0022-0011-4000-8000-00000000000a", "kind": "rect", "x": 105, "y": 440, "w": 150, "h": 60, "text": "Butterflyfish", "fill": "#fde2cf"}, {"id": "5eed0022-0011-4000-8000-00000000000b", "kind": "rect", "x": 380, "y": 440, "w": 150, "h": 60, "text": "Damselfish", "fill": "#fde2cf"}, {"id": "5eed0022-0011-4000-8000-00000000000c", "kind": "rect", "x": 655, "y": 440, "w": 150, "h": 60, "text": "Grouper", "fill": "#fde2cf"}, {"id": "5eed0022-0011-4000-8000-00000000000d", "kind": "rounded", "x": 380, "y": 590, "w": 150, "h": 60, "text": "Reef shark", "fill": "#f8d0d6", "bold": true}, {"id": "5eed0022-0011-4000-8000-00000000000e", "kind": "note", "x": 740, "y": -70, "w": 170, "h": 110, "text": "Arrows follow the energy: from what''s eaten to what eats it."}, {"id": "5eed0022-0011-4000-8000-00000000000f", "kind": "text", "x": 0, "y": 590, "w": 250, "h": 80, "text": "Green: producers\nBlue: grazers and filter feeders\nOrange: predators\nPink: apex predator", "text_size": "small", "align": "left"}], "edges": [{"id": "5eed0023-0011-4000-8000-000000000001", "from": {"shape": "5eed0022-0011-4000-8000-000000000002", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-000000000003", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-000000000002", "from": {"shape": "5eed0022-0011-4000-8000-000000000002", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-000000000004", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-000000000003", "from": {"shape": "5eed0022-0011-4000-8000-000000000002", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-000000000005", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-000000000004", "from": {"shape": "5eed0022-0011-4000-8000-000000000003", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-000000000006", "x": 0, "y": 0}, "routing": "straight", "label": "sugars"}, {"id": "5eed0023-0011-4000-8000-000000000005", "from": {"shape": "5eed0022-0011-4000-8000-000000000004", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-000000000007", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-000000000006", "from": {"shape": "5eed0022-0011-4000-8000-000000000007", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-000000000006", "x": 0, "y": 0}, "routing": "straight", "dashed": true, "label": "at night"}, {"id": "5eed0023-0011-4000-8000-000000000007", "from": {"shape": "5eed0022-0011-4000-8000-000000000005", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-000000000008", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-000000000008", "from": {"shape": "5eed0022-0011-4000-8000-000000000005", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-000000000009", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-000000000009", "from": {"shape": "5eed0022-0011-4000-8000-000000000006", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-00000000000a", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-00000000000a", "from": {"shape": "5eed0022-0011-4000-8000-000000000007", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-00000000000b", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-00000000000b", "from": {"shape": "5eed0022-0011-4000-8000-000000000008", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-00000000000c", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-00000000000c", "from": {"shape": "5eed0022-0011-4000-8000-00000000000b", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-00000000000c", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-00000000000d", "from": {"shape": "5eed0022-0011-4000-8000-00000000000b", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-00000000000d", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-00000000000e", "from": {"shape": "5eed0022-0011-4000-8000-00000000000c", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-00000000000d", "x": 0, "y": 0}, "routing": "straight"}, {"id": "5eed0023-0011-4000-8000-00000000000f", "from": {"shape": "5eed0022-0011-4000-8000-00000000000a", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0011-4000-8000-00000000000d", "x": 0, "y": 0}, "routing": "straight"}]}'::jsonb,
     1, 0, '5eed0000-0000-4000-8000-000000000001', '5eed0000-0000-4000-8000-000000000003', now() - interval '8 days', now() - interval '2 days'),
    ('5eed0021-0000-4000-8000-000000000012', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000014', 'Coral bleaching',
     '{"shapes": [{"id": "5eed0022-0012-4000-8000-000000000001", "kind": "text", "x": 0, "y": -50, "w": 260, "h": 40, "text": "Coral bleaching", "bold": true, "text_size": "large", "align": "left"}, {"id": "5eed0022-0012-4000-8000-000000000002", "kind": "rounded", "x": 0, "y": 40, "w": 150, "h": 60, "text": "Healthy coral", "fill": "#d7f2df", "bold": true}, {"id": "5eed0022-0012-4000-8000-000000000003", "kind": "parallelogram", "x": 220, "y": 40, "w": 190, "h": 70, "text": "Water 1°C+ over the summer high for weeks", "fill": "#fde2cf"}, {"id": "5eed0022-0012-4000-8000-000000000004", "kind": "rect", "x": 480, "y": 40, "w": 170, "h": 70, "text": "Corals expel their zooxanthellae", "fill": "#dbe9fb"}, {"id": "5eed0022-0012-4000-8000-000000000005", "kind": "rounded", "x": 720, "y": 40, "w": 150, "h": 60, "text": "Bleached coral", "fill": "#fafafa", "bold": true}, {"id": "5eed0022-0012-4000-8000-000000000006", "kind": "diamond", "x": 730, "y": 180, "w": 130, "h": 100, "text": "Cools in time?"}, {"id": "5eed0022-0012-4000-8000-000000000007", "kind": "rounded", "x": 0, "y": 195, "w": 180, "h": 70, "text": "Algae return, coral recovers", "fill": "#d7f2df"}, {"id": "5eed0022-0012-4000-8000-000000000008", "kind": "rect", "x": 705, "y": 350, "w": 180, "h": 60, "text": "Coral starves and dies", "fill": "#f8d0d6"}, {"id": "5eed0022-0012-4000-8000-000000000009", "kind": "rect", "x": 450, "y": 350, "w": 200, "h": 60, "text": "Seaweed overgrows the reef", "fill": "#e6e6e6"}, {"id": "5eed0022-0012-4000-8000-00000000000a", "kind": "note", "x": 0, "y": 340, "w": 190, "h": 120, "text": "Bleached isn''t dead yet: corals can recover if the water cools within a few weeks."}], "edges": [{"id": "5eed0023-0012-4000-8000-000000000001", "from": {"shape": "5eed0022-0012-4000-8000-000000000002", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0012-4000-8000-000000000003", "x": 0, "y": 0}}, {"id": "5eed0023-0012-4000-8000-000000000002", "from": {"shape": "5eed0022-0012-4000-8000-000000000003", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0012-4000-8000-000000000004", "x": 0, "y": 0}}, {"id": "5eed0023-0012-4000-8000-000000000003", "from": {"shape": "5eed0022-0012-4000-8000-000000000004", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0012-4000-8000-000000000005", "x": 0, "y": 0}}, {"id": "5eed0023-0012-4000-8000-000000000004", "from": {"shape": "5eed0022-0012-4000-8000-000000000005", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0012-4000-8000-000000000006", "x": 0, "y": 0}}, {"id": "5eed0023-0012-4000-8000-000000000005", "from": {"shape": "5eed0022-0012-4000-8000-000000000006", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0012-4000-8000-000000000007", "x": 0, "y": 0}, "label": "yes"}, {"id": "5eed0023-0012-4000-8000-000000000006", "from": {"shape": "5eed0022-0012-4000-8000-000000000007", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0012-4000-8000-000000000002", "x": 0, "y": 0}, "label": "months to years", "dashed": true, "routing": "straight"}, {"id": "5eed0023-0012-4000-8000-000000000007", "from": {"shape": "5eed0022-0012-4000-8000-000000000006", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0012-4000-8000-000000000008", "x": 0, "y": 0}, "label": "no"}, {"id": "5eed0023-0012-4000-8000-000000000008", "from": {"shape": "5eed0022-0012-4000-8000-000000000008", "x": 0, "y": 0}, "to": {"shape": "5eed0022-0012-4000-8000-000000000009", "x": 0, "y": 0}}]}'::jsonb,
     1, 1, '5eed0000-0000-4000-8000-000000000003', '5eed0000-0000-4000-8000-000000000003', now() - interval '6 days', now() - interval '1 day')
ON CONFLICT DO NOTHING;

INSERT INTO presentations (id, board_id, space_id, title, doc, version, position, created_by, updated_by, created_at, updated_at) VALUES
    ('5eed0025-0000-4000-8000-000000000011', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000015', 'Group presentation: coral bleaching',
     '{"theme": "ocean", "slides": [{"id": "5eed0026-0011-4000-8000-000000000001", "layout": "title", "title": "Why reefs turn white", "body": "Coral bleaching: causes and recovery\n\nMARB 210 · Group 4", "aside": "", "notes": "Introduce everyone. We have ten minutes, including questions."}, {"id": "5eed0026-0011-4000-8000-000000000002", "layout": "content", "title": "What bleaching is", "body": "- Corals and their algae, the **zooxanthellae**, live as partners\n- Under stress, the coral **expels** the algae\n- Without them the white skeleton shows through, and the coral starts to starve", "aside": "", "notes": "Point at the photo on the next slide."}, {"id": "5eed0026-0011-4000-8000-000000000003", "layout": "columns", "title": "Healthy vs bleached", "body": "**Healthy**\n\n- Brown, green or gold\n- Algae make up to 90% of its food\n- Grows 1 to 3 cm a year", "aside": "**Bleached**\n\n- White skeleton showing\n- Living on its reserves\n- Can recover, if the stress ends soon", "notes": "Stress that bleached is not dead."}, {"id": "5eed0026-0011-4000-8000-000000000004", "layout": "section", "title": "What drives it", "body": "Heat, light and what washes off the land", "aside": "", "notes": ""}, {"id": "5eed0026-0011-4000-8000-000000000005", "layout": "content", "title": "The causes", "body": "1. **Marine heatwaves**: 1°C over the summer high for a few weeks is enough\n2. **Strong sunlight** in calm, clear water\n3. **Runoff**: sediment and fertiliser from farms\n4. **Acidification**: less carbonate to build skeletons", "aside": "", "notes": "Heat is by far the biggest one; the rest make it worse."}, {"id": "5eed0026-0011-4000-8000-000000000006", "layout": "content", "title": "What helps reefs recover", "body": "- Cutting runoff, so the water is clear and clean\n- Protecting **parrotfish** and **urchins**, which keep seaweed down\n- Growing heat-tolerant corals in nurseries and replanting them\n- Above all: cooler water, which means cutting emissions", "aside": "", "notes": "Sam: check this slide, as you said in #exam-2."}, {"id": "5eed0026-0011-4000-8000-000000000007", "layout": "content", "title": "Questions?", "body": "Our sources and notes are on the board: **Lecture notes** and the **Reef field guide**.", "aside": "", "notes": "Thank everyone."}]}'::jsonb,
     1, 0, '5eed0000-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000005', now() - interval '5 days', now() - interval '3 hours')
ON CONFLICT DO NOTHING;

INSERT INTO work_items (id, board_id, space_id, number, title, description, state, priority, assignee_id, due_on, created_by, created_at, updated_at) VALUES
    ('5eed0009-0000-4000-8000-000000000021', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000016', 1, E'Pick our presentation topic', E'We went with coral bleaching.', 'done', 'medium', '5eed0000-0000-4000-8000-000000000003', NULL, '5eed0000-0000-4000-8000-000000000003', now() - interval '10 days', now() - interval '1 day'),
    ('5eed0009-0000-4000-8000-000000000022', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000016', 2, E'Draft the slides', E'One slide each, then we merge.', 'in_progress', 'high', '5eed0000-0000-4000-8000-000000000005', current_date + 3, '5eed0000-0000-4000-8000-000000000003', now() - interval '10 days', now() - interval '1 day'),
    ('5eed0009-0000-4000-8000-000000000023', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000016', 3, E'Find two peer-reviewed sources', E'', 'todo', 'medium', '5eed0000-0000-4000-8000-000000000002', current_date + 5, '5eed0000-0000-4000-8000-000000000003', now() - interval '10 days', now() - interval '1 day'),
    ('5eed0009-0000-4000-8000-000000000024', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000016', 4, E'Practice run in the Study room', E'Time it: ten minutes, questions included.', 'todo', 'high', '5eed0000-0000-4000-8000-000000000001', current_date + 7, '5eed0000-0000-4000-8000-000000000003', now() - interval '10 days', now() - interval '1 day'),
    ('5eed0009-0000-4000-8000-000000000025', '5eed0006-0000-4000-8000-000000000004', '5eed000c-0000-4000-8000-000000000016', 5, E'Upload lab 3 photos to the field guide', E'', 'backlog', 'low', NULL, NULL, '5eed0000-0000-4000-8000-000000000003', now() - interval '10 days', now() - interval '1 day')
ON CONFLICT DO NOTHING;

UPDATE boards SET work_item_seq = 5 WHERE id = '5eed0006-0000-4000-8000-000000000004' AND work_item_seq < 5;

-- Meetings on the showcase board, so every real account sees some: quiz
-- night every Thursday at 7pm in the Study room (as planned in #exam-2),
-- and a one-off practice run of the group presentation a few days out
-- (moved on again whenever it's passed). Both leave your own answer open.
-- Seeding them turns meetings on for the board, only then, so turning them
-- off in Settings sticks across restarts. Ids 5eed0013-…11 and …12.
WITH added AS (
INSERT INTO board_meetings (id, board_id, title, notes, starts_at, duration_minutes, time_zone, repeat, channel_id, created_by, created_at)
SELECT '5eed0013-0000-4000-8000-000000000011', c.board_id, 'Quiz night',
       'Run the reef species quiz together before exam 2. Bring your flash card questions.',
       (date_trunc('week', now() AT TIME ZONE 'America/New_York') + interval '3 days 19 hours') AT TIME ZONE 'America/New_York',
       60, 'America/New_York', 'weekly', c.id, '5eed0000-0000-4000-8000-000000000001', now() - interval '4 days'
FROM board_channels c
WHERE c.board_id = '5eed0006-0000-4000-8000-000000000004' AND c.kind = 'voice' AND c.name = 'Study room'
ORDER BY c.created_at
LIMIT 1
ON CONFLICT DO NOTHING
RETURNING board_id
)
UPDATE boards SET show_meetings = true WHERE id IN (SELECT board_id FROM added);

INSERT INTO board_meetings (id, board_id, title, notes, starts_at, duration_minutes, time_zone, repeat, channel_id, created_by, created_at)
SELECT '5eed0013-0000-4000-8000-000000000012', c.board_id, 'Presentation practice run',
       'Time it: ten minutes, questions included. Sam walks us through the recovery slide.',
       (date_trunc('day', now() AT TIME ZONE 'America/New_York') + interval '4 days 17 hours') AT TIME ZONE 'America/New_York',
       45, 'America/New_York', 'none', c.id, '5eed0000-0000-4000-8000-000000000003', now() - interval '1 day'
FROM board_channels c
WHERE c.board_id = '5eed0006-0000-4000-8000-000000000004' AND c.kind = 'voice' AND c.name = 'Study room'
ORDER BY c.created_at
LIMIT 1
ON CONFLICT DO NOTHING;
UPDATE board_meetings
SET starts_at = (date_trunc('day', now() AT TIME ZONE 'America/New_York') + interval '4 days 17 hours') AT TIME ZONE 'America/New_York'
WHERE id = '5eed0013-0000-4000-8000-000000000012' AND starts_at < now();

-- Maya and sam are going to the next quiz night, jonah maybe; priya and
-- sam to the practice run.
INSERT INTO meeting_rsvps (meeting_id, occurs_at, user_id, answer)
SELECT m.id, next.starts, who.user_id, who.answer::meeting_answer
FROM board_meetings m
CROSS JOIN LATERAL (
    SELECT s AS starts FROM meeting_starts(m.starts_at, m.time_zone, m.repeat, m.repeat_until, now(), now() + interval '15 days') s
    ORDER BY s LIMIT 1
) next,
     (VALUES ('5eed0000-0000-4000-8000-000000000001'::uuid, 'going'),
             ('5eed0000-0000-4000-8000-000000000005'::uuid, 'going'),
             ('5eed0000-0000-4000-8000-000000000002'::uuid, 'maybe')) AS who (user_id, answer)
WHERE m.id = '5eed0013-0000-4000-8000-000000000011'
ON CONFLICT DO NOTHING;

INSERT INTO meeting_rsvps (meeting_id, occurs_at, user_id, answer)
SELECT m.id, m.starts_at, who.user_id, who.answer::meeting_answer
FROM board_meetings m,
     (VALUES ('5eed0000-0000-4000-8000-000000000003'::uuid, 'going'),
             ('5eed0000-0000-4000-8000-000000000005'::uuid, 'going')) AS who (user_id, answer)
WHERE m.id = '5eed0013-0000-4000-8000-000000000012'
ON CONFLICT DO NOTHING;

COMMIT;
