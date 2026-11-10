# Uploaded files, and R2

Where the bytes of everything people upload go (Cloudflare R2, or
Postgres without it), how they're served and cleared out, how files are
attached to messages, and how to set up R2. Postgres only keeps what
describes a file (its type, name, size, who may see it) and the key of
its object.

What's an object: avatars, post pictures, a board's picture and
background, pictures on cards, pages, work items and slides
(`card_images`), files sent in channels and chats, and LaTeX documents'
files that aren't text (figures, fonts) and their compiled PDFs. What
isn't: text (pages, LaTeX sources, messages), shared documents' edit logs,
and link icons (favicons of a few KB, `link_sites`).

## Keys

`backend::files::keys` makes every key, from ids only, so nothing a person
typed ends up in one:

| Key | Table |
|---|---|
| `users/<user>/avatar/<uuid>` | `user_avatars` |
| `users/<user>/posts/<id>` | `post_images` |
| `boards/<board>/<icon\|background>/<uuid>` | `board_images` |
| `boards/<board>/pictures/<id>` | `card_images` |
| `boards/<board>/channels/<channel>/<id>` | `channel_files` |
| `chats/<channel>/<id>` | `channel_files`, in a direct chat (on no board) |
| `boards/<board>/latex/<doc>/files/<uuid>` | `latex_uploads` (`object_key`, its size in `data_size`) |
| `boards/<board>/latex/<doc>/builds/<uuid>` | `latex_builds` (`pdf_key`) |

Files sent in channels before this layout keep their `channel-files/<id>`
keys: each row says where its object is.

Two rules make caching easy:

- **A key is never written twice.** A new avatar, board picture, LaTeX
  file or PDF gets a new key and the old object is deleted, so any copy of
  any object can be kept for good.
- **Everything of a board is under `boards/<id>/`**, a person's own
  under `users/<id>/`, and a direct chat's (two people, no board) under
  `chats/<id>/`. A CDN in front of the bucket can then let a reader
  into a whole board with one rule or one token, and a board's objects can
  be listed or purged by prefix.

## Where the bytes go

`backend::files::FileStore`, made once at start (`AppState::files`):

