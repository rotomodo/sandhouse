-- Dev-only example data: users (with bios and links), posts, comments,
-- likes, responses, direct chats (two from accepted responses, one message
-- request), friendships and boards, with what's inside two of them:
-- channels and their messages, project spaces (a todo board, pages and a
-- public wiki) and what's in them, with some page history, and meetings.
-- Then a showcase board for screenshots (a marine biology study group)
-- with every kind of space filled and meetings on, which every real
-- account joins. Last, more people and boards for Discover's search.
--
-- What spaces hold (pages, decks, quizzes, diagrams, slides, work items'
-- bodies) are documents, which SQL can't write: they're files in files/,
-- and what points into them (study progress, quiz scores, wikis' home
-- pages) is in after.sql. backend::seed runs the three in that order, in
-- one transaction.
--
-- Not a migration: sqlx would record it in _sqlx_migrations, the app's
-- embedded migrator (which only knows migrations/) would then refuse to
-- start, and every edit here would break its checksum. Instead the dev
-- worker seeds on every start (DEV_SEED). That's safe because every row
-- has a fixed id and inserts skip rows that exist, so edit freely; to see
-- an edit to an existing row, delete the row (or the whole database
-- volume) first.
--
-- Run by hand: docker exec ant_dev_worker /worker-target/debug/ant-worker seed /app/seed
--
-- Ids are fixed so they're recognisable, and grouped by table:
--   users 5eed0000-…, posts 5eed0001-…, responses 5eed0002-…,
--   comments 5eed0003-…, direct chats 5eed0004-…, their messages 5eed0005-…,
--   boards 5eed0006-…, channels 5eed0007-…, channel messages 5eed0008-…,
--   work items 5eed0009-…, pages 5eed000a-…, notifications 5eed000b-…,
--   spaces 5eed000c-…, meetings 5eed0013-…
-- Times are relative to the first run, so the data looks recent.
--
-- The seeded users have no linked Google identity and can't sign in; they're
-- there to fill the pages you browse as yourself.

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
-- it. Sam's is partial, further down.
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
-- what goes in them finds its space by board and kind (space_of; the
-- seeder puts files/<board>/<kind>/ in the same one).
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

-- Each work item's body (title, description, checklists) is a document
-- too, with the same id: files/<board>/todo/<id>.sitem. Keep the title and
-- description here the same as the file's.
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

-- A short thread on the crash.
INSERT INTO work_item_comments (id, board_id, work_item_id, author_id, body, created_at) VALUES
    ('5eed0033-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000003',
     'Got it again: both pressed reset within a frame. Log is in #bugs.', now() - interval '18 hours'),
    ('5eed0033-0000-4000-8000-000000000002', '5eed0006-0000-4000-8000-000000000001', '5eed0009-0000-4000-8000-000000000004', '5eed0000-0000-4000-8000-000000000001',
     '@priya thanks! I think the reload needs a lock. I''ll try that tonight.', now() - interval '16 hours')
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
-- first (a card learned, some waiting, one due now) and a quiz taken
-- (after.sql). Fixed ids: 5eed0010 the space, 5eed0011 decks (and, from
-- …101, quiz attempts; from …201, saved quizzes).
INSERT INTO spaces (id, board_id, kind, title, emoji, position, created_by, created_at) VALUES
    ('5eed0010-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', 'study',
     'Learning Godot', '🧠', 10, '5eed0000-0000-4000-8000-000000000001', now() - interval '30 hours')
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
INSERT INTO spaces (id, board_id, kind, title, emoji, position, created_by, created_at) VALUES
    ('5eed0020-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', 'diagram',
     'Game design', NULL, 11, '5eed0000-0000-4000-8000-000000000001', now() - interval '20 hours')
ON CONFLICT DO NOTHING;

-- A slide space on the puzzle game's board, with the playtest pitch.
INSERT INTO spaces (id, board_id, kind, title, emoji, position, created_by, created_at) VALUES
    ('5eed0024-0000-4000-8000-000000000001', '5eed0006-0000-4000-8000-000000000001', 'slides',
     'Slides', NULL, 12, '5eed0000-0000-4000-8000-000000000001', now() - interval '18 hours')
ON CONFLICT DO NOTHING;

