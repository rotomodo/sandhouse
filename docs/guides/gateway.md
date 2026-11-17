# The gateway: telling clients what changed

How a page learns that what it shows has changed, so it fetches it again at
once instead of polling. Read this before making a page show something live,
or adding a table a live page reads.

## How it works

```
write commits ─▶ postgres trigger ─▶ NOTIFY ant_changes {"kind":"channel","id":…}
                                          │  (every server listens)
                                          ▼
                     backend::bus on each server ─▶ its gateway connections
                                                         │  (only subscribed topics)
                                                         ▼
                     client: FromGateway::Changed { topic } ─▶ page fetches again
```

- **Topics** (`models::gateway::Topic`) name what a page shows: a channel's
  messages (a direct chat is a channel too), who's typing in it
  (`ChannelTyping`, kept apart so typing doesn't refetch the messages), a
  conversation (`Conversation`, a direct chat as apps from before direct
  chats were channels listen for it), a board's side panel (`BoardNav`), a space's
  contents (work items, app data, a LaTeX space's documents), a user's
  badges (`Inbox`), a LaTeX document's uploads and compiles (`Latex`),
  what a board's lists show of its space documents (`BoardList`: one
  added, removed, moved, renamed, trashed, or its size or summary
  changed; never typing), and any change to them at all (`BoardDocs`,
  which apps from before `BoardList` pull on).
- **Events are hints, not data**, but for documents' edits.
  `Changed { topic }` means "fetch this again", through the server
  functions the page already uses. A missed event costs a delay, never
  wrong data. `Resync` (the server fell behind) has the client fetch
  everything it shows once.
- **Subscribing says what changed just before** (`JOIN_WINDOW_MS`). A
  page fetches as it opens and subscribes a moment later, so a change in
  between would go unheard. Rather than every page fetching twice to be
  sure, each server remembers which topics changed in the last 10 s
  (`Bus::changed_within`, all of them while it can't be sure: just
  started listening, or past `MAX_RECENT`) and sends `Changed` for those
  right after `Subscribed`. A page fetches again on subscribing only if
  what it has is older than the window (`TopicWatch::news`: after a long
  drop, say). Data shown from the cache (`stale`) is fetched at once by
  the page itself, not left to the gateway.
- **Documents' edits come themselves** (docs/plans/doc-stream.md): the
  client says which documents are open on it, at which edit
  (`ToGateway::Docs`), and gets what it's missing, then each edit as it
  commits (`FromGateway::Edits`, `EditChunk` past `EDIT_CHUNK_BYTES`),
  from its own connection's queue (`backend::doc_stream`). The
  `doc_edit_stream` trigger announces each edit on `ant_doc_edits`, with
  the edit inside when it fits; the bus passes on only those of
  documents open on its server (`Bus::open_doc`), reading one too big
  for its notice once for all of them. A gap, or `Behind`, and the
  device fetches the document as before.
- **Carets come themselves too**, and are never stored: an editor says
  where its caret is in an open document (`ToGateway::Caret`, a Loro
  cursor pair), the server it's connected to says it to every server with
  `pg_notify` on `ant_carets` (`backend::carets`), and each bus passes it
  to its connections with that document open (`FromGateway::Caret`), never
  back to the same user. Editors say theirs again every
  `CARET_REFRESH_SECS`, and others' lapse after `CARET_SECS`; a connection
  that goes takes its carets back. A client hears carets only once it's
  sent `HearCarets`: an app from before them would take the message as a
  broken one and hang up. A new kind of message to clients that older
  apps can't read needs the same.
- **Triggers announce changes** (`migrations/…_change_notices.sql`), not
  the code that writes. Every way in is covered (the app, MCP, background
  jobs, cascades), and a notice only goes out once its transaction commits.
  Only changes a page shows notify: not heartbeats or `updated_at`.
- **The bus** (`backend::bus`) is one `LISTEN ant_changes` connection per
  server, passed on to that server's gateway connections through a
  broadcast channel. So a message sent through one server reaches clients
  connected to any other, with nothing but postgres in between. If the
  listening connection drops, or a slow connection falls behind, the
  clients affected get `Resync`. `LISTEN` needs one server connection for
  as long as it lasts, so the bus listens on the direct pool
  (`Pools::direct`, `DATABASE_DIRECT_URL`), not through PgBouncer.
  `NOTIFY` is sent at commit, so the triggers work through either.
- **The websocket** is `api::gateway::connect`, one per signed-in client.
  The client sends `Subscribe { topics }` (the whole set, at most
  `MAX_TOPICS`) and pings every `PING_SECS`. Each topic is checked when
  subscribed to, the way reading it would be (`backend::gateway::allowed`):
  members only, not a space or channel you can't see (someone else's
  private space, a members-only space or channel or a chat you're not
  on), only your own badges.
