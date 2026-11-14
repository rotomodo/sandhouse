# Streaming documents' edits over the gateway

Built on the `doc-stream` branch (migration `20261218000001`): the bus
(`backend::bus`), a connection's open documents (`backend::doc_stream`),
the client's half in `ui::gateway` and `ui::device_docs`
(`use_doc_stream`). Redis is the "later" below, not built.

Today the gateway says only that *something* on a board changed
(`Topic::BoardDocs`), and every client with the board open pulls the
board's whole list to find out what: every burst of typing anywhere, in
every viewer. This plan sends the edits themselves, to the connections
that have that document open, and keeps the list for what lists show.

## The idea

Each app server keeps a registry of which of its connections has which
documents open. When a document gets an edit, every server hears about it
once; a server where nobody has it open does nothing, and one where
somebody does sends it on, reading it from the database at most once
however many viewers it has. Servers know nothing of each other's
connections, so adding servers needs nothing new.

```mermaid
flowchart LR
    subgraph writers[Any way in]
        A[App push<br/>api::sync::push_board]
        M[MCP write_file / edit_file]
        S[Server changes<br/>change_open, restore]
    end
    A & M & S --> E[(space_doc_edits<br/>INSERT)]
    E -- "trigger, at commit:<br/>doc, seq, edit if ≤ 5 KB" --> N{{"Postgres NOTIFY ant_doc_edits<br/>(later: Redis, a channel per document)"}}
    N --> B1[Server 1: bus]
    N --> B2[Server 2: bus]
    B1 --> R1{"Registry:<br/>anyone here with<br/>this doc open?"}
    B2 --> R2{"Registry"}
    R1 -- no --> X1[nothing]
    R1 -- "yes, edit inline" --> F1[fan out]
    R1 -- "yes, edit too big" --> C1["read it once<br/>(for all here)"] --> E
    C1 --> F1
    F1 --> W1[tab: doc open] & W2[tab: doc open]
    R2 -- yes --> F2[fan out] --> W3[app: doc open]
```

## Opening, editing, catching up

A connection says which documents it has open, with the edit each is at
on the device. The server checks each the way opening it would be checked
(a member of the board, the space visible), registers it, and sends what
the device is missing; from then on, every edit as it commits.

```mermaid
sequenceDiagram
    participant T as Tab (device_docs)
    participant G as Gateway (its server)
    participant P as Postgres
    participant O as Other tab

    Note over T: opens doc agh3, held up to edit 41
    T->>G: Docs { open: [agh3 at 41] }
    G->>G: may see it? register agh3 → this connection
    G->>P: edits of agh3 after 41
    P-->>G: 42, 43
    G-->>T: Edits { agh3, 42..43 }
    Note over O: types
    O->>P: push (HTTP): edit 44 committed
    P-->>G: NOTIFY agh3, 44, edit inline
    G-->>T: Edits { agh3, 44 }
    Note over O: pastes 300 KB
    O->>P: push: edit 45 (too big to inline)
    P-->>G: NOTIFY agh3, 45 (no edit)
    G->>P: edit 45 (once, cached)
    G-->>T: EditChunk 1/10 … 10/10, between other messages
    Note over T: gets 47 while at 45: a gap
    T->>P: fetch agh3 (open_docs, HTTP), as before
```

## What each side keeps

- **The trigger** (`space_doc_edits` insert, the only place edits are
  written: `db::space_docs::save_as`) notifies `ant_doc_edits` with the
  document, its `seq`, and the edit itself in base64 if it's at most 5 KB
  (a notice holds 8000 bytes). Typing is tens to hundreds of bytes, so
  nearly every edit reaches the servers inside its notice, with no read.
  Notices arrive in commit order, and a document's saves take turns on
  its row, so a document's edits arrive in `seq` order.