-- A showcase board for screenshots (the App Store's, the site's): a study
-- group for a marine biology course, with something in every kind of
-- space: lecture notes, a public field guide wiki, flash cards and a
-- quiz, diagrams, a slide deck and a todo list. Seeded users can't sign
-- in, so every real account (not 5eed…, not a guest) is added as an
-- editor, and gets some study progress (after.sql): sign in, then restart
-- the worker (or seed by hand, above) to be added.
-- Fixed ids: the board 5eed0006-…04; spaces 5eed000c-…11 to …16; pages
-- 5eed000a-…21 on; decks 5eed0011-…11 on (its quiz …211); diagrams
-- 5eed0021-…11 on (their shapes and arrows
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

-- For Discover's search (People and Boards): more people, some with
-- partial profiles (listed all the same), one hidden from Find people and
-- one with no profile at all (neither listed); and public boards with
-- descriptions to search, one invite only, one anyone can join, and a
-- private one that must never show. tests/db/discover_seed.rs searches
-- them. Fixed ids: users 5eed0000-…07 to …0c, boards 5eed0006-…05 to
-- …0a, their channels 5eed0007-…0b on, a post 5eed0001-…0a.
INSERT INTO users (id, username, email, bio, social_links, created_at) VALUES
    ('5eed0000-0000-4000-8000-000000000007', 'ines', 'ines@ant.test',
     'Rail nerd. I plan trips around night trains and keep spreadsheets of timetables.', '{}', now() - interval '18 days'),
    ('5eed0000-0000-4000-8000-000000000008', 'tomas', 'tomas@ant.test',
     'Former chemistry teacher, now building ed-tech. Happy to talk pedagogy any time.', '{}', now() - interval '16 days'),
    ('5eed0000-0000-4000-8000-000000000009', 'aiko', 'aiko@ant.test', NULL, '{}', now() - interval '14 days'),
    ('5eed0000-0000-4000-8000-00000000000a', 'ravi', 'ravi@ant.test',
     'Data engineer. Weekends go to open-source climate tooling.', '{}', now() - interval '12 days'),
    ('5eed0000-0000-4000-8000-00000000000b', 'nora', 'nora@ant.test',
     'Just looking around for now. I like knitting and board games.', '{}', now() - interval '9 days'),
    ('5eed0000-0000-4000-8000-00000000000c', 'kwame', 'kwame@ant.test',
     'Keeps to himself. Writes Rust compilers for fun.', '{}', now() - interval '7 days')
ON CONFLICT DO NOTHING;

-- Partial: sam says only what he's good at, ines only who she is and what
-- she wants to work on, aiko only what she's good at. Finished: tomas,
-- ravi, and kwame (who's hidden). Nora has none.
INSERT INTO user_match_profiles
    (user_id, member, school, major, grad_year, works_on, good_at, utc_offset, open_to_partner) VALUES
    ('5eed0000-0000-4000-8000-000000000005', NULL, '', '', NULL,
     '', 'Drawing, interviewing strangers and print layout', 60, true),
    ('5eed0000-0000-4000-8000-000000000007', 'student', 'TU Delft', 'Transport engineering', 2027,
     'A map of every night train in Europe', '', 60, true),
    ('5eed0000-0000-4000-8000-000000000008', 'founder', '', '', NULL,
     'An AI tutor that helps high school students with chemistry homework',
     'Teaching, product and pitching to schools', -300, true),
    ('5eed0000-0000-4000-8000-000000000009', NULL, '', '', NULL,
     '', 'Illustration, character design and 2D animation', 540, true),
    ('5eed0000-0000-4000-8000-00000000000a', 'professional', '', '', NULL,
     'Open-source tools for cleaning public climate datasets',
     'Python, PostGIS and cloud infrastructure', 330, true),
    ('5eed0000-0000-4000-8000-00000000000c', 'builder', '', '', NULL,
     'A tiny Rust compiler for teaching', 'Compilers and type systems', 0, false)
ON CONFLICT DO NOTHING;

INSERT INTO user_interests (user_id, intent) VALUES
    ('5eed0000-0000-4000-8000-000000000007', 'find_people'),
    ('5eed0000-0000-4000-8000-000000000008', 'find_people'),
    ('5eed0000-0000-4000-8000-000000000009', 'find_people'),
    ('5eed0000-0000-4000-8000-00000000000a', 'find_people'),
    ('5eed0000-0000-4000-8000-00000000000b', 'looking'),
    ('5eed0000-0000-4000-8000-00000000000c', 'find_people')
ON CONFLICT (user_id) DO UPDATE SET intent = EXCLUDED.intent WHERE user_interests.intent IS NULL;

-- The first three boards were made from posts, with no description; give
-- them one (only while they still have none).
UPDATE boards b SET description = v.description
FROM (VALUES
    ('5eed0006-0000-4000-8000-000000000001'::uuid,
     'An asymmetric co-op puzzle game in Godot: one player sees the room, the other the rules. Playtests every Tuesday.'),
    ('5eed0006-0000-4000-8000-000000000002'::uuid,
     'Senior capstone predicting bus bunching from GTFS-realtime feeds, with charts the city can read.'),
    ('5eed0006-0000-4000-8000-000000000003'::uuid,
     'An offline-first invoicing app for freelancers, plus its Flutter companion.')
) AS v (id, description)
WHERE b.id = v.id AND b.description = '';

INSERT INTO boards (id, owner_id, name, description, join_policy, visibility, created_at, updated_at) VALUES
    ('5eed0006-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000008', 'ChemTutor',
     'An AI tutor that walks high school students through chemistry problems step by step. Looking for teachers to write problem sets and someone for the front end.',
     'request', 'public', now() - interval '15 days', now() - interval '1 day'),
    ('5eed0006-0000-4000-8000-000000000006', '5eed0000-0000-4000-8000-00000000000a', 'Open Climate Data Tools',
     'Command-line tools and notebooks for cleaning public weather and emissions datasets. Anyone can join and pick up an issue.',
     'open', 'public', now() - interval '11 days', now() - interval '3 days'),
    ('5eed0006-0000-4000-8000-000000000007', '5eed0000-0000-4000-8000-000000000009', 'The Lighthouse Keeper',
     'A weekly webcomic about a lighthouse keeper and her clockwork robot. Writing, inking and colouring together.',
     'request', 'public', now() - interval '13 days', now() - interval '5 days'),
    ('5eed0006-0000-4000-8000-000000000008', '5eed0000-0000-4000-8000-000000000007', 'Night trains of Europe',
     'Mapping every night train route in Europe from open timetable data, with a trip planner on top.',
     'invite', 'public', now() - interval '17 days', now() - interval '8 days'),
    ('5eed0006-0000-4000-8000-000000000009', '5eed0000-0000-4000-8000-00000000000c', 'Compiler scratchpad',
     'Private notes on a toy Rust compiler. Never on Discover.',
     'invite', 'private', now() - interval '6 days', now() - interval '6 days'),
    ('5eed0006-0000-4000-8000-00000000000a', '5eed0000-0000-4000-8000-000000000002', 'Transit data reading group',
     'We read one transport planning or open data paper a week and talk it through on Thursdays.',
     'open', 'public', now() - interval '20 days', now() - interval '4 days')
ON CONFLICT DO NOTHING;

-- Owners as owners; a few members so the counts differ, and sam asking to
-- join ChemTutor.
INSERT INTO board_members (board_id, user_id, role, requested_at, joined_at) VALUES
    ('5eed0006-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000008', 'owner', now() - interval '15 days', now() - interval '15 days'),
    ('5eed0006-0000-4000-8000-000000000005', '5eed0000-0000-4000-8000-000000000005', 'collaborator', now() - interval '1 day', NULL),
    ('5eed0006-0000-4000-8000-000000000006', '5eed0000-0000-4000-8000-00000000000a', 'owner', now() - interval '11 days', now() - interval '11 days'),
    ('5eed0006-0000-4000-8000-000000000006', '5eed0000-0000-4000-8000-000000000002', 'collaborator', now() - interval '9 days', now() - interval '9 days'),
    ('5eed0006-0000-4000-8000-000000000006', '5eed0000-0000-4000-8000-000000000003', 'collaborator', now() - interval '8 days', now() - interval '8 days'),
    ('5eed0006-0000-4000-8000-000000000007', '5eed0000-0000-4000-8000-000000000009', 'owner', now() - interval '13 days', now() - interval '13 days'),
    ('5eed0006-0000-4000-8000-000000000007', '5eed0000-0000-4000-8000-000000000005', 'editor', now() - interval '12 days', now() - interval '12 days'),
    ('5eed0006-0000-4000-8000-000000000008', '5eed0000-0000-4000-8000-000000000007', 'owner', now() - interval '17 days', now() - interval '17 days'),
    ('5eed0006-0000-4000-8000-000000000009', '5eed0000-0000-4000-8000-00000000000c', 'owner', now() - interval '6 days', now() - interval '6 days'),
    ('5eed0006-0000-4000-8000-00000000000a', '5eed0000-0000-4000-8000-000000000002', 'owner', now() - interval '20 days', now() - interval '20 days'),
    ('5eed0006-0000-4000-8000-00000000000a', '5eed0000-0000-4000-8000-000000000007', 'collaborator', now() - interval '15 days', now() - interval '15 days')
ON CONFLICT DO NOTHING;

-- Every board's #general and voice channel, as making one adds them.
INSERT INTO board_channels (id, board_id, kind, name, created_at)
SELECT v.id, v.board_id, v.kind::channel_kind, v.name, b.created_at + v.after
FROM (VALUES
    ('5eed0007-0000-4000-8000-00000000000b'::uuid, '5eed0006-0000-4000-8000-000000000005'::uuid, 'text', 'general', interval '0'),
    ('5eed0007-0000-4000-8000-00000000000c'::uuid, '5eed0006-0000-4000-8000-000000000005'::uuid, 'voice', 'Lounge', interval '1 second'),
    ('5eed0007-0000-4000-8000-00000000000d'::uuid, '5eed0006-0000-4000-8000-000000000006'::uuid, 'text', 'general', interval '0'),
    ('5eed0007-0000-4000-8000-00000000000e'::uuid, '5eed0006-0000-4000-8000-000000000006'::uuid, 'voice', 'Lounge', interval '1 second'),
    ('5eed0007-0000-4000-8000-00000000000f'::uuid, '5eed0006-0000-4000-8000-000000000007'::uuid, 'text', 'general', interval '0'),
    ('5eed0007-0000-4000-8000-000000000010'::uuid, '5eed0006-0000-4000-8000-000000000007'::uuid, 'voice', 'Lounge', interval '1 second'),
    ('5eed0007-0000-4000-8000-000000000011'::uuid, '5eed0006-0000-4000-8000-000000000008'::uuid, 'text', 'general', interval '0'),
    ('5eed0007-0000-4000-8000-000000000012'::uuid, '5eed0006-0000-4000-8000-000000000008'::uuid, 'voice', 'Lounge', interval '1 second'),
    ('5eed0007-0000-4000-8000-000000000013'::uuid, '5eed0006-0000-4000-8000-000000000009'::uuid, 'text', 'general', interval '0'),
    ('5eed0007-0000-4000-8000-000000000014'::uuid, '5eed0006-0000-4000-8000-000000000009'::uuid, 'voice', 'Lounge', interval '1 second'),
    ('5eed0007-0000-4000-8000-000000000015'::uuid, '5eed0006-0000-4000-8000-00000000000a'::uuid, 'text', 'general', interval '0'),
    ('5eed0007-0000-4000-8000-000000000016'::uuid, '5eed0006-0000-4000-8000-00000000000a'::uuid, 'voice', 'Lounge', interval '1 second')
) AS v (id, board_id, kind, name, after)
JOIN boards b ON b.id = v.board_id
WHERE NOT EXISTS (SELECT 1 FROM board_channels c WHERE c.board_id = v.board_id AND c.name = v.name)
ON CONFLICT DO NOTHING;

-- A post about ChemTutor, so its card has one open post.
INSERT INTO posts (id, author_id, kind, status, title, body, looking_for, board_id, created_at, updated_at) VALUES
    ('5eed0001-0000-4000-8000-00000000000a', '5eed0000-0000-4000-8000-000000000008', 'education', 'open',
     'Chemistry teachers wanted for an AI tutor',
     'ChemTutor explains stoichiometry and balancing equations one step at a time. I need teachers to write '
     'and check problem sets, and someone who enjoys front-end work to make the step view feel friendly.',
     '{"Teaching","Chemistry","Frontend"}', '5eed0006-0000-4000-8000-000000000005',
     now() - interval '20 hours', now() - interval '20 hours')
ON CONFLICT DO NOTHING;