- **Pages still poll, slowly** (`SAFETY_POLL_MS`) while connected, and at
  their old pace while not, so a page works the same with no gateway at
  all. The board's nav too: a connection hearing `BoardNav(board)` has
  the board open, and the gateway keeps that member active
  (`backend::presence`: noted on subscribing and every minute, taken back
  when the last of their connections here lets go, each arrival and
  departure a `board_nav` notice). Without the gateway, fetching the nav
  every 10 s is what keeps them active (`ACTIVE_TIMEOUT_SECS`).
  How a page waits on a topic is in [UI building blocks](ui-building-blocks.md).

## Making something live

1. **Pick a topic**, or add one to `Topic` if nothing fits (a new `kind`;
   keep it coarse: one per thing a page fetches as a whole).
2. **Check who may hear it** in `backend::gateway::may_hear`: whatever the
   server function that fetches it checks.
3. **Add triggers** in a new migration for every table that feeds it,
   calling `notify_changed('<kind>', <id>)` (it skips a NULL id). Fire only
   on columns the page shows (`AFTER UPDATE … WHEN (OLD.x IS DISTINCT FROM
   NEW.x)`), so a heartbeat or a timestamp doesn't wake every client.
4. **Wait on it in the page** instead of a bare `sleep` loop
   ([UI building blocks](ui-building-blocks.md)).
5. **Test the trigger** in `tests/db/gateway.rs`: listen on
   `bus::CHANNEL`, make the change, assert the topics heard (and that
   writes the page doesn't show stay quiet).

A table a live page reads that gains a column the page shows: check its
trigger's `WHEN` lists the column.

## What's not on it yet

- **Live presentations** still pass messages through each server's
  memory (`backend::presenting::PresentHub`), so everyone following one
  must be on the same server: prod's proxy sends all their routes to one
  copy of the app ([CI and deploying](ci-and-deploy.md#more-than-one-copy)).
  Voice calls don't: they go through LiveKit ([Voice](voice.md)).
- **The inbox's channel dot** (`InboxCounts::inbox` counts channels with
  unread messages) is announced to each member a message is pushed to (the
  `push_channel_message` trigger notifies their `Inbox` topic), and to you
  when you read a channel; members at Only @mentions or Nothing hear
  nothing, as their inbox doesn't change. A mention or a reply in a thread
  you're in (`channel_mentions`) announces itself, and opening a thread
  (`thread_reads`) does too. Reading either again with nothing new since
  writes nothing (`db::channels::mark_read`), so an open chat's refetches
  don't set your badges refetching. An open thread listens on its
  channel's topic, as replies change it.
- **Being active, and dropping out of voice by timeout**, change nothing in
  the database, so they show on the next nav fetch, not at once.
- **Voice presence over the gateway**: being in a voice channel is still a
  heartbeat (`voice_heartbeat`), and being active still a nav fetch. Both
  could ride the gateway's connection instead.
- **Diagrams** send each save's edits as every space document does
  (above) and where people's pointers are
  (`Topic::DiagramCursors`, from `diagram_cursors`, kept by the diagram's
  `space_docs` id).
  A pointer is a row written at most every `CURSOR_EVERY_MS` by each
  person with the diagram open, so a busy diagram sends a notice per
  person five times a second; if that's ever too much for postgres, it's
  the first thing to move onto a gateway that passes messages itself.
- The gateway runs inside the app for now. A separate `gateway` service
  (its own binary and container) is step 4 of the system design.