- **The registry** (per server, `Bus::open_doc`): the documents its
  connections have open, with how many have each. The bus passes on only
  those documents' edits, one notice at a time, so in commit order; one
  too big for its notice it reads once, for every connection here (a
  read only ever repeats per server, never per viewer). Copies of edits
  never go wrong: edits are written once and never changed, folding only
  deletes old ones (a copy still imports), and importing one twice does
  nothing. So a cache of recent edits, if catch-ups ever need one, can
  only miss, never be wrong; none is built yet.
- **A connection** sends `Edits { board, doc, edits: [(seq, bytes)] }`
  for its open documents; one bigger than 32 KB goes as `EditChunk`s,
  sent between its other messages, so a paste doesn't hold up the rest.
  Each connection has a byte budget for what's waiting to go: past it,
  what's waiting is dropped and it gets `Resync`.
- **Who may see it** is checked when a document is opened, and checked
  again (at most every 30 s) when the board's side panel changes
  (`BoardNav`: members, spaces, who's in them), dropping what's no longer
  visible.
- **The device** imports edits in order: `seq` is its `head + 1`, it
  applies and moves on; at or below `head` (its own, heard back, or
  already pulled), it skips it; past that, a gap (a notice lost), it
  fetches the document as it would one not here (`open_docs`), as it
  does for `Behind` (folded away since the edit it had, or a catch-up
  over 1 MiB). The device updates the document's list entry (title,
  size, summary) from the document itself, as it does for its own
  changes.

## The list

The list (what's where, titles, the trash) still comes by pulling it,
on `Topic::BoardList`: added, removed, moved, renamed, trashed, or its
size or summary changed, never for typing. `Topic::BoardDocs` keeps
firing on every edit for apps from before this. The pull that's left is
a safety net: every 90 s while the gateway is connected, every 15 s
while it isn't (nothing would say), and once on every reconnect or
`Resync`.

Documents an app keeps for offline but doesn't have open get others'
edits on that pull, or when opened (opening sends the edit it's at).

## How far it goes

1000 people with 3 documents open each is at most 3000 open documents
(fewer: people share them). Pushes go every 300 ms at most per device
(`PUSH_MS`), so at a fifth of them typing that's 300–700 edits a second,
each a notice of a few hundred bytes heard by every server: within what
`NOTIFY` and two app servers handle, with no database reads for typing.

`NOTIFY` stops first, in two ways: every commit that notifies takes one
lock across the database (a ceiling in the low thousands of notifying
commits a second, shared with every other notice), and every server hears
every notice, open here or not. Past that, the notices move to Redis
pub/sub, a channel per document (`doc:{id}`), which a server subscribes
to while one of its connections has the document open and drops after.

How small a channel is: Redis keeps one entry per (channel, subscriber
connection) in its hash of channels, and one per channel in that
connection's own set: on the order of 100–200 bytes each, and nothing
at all for a channel nobody subscribes to; messages aren't stored, only
passed on. All of a server's subscriptions go over one connection, so
3000 open documents is at most 6000 entries across two servers, about a
megabyte. A small Redis (prod's container is capped at 256 MB; the
smallest managed one is 1 GB) keeps millions of channels; what limits it
first is publishes, each a hash lookup and a write per subscribed
server, tens of thousands a second on one core: some 50 times the
typing above.

Prod already runs a Redis container, used by nothing yet (only
`/isalive` pings it), with `maxmemory-policy noeviction` and AOF on,
which pub/sub doesn't need but doesn't mind. It's enough to start; a
managed one is for when the app servers spread past the droplet. The
trigger stays the source either way (every way in is covered), feeding
Redis through one relay that `LISTEN`s and publishes; the registry,
catch-up and fan-out don't change.

## Not in this

- A cache of recent edits for catch-ups (see the registry above).
- Not sending a connection's own edits back to it (harmless: importing
  them changes nothing).
- Cursors and selections on pages (the registry already knows who has a
  document open).
- The list as a delta of what changed since the last pull.