- **R2**, when its variables are set (below). The app uploads with a
  signed `PUT` (`rusty-s3` signs, the backend's `reqwest` sends); the
  bucket stays private.
- **Postgres** (`stored_objects`, by the same key), when none of them are:
  a dev machine or CI works without credentials. The app logs a warning
  at start. Some of the variables but not all is an error, so a typo
  doesn't quietly fall back.

Every upload does the same three steps: make the key, `files.put` the
bytes, then write the row with the key. If the row can't be written,
`files.discard` deletes the object again.

### Moving to R2

Bytes kept in Postgres before R2 was set up (including everything from
before migration `20261128000001_object_storage`, which moved the old
`BYTEA` columns into `stored_objects`) move to R2 in the background:
`jobs::stored_files` takes one at a time (`FOR UPDATE SKIP LOCKED`),
uploads it, and deletes it from Postgres in the same transaction. Until
none are left, the app looks in `stored_objects` first when serving
(`FileStore::watch_waiting` checks every minute and stops once it's
empty).

## Serving

Each kind keeps its own route, which checks who's asking and then calls
`FileStore::serve`:

| Route | Who | `Access` |
|---|---|---|
| `/api/users/{id}/avatar?v=` | anyone | `Public` |
| `/api/post-images/{id}` | anyone | `Public` |
| `/api/board-images/{board}/{kind}?v=` | anyone | `Public` |
| `/api/card-images/{id}` | the board's members, or anyone once it's in something public | `Private` |
| `/api/channel-files/{id}` | those who see the channel (and the uploader, before it's sent) | `Private` |
| `/api/boards/{board}/latex/{doc}/raw?path=` | those who see the document | `Private` |

- **From R2**: a 302 to a signed link, which also tells R2 the type,
  `Content-Disposition` and `Cache-Control` to answer with. The bytes come
  from R2, never through the app. The link is signed at a time rounded
  down: the start of the day for `Public` (good for 7 days, R2's most),
  the start of the hour for `Private` (good for 2 hours). So every request
  in that time gets the same link, the browser's cache keeps what it read,
  and the redirect itself is cached until a minute before the link ends.
  The flip side: someone who loses access keeps a private link they
  already had for 2 hours at most.
- **From Postgres**: the bytes, with `nosniff` and a sandboxing CSP.

The LaTeX PDF (`/api/boards/{board}/latex/{doc}/pdf`) is the exception: pdf.js
fetches it, and a redirect to R2 would need CORS on the bucket, so the app
reads it (`FileStore::get`) and answers the bytes itself. Compiling and
MCP's `read_file` (with a LaTeX `path`) read objects the same way.

Only pictures (JPEG, PNG, GIF) are shown in place (`inline`); everything
else is `attachment` as `application/octet-stream`
(`files::disposition`, `files::served_type`), so an uploaded HTML or SVG
page downloads rather than runs; it's on R2's origin anyway. In the apps,
the `/api` proxy (`ui::native::use_api_proxy`) follows the redirect
(dropping our cookie on the way to R2) and passes `Content-Disposition`
on.

### A CDN later

Nothing in the app has to change for one. Put a custom domain with a
Worker in front of the bucket, and have `FileStore::serve` redirect there
instead of to a signed R2 link: `Public` objects (`users/…`, board
pictures) can be served to anyone, and for `boards/<id>/…` the app hands
out a short token for the prefix it has just checked, which the Worker
checks. Since keys never change, the CDN can cache every object for good
and ignore the token in its cache key.

## Clearing out

Postgres can't reach R2, and an object whose row is gone may still be
needed (a restore of the board's history can bring a LaTeX file back, and
a snapshot keeps the files it saw), so nothing is deleted at once. A
trigger (`stored_object_gone`) on every table with a key fires when a row
is deleted (one at a time, or with its message, channel, document or
board) or gets a new key, and queues the old key in `stored_files_gone`.

The background job `jobs::stored_files`, every 10 minutes, deletes channel
files uploaded more than a day ago and never sent (`prune_unsent`), moves
waiting objects to R2, then clears the queue (`FileStore::clear_gone`):
each key queued over an hour ago is deleted, from Postgres and R2, unless
something can still bring it back (`object_in_use`: a LaTeX upload or a
snapshot points at it), in which case it just leaves the queue; it's
queued again when that goes. The hour lets a snapshot being written note
the files it needs. One that fails stays for next time. See
[Background jobs](background-jobs.md) and [Board history](board-history.md).

Pictures for posts and cards that nothing shows any more aren't cleared
out yet (they have no owner row to delete).

## Files in channels

1. **Attaching** (the paper clip in the message box, or dropping files on
   it) uploads each file at once, on its own:
   `api::channels::upload_channel_file`, with the file as the body and its
   name in the query, like a LaTeX file's upload. Up to
   `ChannelFile::MAX_BYTES` (10 MB) each, `ChannelFile::HOURLY_LIMIT` a
   person an hour, `ChannelMessage::MAX_FILES` a message.
2. **Getting it ready** (`backend::files::prepare`): the type comes from
   the bytes, never the name. JPEG, PNG and WebP are redrawn
   (`images::process`, fitting 4096 px a side), which drops EXIF, GPS
   included, and the name's extension is made to match. GIFs are kept as
   sent, to keep moving. Anything else is kept as sent, as
   `application/octet-stream`, and its name cleaned
   (`ChannelFile::clean_name`).
3. **Waiting**: the row in `channel_files` has no `message_id` yet, and
   only its uploader can fetch it (for the thumbnail above the box). The ×
   takes it back (`discard_channel_file`).
4. **Sending** (`send_channel_message_with_files`) puts the waiting files
   on the new message in the same transaction, in the order attached; if
   any isn't the sender's, in this channel and still waiting, nothing is
   sent. A message may be files alone, with no text.
   `send_channel_message` (text alone) stays for apps from before files.

## Setting up R2

1. In Cloudflare, **R2 → Create bucket**. Leave public access off: every
   read goes through a signed link. No CORS rule is needed, since browsers
   never upload to it directly and what JavaScript reads goes through the
   app.
2. **R2 → Manage API tokens → Create API token**, with **Object Read &
   Write**, for that bucket only. Note the access key id and secret
   (shown once) and the account id, or the bucket's S3 API address.
3. Give every app copy and `ant-worker` (which moves and clears out
   files):

   | Variable | |
   |---|---|
   | `R2_ACCOUNT_ID` | The account id; the endpoint is `https://<id>.r2.cloudflarestorage.com` |
   | `R2_BUCKET` | The bucket's name |
   | `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` | The token's keys |
   | `R2_ENDPOINT` | Instead of `R2_ACCOUNT_ID`: the S3 API address, or another S3-compatible store's (MinIO, say) |

   In the dev stack they go in `build/dev/env/.env.local`, which both the
   app and the worker read.
4. Restart the apps and the worker. The warning about Postgres at start
   should be gone, and the worker's log says how many files it moved.

To check the keys work without starting anything:
`cargo test -p ant-backend r2_round_trip -- --ignored` with the variables
set (it stores, reads, follows a signed link to and deletes one object
under `_test/`).

Objects in R2 need R2: if its variables go away, those not also in
Postgres answer 503 until they're back.

The reverse proxy must let a 10 MB upload through (`client_max_body_size`
in `build/dev/nginx/nginx.conf` is 10m, the same; prod's is in the
`containers` repo).

## Changing it

- A new limit or rule for what's sent in channels: `models::channel`
  (`ChannelFile`, `ChannelMessage::validate`), so the browser checks the
  same.
- A new kind of upload: a key in `files::keys` (under `boards/<id>/` if a
  board owns it), an `object_key` column on its table with the
  `stored_object_gone` trigger (see the migration above), `put` before
  writing the row and `discard` if that fails, and a route that checks who's
  asking before it calls `FileStore::serve`.
