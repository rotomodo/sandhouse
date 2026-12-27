# Admins and moderation

Who can review reports, suspend accounts and look through them, and how.

## Making someone an admin

Admins are accounts with `users.is_superuser`. There's no button for it, on
purpose.

**By email domain.** With `ADMIN_EMAIL_DOMAIN=rotomodo.com` in the server's
environment (`.env` in production), every account whose email is at
exactly that domain becomes an admin on its next signed-in request, once the
email is verified (by the emailed link, or by signing in with Google). Only
someone who can open that inbox gets in; `ray@notrotomodo.com` and
`ray@mail.rotomodo.com` don't match. It only ever grants: someone who leaves,
or moves their account to another address, stays an admin until removed by
hand (below). See `crates/backend/src/auth/admin_domain.rs`.

**By hand**, for anyone else, set it in the database against their sign-in
email:

```sh
# dev
docker exec ant_dev_db psql -U ant -d ant \
  -c "UPDATE users SET is_superuser = true WHERE lower(email) = lower('you@example.com')"
```

In production, run the same `UPDATE` against the production database. They
see **Admin** in the settings sidebar after their next page load, and the
pages are under `/admin`. Everyone else gets nothing there; the admin endpoints
answer non-admins with 404 or `None` (see `crates/api/src/admin.rs`).

The pages are only in the web app. The desktop and iOS apps are built
without them (their pages, styles, server functions and types; see
[the workspace](workspace.md#features)), and show "This is on the
SandHouse website" at any `/admin` address instead, with a button to open it there.

To take it away, set `is_superuser = false` the same way. An account whose
verified email is still at `ADMIN_EMAIL_DOMAIN` would get it straight back on
its next request, so for those also clear `email_verified`: they'd have to
confirm the address again, which someone who no longer has the inbox can't.

```sql
UPDATE users SET is_superuser = false, email_verified = false
 WHERE lower(email) = lower('them@rotomodo.com');
```

## The admin pages

They're laid out like Django's admin: a sidebar of sections, a trail back
up over each page, lists narrowed by filters down the right, and a page
for each account. Filters and windows live in the address, so a filtered
list can be linked to. The code is `crates/ui/src/pages/admin/`, one file
per section, the routes are under `/admin` in `crates/ui/src/route.rs`, the
styles are `admin.css`.

| Page | What's on it |
|---|---|
| **Overview** `/admin` | Totals (accounts, verified, new this week and month, guests), open reports, the past 30 days' sign-ups by source |
| **Reports** `/admin/reports` | Open reports, oldest first, with what can be done about each (below) |
| **Suspended** `/admin/suspended` | Suspended accounts, and lifting a suspension |
| **Users** `/admin/users` | Every signed-up account (below) |
| An account `/admin/users/<id>` | Everything the list has, plus its boards, sessions, friends, posts and reports |
| **Sign-up sources** `/admin/sources` | Which `?src=` links brought people and how far they got ([sign-up sources](signup-sources.md)) |

## Reports

- **Dismiss** a report: nothing happens to the content. It closes every open
  report on the same thing.
- **Remove** the reported post, comment or message (whoever wrote it), and
  close its reports.
- **Suspend** the account the report is about: its sessions end, it can't
  sign in (Google, password or reset), and its profile, posts, comments and
  people-suggestions disappear. Admin accounts can't be suspended.
- **Lift a suspension** on the Suspended page, or the account's own page.

Each report keeps the reported text as it was (`reports.excerpt`), so what
was reported can still be judged after the author edits or deletes it.
A reported message is any chat's (a direct chat's, or a board channel's
that the reporter sees); removing it empties it as its author deleting it
would (`db::channels::remove`), so a thread under it stays.

## Users

Every signed-up account, newest first, 50 at a time (**Show more** goes on
from the oldest shown). Guests and app users aren't listed. Each row has
the account's email, badges (admin, suspended, unverified, verified
student), when it joined, its sign-up source, how it signs in, its
onboarding answer and Find people "I'm a…" and school, how many boards
it's in, and when its newest session began (blank once every session is
gone).

Narrow it with the search (part of the email or username) and the filters:
source (each tag seen, or no tag), sign-in (password, Google, Apple),
status (admin, suspended, unverified, verified student) and when it
joined. Every filter holds at once. They're `models::admin::UserFilter`,
read from the address by the page and again by the server from the same
strings.

It's read-only. The queries are `db::users::for_admin`,
`db::users::admin_detail` and `db::users::counts`; the sources' are in
`db::signup_sources`. To show another table, add a query to its `db`
module, a server function in `crates/api/src/admin.rs` that answers
non-admins with `None`, and a page in `crates/ui/src/pages/admin/` with
its route and an entry in `AdminNav` (and a stand-in in
`pages/website.rs` for the apps). Anything that changes data goes through
`backend::actions` like any other change, never a general table editor:
that rule is why there's no Django-style admin crate here. The ones there
are (`axum-admin`, `adminx`) edit tables directly through SeaORM.

## What blocking does

`db::blocks` is the single source. A block works both ways for anything that
reaches the other person: messages (new and existing direct chats), friend
requests, comments, responses to posts and asking to join their boards; and
for seeing each other's posts, comments and profile suggestions. A blocked
person opening the blocker's profile gets "nobody here". Only the blocker can
unblock (from the profile, or Settings → Account → Blocked people).

Not covered yet: two people who blocked each other but are both on the same
board still see each other's messages in its channels.

## The content filter

`models::safety::check_text` turns text away before it's saved, with an
error asking to reword it. It's what App Review's guideline 1.2 calls "a
method for filtering objectionable material". It runs from the
`validate` functions of posts (title, description, skills), comments,
responses, direct and channel messages, channel names, board names and
descriptions, usernames, bios and match cards, so anything that calls
those (server functions, actions, the MCP tools) gets it.

- **Server only.** It needs `models`' `server` feature (the rustrict
  crate and its word lists, which would add to the wasm). In the browser
  `check_text` passes everything, and the server's error shows instead.
- **Severe only:** the offensive, sexual and mean categories at rustrict's
  severe level. That catches slurs (including "f4ggot" and spaced-out
  spellings), sexual content and "kill yourself", and lets everyday
  swearing through, along with words that only look bad ("Scunthorpe",
  "homo sapiens", "Moby Dick"). Moderate would block "breast cancer".
- **Not perfect either way.** Some slurs get past it, so reports still
  matter, and a few legitimate phrases are blocked ("rape crisis center",
  "vagina health app"). Each blocked case seen in practice belongs in
  the tests in `crates/models/src/safety.rs`, whatever's decided about it.
- **Existing content isn't rechecked.** It only runs on save, edits
  included.
- Pages, wikis, slides, diagrams, study decks and LaTeX documents aren't
  filtered yet. Public wikis are the gap that matters for review.
