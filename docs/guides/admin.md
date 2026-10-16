# Admins and moderation

Who can review reports and suspend accounts, and how.

## Making someone an admin

Admins are accounts with `users.is_superuser`. There's no button for it, on
purpose; set it in the database, against their sign-in email:

```sh
# dev
docker exec ant_dev_db psql -U ant -d ant \
  -c "UPDATE users SET is_superuser = true WHERE lower(email) = lower('you@example.com')"
```

In production, run the same `UPDATE` against the production database. They
see **Admin** in the settings sidebar after their next page load, and the
page is at `/admin`. Everyone else gets nothing there; the admin endpoints
answer non-admins with 404 or `None` (see `src/api/admin.rs`).

## What admins can do

- **Dismiss** a report: nothing happens to the content. It closes every open
  report on the same thing.
- **Remove** the reported post, comment or message (whoever wrote it), and
  close its reports.
- **Suspend** the account the report is about: its sessions end, it can't
  sign in (Google, password or reset), and its profile, posts, comments and
  people-suggestions disappear. Admin accounts can't be suspended.
- **Lift a suspension** from the list at the bottom of the page.

Each report keeps the reported text as it was (`reports.excerpt`), so what
was reported can still be judged after the author edits or deletes it.

## What blocking does

`db::blocks` is the single source. A block works both ways for anything that
reaches the other person: messages (new and existing conversations), friend
requests, comments, responses to posts and asking to join their boards; and
for seeing each other's posts, comments and profile suggestions. A blocked
person opening the blocker's profile gets "nobody here". Only the blocker can
unblock (from the profile, or Settings → Account → Blocked people).

Not covered yet: two people who blocked each other but are both on the same
board still see each other's messages in its channels.
