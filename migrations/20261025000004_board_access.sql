-- Who can find a board and how they get on it (models::board::Visibility,
-- JoinPolicy), set in its settings:
--   visibility   public: anyone can see its overview (name, description,
--                members) and posts can link it; private: only its
--                members and people invited onto it, and nobody can ask
--                to join.
--   join_policy  open: anyone signed in joins at once, in the default role;
--                request: they ask, and someone who lets people in answers
--                (what boards did until now); invite: invites only.
ALTER TABLE boards
    ADD COLUMN visibility TEXT NOT NULL DEFAULT 'public' CHECK (visibility IN ('public', 'private')),
    ADD COLUMN join_policy TEXT NOT NULL DEFAULT 'request' CHECK (join_policy IN ('open', 'request', 'invite'));
