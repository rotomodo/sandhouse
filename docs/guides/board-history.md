# Board history

Snapshots of what's in a board's spaces, kept in the file store (R2), so
the owner can bring the board back to how it was, say after someone they
let in deleted things for good. Code: `backend::history` (taking,
loading, restoring), `db::history` (the index), `api::history`, and the
History tab in board settings (`ui/pages/board/settings/history.rs`).
Schema: `migrations/20261129000001_board_history.sql`.

## What's in a snapshot

The rows of every table in `history::scope::TABLES`: the spaces themselves
and everything in them (pages and who may see private ones, work items,
checklists and their sub-items, labels and which items carry them,
cycles, decks and cards, diagrams, presentations, LaTeX
documents, files and libraries, apps and their data). Not members, roles,
settings, channels, meetings, posts or work items' comments, and nothing worked out from the
rows (search vectors, links, activity, study progress, LaTeX builds, page
revisions, shared documents' edit logs): a restore rebuilds those through
the tables' triggers like any other write.

Each row is kept as Postgres writes it (`to_jsonb(row)`), column names and
all, and the snapshot notes the schema it was taken under (the latest
migration). That's what lets a snapshot outlive schema changes:

- **A column added**: restoring an older snapshot leaves it out, so new
  rows get its default and existing ones keep theirs.
- **A column dropped**: ignored.
- **A column renamed or split, or what it holds changed**: add a step to
  `history::restore::upgrade` for snapshots taken before that migration.
  Without one, the old values are lost on restore, which is wrong but
  quiet: check for this whenever a migration touches a table in `TABLES`.
- **A table added to the scope** (a new kind of space, a new table under
  one): add it to `TABLES` (after those it points at) and to the trigger
  list in a migration (the `note_board_content_changed` trigger). Older
  snapshots don't have it, and restoring them leaves it alone.

## The format

In the store, under the board's prefix (`boards/<id>/snapshots/`):

- **Packs** (`packs/<uuid>`): rows one after another, zstd-compressed. A
  snapshot writes one pack with only the rows that changed since the
  snapshot it builds on.
- **Manifests** (`manifests/<uuid>`): JSON, zstd-compressed. Every row by
  table: its key (primary key as a JSON array), a hash of its text, and
  where its text is (pack, offset, length). Unchanged rows point into
  older packs. Plus the uploaded files its rows use (LaTeX files'
  objects).

In Postgres, the index: `board_snapshots` (one per snapshot: its kind,
time, manifest, size, and for a restore's who and to when),
`board_snapshot_packs`, `board_snapshot_refs` (which packs each snapshot
reads) and `board_snapshot_objects` (which files it keeps).

## Taking them

Triggers on every table in the scope mark the board changed
(`board_history_state.changed`). The background job (`jobs::board_history`,
every 5 minutes) snapshots each changed board at most every 15 minutes:

| Kind | When | Kept | Builds on |
|---|---|---|---|
| `daily` | the first after a day without one | for good | the last `daily` or `before_restore` |
| `recent` | the rest | 2 weeks (`RECENT_DAYS`) | the last of any kind |
| `before_restore` | before every restore | for good | the last `daily` or `before_restore` |

Snapshots kept for good only ever read packs of snapshots kept for good,
so pruning recent ones (and then every pack no snapshot reads,
`db::history::prune`, hourly) never takes something a kept one needs. A
recent snapshot with nothing new isn't kept.

Owners see and restore the last `HISTORY_DAYS` (7); older ones are kept,
for a paid plan to reach later.

## Restoring

`history::restore`, the owner only, `RESTORES_PER_HOUR` a board. In one
`REPEATABLE READ` transaction, with the keys between tables checked at
commit (their foreign keys are `DEFERRABLE`, so rows can be written in any
order):

1. **Read what's there now and save it** as a `before_restore` snapshot.
   Nothing changes until that's recorded, so a restore can always be
   undone, by restoring that one (the History tab shows it at the top).
2. **Fit the old rows to today**: `upgrade` for schema changes; then
   `fit`: a column pointing at someone whose account is gone is cleared,
   or the row dropped if it can't be without them (their private space, a
   member list), and rows whose parent isn't coming back go too.
3. **Delete** the rows that aren't in the snapshot, children first, and
   **upsert** the snapshot's, only where they differ, so what's the same
   isn't touched (and keeps its study progress, comments, notifications).
   Each row written gets a higher `version`, never an old one, so shared
   documents turn the new text into an edit that merges with anyone
   typing, and diagrams' and slides' versioned saves can't overwrite it.

If someone changes a row the restore also changes, the commit fails
rather than lose their edit, and the restore starts over (saving again),
up to three times. Rows added meanwhile aren't seen by it, so they stay.

## Files

A snapshot keeps the uploaded files its rows use (LaTeX files' objects):
deleting the file's row only queues its object, and the clear-out deletes
it once neither a LaTeX file nor any snapshot points at it
(`object_in_use`). See [Uploaded files](file-storage.md#clearing-out).
Pictures on pages and cards (`card_images`) belong to the board and stay
with it anyway.

## When a board is deleted

Its snapshots, packs and files go with it (the index rows cascade, and
their objects are queued to go). Restoring a deleted board isn't
possible yet.
