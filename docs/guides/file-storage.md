# Files in channels, and R2

How files and pictures sent in text channels and chats are uploaded, kept
(Cloudflare R2, or Postgres without it), served and cleared out, and how
to set up R2. Everything else people upload (avatars, post, page, card
and board pictures) is still small, redrawn, and kept in Postgres
(`backend::images`).

## Sending one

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

## Where the bytes go

`backend::files::FileStore`, made once at start (`AppState::files`):

- **R2**, when its variables are set (below). The key is
  `channel-files/<file id>`, never anything a person typed. The app
  uploads with a signed `PUT` (`rusty-s3` signs, the backend's `reqwest`
  sends); the bucket stays private.
- **Postgres** (`channel_file_data`), when none of them are: a dev machine
  works without credentials. The app logs a warning at start. A file's
  `object_key` is `NULL` when it's kept this way. Some of the variables
  but not all is an error, so a typo doesn't quietly fall back.

## Serving

`GET /api/channel-files/{id}` (`routes::channel_files`), the address
`ChannelFile::url` gives. It answers 404, the same for missing and not
yours, unless you're on the board, see the channel (a members-only one's
members), and the file's sent or yours (`db::channel_files::find_for`).
Then:

- **From R2**: a 302 to a link signed for 15 minutes (`R2::link`), which
  also tells R2 the type and `Content-Disposition` to answer with. The
  redirect is cached by the browser for 5 minutes. The bytes come from
  R2, never through the app.
- **From Postgres**: the bytes, with `nosniff` and a sandboxing CSP.

Only pictures (JPEG, PNG, GIF) are shown in place (`inline`); everything
else is `attachment` as `application/octet-stream`
(`files::disposition`, `files::served_type`), so an uploaded HTML or SVG
page downloads rather than runs. In the apps, the `/api` proxy
(`ui::native::use_api_proxy`) follows the redirect (dropping our cookie
on the way to R2) and passes `Content-Disposition` on.

## Clearing out

Postgres can't reach R2, so deletes there go through a queue:

- A trigger on `channel_files` puts the `object_key` of every row deleted
  (one at a time, or with its message, channel or board) in
  `stored_files_gone`.
- The background job `jobs::channel_files`, every 10 minutes, deletes
  files uploaded more than a day ago and never sent
  (`prune_unsent`), then deletes the queued keys from R2, taking each off
  the list once R2 says it's gone. One that fails stays for next time.
  See [Background jobs](background-jobs.md).

## Setting up R2

1. In Cloudflare, **R2 → Create bucket** (say `sandhouse-files`). Leave
   public access off: every read goes through a signed link. No CORS rule
   is needed, since browsers never upload to it directly.
2. **R2 → Manage API tokens → Create API token**, with **Object Read &
   Write**, for that bucket only. Note the access key id and secret
   (shown once) and the account id.
3. Give every app copy and `ant-worker` (which runs the clear-out job):

   | Variable | |
   |---|---|
   | `R2_ACCOUNT_ID` | The account id; the endpoint is `https://<id>.r2.cloudflarestorage.com` |
   | `R2_BUCKET` | The bucket's name |
   | `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` | The token's keys |
   | `R2_ENDPOINT` | Instead of `R2_ACCOUNT_ID`, for another S3-compatible store (MinIO, say) |

4. Restart the apps and the worker. The warning about Postgres at start
   should be gone.

Files sent before R2 was set up stay in Postgres and keep working: each
row says where its bytes are. Files in R2 need R2: if its variables go
away, they answer 503 until they're back.

The reverse proxy must let a 10 MB upload through (`client_max_body_size`
in `build/dev/nginx/nginx.conf` is 10m, the same; prod's is in the
`containers` repo).

## Changing it

- A new limit or rule for what's sent: `models::channel` (`ChannelFile`,
  `ChannelMessage::validate`), so the browser checks the same.
- Something else to keep in R2 (other uploads, say): a key prefix of its
  own, made from its id, its own table with an `object_key` and the same
  kind of trigger into `stored_files_gone`, and serving through a route
  that checks who's asking before it signs a link.
