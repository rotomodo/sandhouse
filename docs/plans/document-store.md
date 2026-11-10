# Spaces as documents (plan)

A plan, not built yet. Spaces' content moves out of per-kind tables into
CRDT documents (Loro) stored in Postgres, each readable and writable as a
file, so the app, the native apps (offline too) and agents all edit the
same thing the same way. Goals: far fewer tables, queries and migrations
per kind of space, and a handful of file tools for MCP in place of a tool
per kind and action.

## Decided

- **Store**: Postgres stays. Boards, members, roles and space permissions
  stay relational; a space's content is documents. One transaction still
  covers both (trashing a space, restoring a snapshot).
- **CRDT**: Loro, for every kind, replacing yrs (`models::collab`,
  `db::docs`). Its movable lists keep edits through concurrent moves, and
  its tree can't be made into a loop by concurrent moves.
- **Shape of a space**: a manifest document holding a Loro tree of entries
  (`{ id, kind, name }`); folders are entries with no document. Each file
  is its own document. The tree lives only in the manifest, never as a
  `parent_id` column.
- **Tables**: `space_docs` (one row per document: snapshot, edit counters,
  and copies for SQL that are only ever derived from the document: title,
  plain text) and `space_doc_edits` (edits since the snapshot), the same
  pattern as `docs` / `doc_edits` today.
- **Names**: a file's name is its title (`Membranes.smd`; a second one in
  the same folder gets ` (2)`). Every file also has a permanent id, which
  links use.
- **Readable formats**: text-first kinds are their own text with a header
  (`.smd` pages, `.stex` LaTeX); structured kinds are JSON with an `id` on
  every object (`.sdc` decks, quizzes, diagrams, slides). Import and export
  of plain `.md` / `.tex` is one way.
- **One mapping for every kind**: a Rust type per kind in `models`, with a
  derive that maps it to Loro: object to map (nested ones made with
  `ensure_mergeable_*`, or two offline creators lose one side's content),
  string to live text, id / enum / number to a plain value, array of
  objects with ids to a movable list matched by id.
- **Writes carry the version they read**. The server applies an agent's
  whole-file write as a diff against that version (`fork_at`) and merges
  it in, so it can't undo someone's edit made since.
- **Editing only through SandHouse**: web, apps and MCP's file tools
  (list, read, write, edit, move, delete). No folder on disk to sync.
- **Permissions are per space**, never per file. Per-page visibility and
  members (`page_members`) go; their pages need a home when moving over.
- **Links**: the `item:<kind>/<id>` links `links.md` describes, UUIDs and
  all (nobody types them, and they work across boards), plus
  `#<object id>` for something inside a file (a card).
- **Two kinds of space**, one word for users: *document spaces* (wikis,
  pages, study, diagrams, slides, LaTeX) are all Loro; *record spaces*
  (todo boards, meetings) are rows, each with a document body where
  people write. A work item's row holds what's queried and notified on
  (number, state, priority, assignee, due date, labels, cycle); its
  document holds title, description, checklist and subitems. Agents see
  one file either way: the row as the header, the document as the body.
- **Records stay relational**: per-person and per-event data (study
  progress, quiz attempts, comments, reactions) keeps its tables, with a
  real foreign key to the document and the object inside it as plain text
  (`card_id TEXT`). Delete wins over a concurrent edit, so such rows can
  outlive their object; reads go through the document, so they never
  show, and an undone delete brings the same id (and its rows) back.

- **Validation**: every kind's limits stay hard rules (`validate` in
  `models`), run on the server for every incoming update, and run first
  by honest clients with the same code. A field's rule is
  `after <= max(before, limit)`: nothing may push a field over its limit
  or grow one already over it, but shrinking one is always allowed. An
  update is checked against the state its writer saw, not the merged
  one, so two valid edits whose merge goes over the limit both stay; the
  app shows that field with a warning until someone trims it. Fast path:
  check only the containers the update changed, against the merged state;
  only when that fails, check again at the update's own version
  (`fork_at`). A rejected update isn't saved; the sender reloads the
  document.

- **Sync**: the gateway's hints and `pull(since)` / `push` stay as they
  are. A device keeps each document whole, with the version the server
  last confirmed; what's past it is unsent, so there's no separate store
  of unsent edits. Importing an update twice does nothing, deletions
  included. `push` takes several documents in one transaction (a new file
  is a manifest edit plus a document).

- **Offline**: every device keeps every board's documents, without their
  history (a board of a few hundred is tens of MB at most). Files and
  pictures are one toggle per board in a settings page that lists each
  board's size: on by default, off for boards whose files pass about
  100 MB. With it off, files once opened stay cached.

## Moving over

Only the maintainer and test accounts use it, so no compatibility layer
for older apps: convert in one go, raise `MIN_APP_VERSION`.

- **Order**: study (decks, quizzes) first, building the core with it;
  then diagrams and slides; then pages, wikis and LaTeX (the editor's
  glue moves off yrs, and yrs goes); then work items' bodies.
- **Conversions are Rust** (only Loro writes its format): numbered steps
  like SQL migrations, in `crates/backend/src/migrate/`, recorded in a
  table of their own, each space in one transaction, safe to run again.
  Run by hand (`ant-worker migrate`) during downtime; the server refuses
  to start while one is pending and says so. The dev stack's entrypoint
  runs it before the server (a container change, for the maintainer).
- **Dev seed**: kinds that have moved are seeded from readable files
  (`build/dev/seed/…`) through the same path agents write files, not
  `seed.sql`. Ids carry over (a card's UUID becomes its
  `id`, so `study_progress` keeps pointing at it). Each conversion checks
  itself: the new file read back must match the old rows, or the space's
  transaction rolls back.
- **Board history**: snapshots are old rows, upgraded on restore
  (`history::restore::upgrade`), so a snapshot from before a conversion
  goes through the same conversion code.
- **Before running on prod**: stop the server and worker; take a backup
  in PlanetScale and a `pg_dump -Fc` locally; restore the dump into a
  local database and run the conversion there first. Old tables stay,
  unused, until the new form has been used for a while, then a later
  migration drops them.

## Open

- The manifest (a space's file tree) comes with pages, the first kind
  that nests; decks and quizzes list oldest first until then.
- Making a document offline needs `push` to take new documents (with
  their space and kind) beside edits, in one transaction.

- Migrating each existing kind, and the yrs documents, over.

## Later

- **Cleaning up orphaned records**: a background job (`backend::jobs`)
  that deletes rows pointing at objects gone from their document for some
  time (`study_progress` for a deleted card, ...).
- **Versions from Loro's history**: page revisions (`page_revisions`),
  some of board history, undo of only your own edits, and live cursors
  (Loro's `EphemeralStore`, in place of `diagram_cursors`).
