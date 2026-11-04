# Guests

People can start a board without an account. To post it, share it or
open it on another device, they sign in, and the board moves to their
account.

## What a guest is

A `users` row with `is_guest = true`, an empty email and no username
(migration `20261105000001_guests.sql`). It's signed in by an ordinary
`ant_session` cookie, so it's tied to one browser (or one app install,
whose keychain holds the token). The session lasts
`db::guests::SESSION_DAYS` (a year). The daily job
(`db::guests::sweep`) deletes guests with no live session, and their
boards with them.

A guest is created on the first board. `/boards/new` shows signed-out
visitors a plain `PostForm` that posts to `/api/auth/guest/board`
(`routes/auth.rs`, `guest_board`). That route makes the guest and its
session if the browser has none, then starts the board through
`db::guests::create_board`, which makes it private and invite only. New
guests are capped site-wide per hour, and each guest at 10 boards.

## Who lets them in

The extractors in `backend::auth::session`:

| Extractor | Signed in | Guest | Signed out |
|---|---|---|---|
| `CurrentUser` | yes | 401 | 401 |
| `MaybeUser` | `Some` | `None` | `None` |
| `BoardUser` | yes | yes | 401 |
| `MaybeBoardUser` | `Some` | `Some` | `None` |

So everywhere outside boards a guest counts as signed out, and
`current_user` (and the UI's `use_me()`) is `None` for them. Board server
functions take `BoardUser`. That covers the content modules (`pages`,
`spaces`, `work_items`, `diagrams`, `slides`, `study`, `apps`,
`meetings`, and `channels` except voice) and, in `boards`, viewing,
the nav, the place, settings, name and look, pictures, and delete.
Joining, invites, members, roles, access, posts, MCP and voice stay
`CurrentUser`, and so does `create_board`, which guests reach through
the form route instead.

A guest can only be on boards they started, because everything that
puts someone on a board needs an account. That's why they may skip the
verified-email check (`require_verified`, `Actor::app`): nothing they do
reaches anyone else.

When adding a board server function, use `BoardUser` unless it reaches
other people or other boards.

## Signing in

Every sign-in and sign-up ends in `finish_sign_in`. Before starting the
new session, `adopt_guest` checks whether the browser's current session
is a guest's. If it is, it calls `merge_guest` (SQL, in the migration),
which:

1. deletes the guest's sessions, so the old cookie can't become a session
   for the account;
2. points every column that references `users(id)` from the guest to the
   account, found through `pg_constraint`, so new tables are covered
   without changes;
3. deletes the guest.

A table where the move would clash with a row the account already has
keeps the guest's rows, and they go with the guest. Boards stay private
after the move; the owner opens them up under **Settings → Access**.

## In the UI

A guest is `use_me().is_none()` on a board they're a member of.

- `/boards` lists their boards, with `components::GuestNote`. With no
  boards it offers to start one instead of sending them to sign in.
- The overview shows `GuestNote` and "Started by you", and no member
  list.
- The board's top bar shows **Sign in** (from `AccountLinks`) instead of
  the faces, and the overview has no Share. On phones, `PaneHeader` shows it in
  place of Messages and the inbox.
- Settings shows only General, Appearance and Delete (`Tab::for_guests`).
- A voice channel offers **Sign in to use voice**.
