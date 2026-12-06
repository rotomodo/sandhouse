# Webhooks

Other apps and services (uptime monitors, CI, deploy scripts) post into a
board's text channel through a webhook, as they would into Discord or
Slack. Anything that can send to a Discord or Slack incoming webhook can
send to one of ours.

| What | Where |
|------|-------|
| Wire types, name and thread key checks | `crates/models/src/webhook.rs` |
| Tables, the `is_app` user, the permission | `migrations/20261229000001_webhooks.sql` |
| Queries | `crates/backend/src/db/webhooks.rs` |
| Making, changing and posting (`actions::webhooks`) | `crates/backend/src/actions/webhooks.rs` |
| Discord's and Slack's bodies as Markdown | `crates/backend/src/webhooks.rs` |
| The addresses they post to | `crates/backend/src/routes/webhooks.rs` |
| Server functions for settings | `crates/api/src/webhooks.rs` |
| The Integrations tab | `crates/ui/src/pages/board/settings/integrations.rs` |

## Who may

Making, renaming, moving, giving a new address and deleting take
`Permission::Integrations` (`integrations.manage`): admins and the
owner by default, and any role a board had changed that could change its
settings (the migration gave it to them). The Integrations tab shows for
those who have it. Guests can't: the server functions take `CurrentUser`.

Posting takes only the address, `/api/webhooks/<id>/<secret>`, as on
Discord and Slack. The secret is kept hashed (`hash_token`), shown once
when the webhook is made or given a new address. A board has at most
`WebhookInput::MAX_PER_BOARD`, and each posts at most 600 messages an
hour (`rate_limits`, bucket `webhook`).

## Apps: who a webhook posts as

Each webhook has a `users` row of its own (`is_app`), made with it and
named after it, so its messages are ordinary `channel_messages` rows with
an author: apps that predate webhooks read them as anyone's. An app:

- has no email (`''`, like a guest's) and never signs in;
- may share its name with a person or another app (the username index
  leaves apps out);
- isn't found by `db::users::find_by_id` or `find_profile`, so it has no
  profile and can't be messaged, befriended or added to a board;
- is left out of the admin page's lists and counts;
- isn't on any board, so it's mentioned by nobody and its messages notify
  as anyone's do.

`ChannelMessage::from_app` marks its messages; the chat shows an App
badge and no profile link for them. Renaming a webhook renames its app,
so its old messages read the new name. Deleting a webhook keeps its app
and what it posted. When a channel or board goes, its webhooks go with
it, and their apps stay (with no messages left), unseen.

Anything new that lists or looks up people should leave apps out
(`NOT is_app`), as it would guests.

## What they can send

`crate::webhooks` makes a body into a chat message, Markdown:

- **Discord's shape**, at the plain address: `content` (already
  Markdown), and `embeds`, each a quote of its author, linked title,
  description, fields and footer. `?wait=true` answers with the message
  (`id`, `channel_id`, `content`, `timestamp`); otherwise 204. Errors are
  JSON `{"message", "code"}`.
- **Slack's shape**, at the address plus `/slack`: `text`, or `blocks`
  in its place (headers, sections and their fields, context), then
  `attachments` (pretext, then a quote of the rest). Slack's markup
  becomes Markdown (`*bold*`, `~struck~`, `<url|label>`, `<!here>`,
  `&amp;`), except in code. It answers `ok`.

What a message can't hold is dropped (colors, pictures, Discord's
`username` and `avatar_url`, buttons) and a message too long is cut to
`ChannelMessage::MAX_BODY`. An empty one is refused (400). Bodies over
64 KiB are refused before they're read.

## Threads

A message may carry a thread key: `thread_key` in either shape, or
`?thread_key=` on the address for senders whose body is fixed. The first
message with a key starts a thread (`channel_webhook_threads` remembers
it); later ones with that key are replies in it. If that first message
was deleted, or the webhook moved channels since, the next one starts a
new thread. An alert's updates (acknowledged, resolved) stay under it
this way: give each the incident's id as its key.

## Not done yet

- A picture for a webhook (apps show the default insect).
- Webhooks out: telling other services when something happens on a
  board (signed requests, retried from a queue).
- Bots that read and answer, and anything specific to one service.
- Sweeping away apps whose webhook and messages are all gone.
