# Spaces as documents (plan)

A plan, built in part (see [Moving over](#moving-over)). Spaces' content
moves out of per-kind tables into CRDT documents (Loro) stored in
Postgres, each readable and writable as a file, so the app, the native
apps (offline too) and agents all edit the same thing the same way. Goals:
far fewer tables, queries and migrations per kind of space, and a handful
of file tools for MCP in place of a tool per kind and action.

## Decided

- **Store**: Postgres stays. Boards, members, roles and space permissions
  stay relational; a space's content is documents. One transaction still
  covers both (trashing a space, restoring a snapshot).
- **CRDT**: Loro, for every kind. It replaced yrs for live text too
  (`models::collab`, 20261208000001_loro_text.sql), and yrs is gone. Its
  movable lists keep edits through concurrent moves, and its tree can't
  be made into a loop by concurrent moves.
- **Shape of a space**: a manifest document holding a Loro tree of entries
  (`{ id, kind, name }`); folders are entries with no document. Each file
  is its own document. The tree lives only in the manifest, never as a
  `parent_id` column. Until the manifest comes, pages nest by
  `space_docs.parent_id` (kinds that `Kind::nests`) and keep their order
  among siblings in `space_docs.position`, as they did in their old
  table.
- **Tables**: `space_docs` (one row per document: snapshot, edit counters,
  and copies for SQL that are only ever derived from the document: title,
  plain text, `summary` for lists, like a page's icon) and
  `space_doc_edits` (edits since the snapshot). `space_doc_versions` is
  every document's history (below). All text edited together is in them
  (`docs` and `doc_edits`, work items' descriptions' own store, are gone,
  20261210000001_work_item_documents.sql).
- **Names**: a file's name is its title (`Membranes.smd`; a second one in
  the same folder gets ` (2)`). Every file also has a permanent id, which
  links use.
- **Readable formats**: text-first kinds are their own text with a header
  (`.smd` pages, `.stex` LaTeX); structured kinds are JSON with an `id` on
  every object (`.sdek` decks, quizzes, diagrams, slides). Import and export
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
  members (`page_members`) are gone: the move put each page with a limit
  of its own, and the pages under it, in a new space beside its old one
  with that limit (`migrate::pages`), so nobody sees more than before.
- **One document per LaTeX project** (`LATEX`, `.stex`): its title, main
  file and text files, each live text in a movable list by id, so a
  rename keeps the typing done meanwhile. Uploaded files (figures, fonts)
  aren't in it: they're stored objects in `latex_uploads`, by path.
- **History for every kind**: `space_doc_versions`, one row per stretch
  of someone's editing (saves under 10 minutes apart, the last 200),
  each pointing at a Loro version of the document, which keeps its whole
  history; `db::space_docs::{versions, at_version}` read it back, and
  putting one back is a new edit. A page's revisions are these
  (`page_revisions` is no longer read; the move replayed old revisions
  into the document as versions, with their authors and dates).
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
  (Not yet: for now the body isn't listed as a file; `read_file` reads it
  by the item's id, and the work item tools change it.)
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

- **Order**: study (decks, quizzes) first, building the core with it
  (done: `DECK` `.sdek`, `QUIZ` `.squiz`, a quiz's deck its `parent_id`;
  progress and scores in `deck_progress` and `quiz_attempts`); then
  diagrams and slides (done: `DIAGRAM` `.sdiag`, `PRESENTATION`
  `.sslides`; their editors still save whole docs from a version, which
  the server merges through Loro and answers with `Saved::Merged`, until
  the client runs Loro, which comes with pages); then pages, wikis and
  LaTeX (done: `PAGE` `.smd`, Markdown under a header of title, emoji and
  template; `LATEX` `.stex`; the text editor runs Loro on the text's place
  in the document, `collab::TextAt`; `migrate::pages`); then work items'
  bodies (done: `WORK_ITEM` `.sitem`, a record's document, `Kind::record`:
  made, trashed and deleted only with its row, in one transaction
  (`db::work_items`), and not a file; checklists and sub-items in it by
  id (`db::subitems`); the row keeps what's queried plus a copy of the
  title and description, which every save of the document writes
  (`space_docs::mirror`) for search, links, the inbox and notifications;
  `migrate::work_items`).
- **Conversions are Rust** (only Loro writes its format): steps numbered
  by the SQL migration that made room for them, in
  `crates/backend/src/migrate/`, logged in `data_migrations`, each in one
  transaction, safe to run again. A step is pending while its old tables
  hold something it hasn't moved, so a new database never waits. Run by
  hand (`ant-worker migrate`, which applies the SQL migrations first)
  during downtime; the app logs an error at startup while one is pending
  (refusing to start would hold up the dev worker, which waits on the
  app), and no board snapshot is taken or restored meanwhile. The dev
  worker runs them before its jobs (`DATA_MIGRATIONS=auto`).
- **Dev seed**: still inserts into the old tables, which the dev worker
  then moves. When the old tables are dropped, kinds that have moved are
  seeded from readable files (`build/dev/seed/…`) through the same path
  agents write files. A card's id comes from its old UUID
  (`migrate::card_id`, a hash, the same every time), so progress and old
  snapshots land on the same card. Each conversion checks itself: every
  document read back must match what was written, and every old row must
  have its new one, or the transaction rolls back.
- **Board history**: a snapshot keeps each document as what it reads as
  (`value`) beside its row's columns, not Loro's bytes; a restore writes
  that back as a new edit (`db::space_docs::bring_back`), so apps holding
  a later version merge it in rather than undo it. Old snapshots' study,
  diagram and presentation rows go through the same conversion on
  restore (`history::restore::into_documents`), and so do pages, LaTeX
  documents and work items' bodies, but for a page with a limit of its
  own, which is left out (logged): its new space isn't in the old
  snapshot.
- **Before running on prod**: stop the server and worker; take a backup
  in PlanetScale and a `pg_dump -Fc` locally; restore the dump into a
  local database and run the conversion there first. Old tables stay,
  unused, until the new form has been used for a while, then a later
  migration drops them (and removes their step from `migrate::ALL`).

## Open

- The manifest (a space's file tree): pages nest with `parent_id` and
  `position` until then.
- Making a document offline needs `push` to take new documents (with
  their space and kind) beside edits, in one transaction.
- Dropping the old tables (`board_pages`, `page_revisions`,
  `page_members`, `latex_docs`, `latex_files`, the study and drawing
  ones, `work_item_checklists` and `work_item_subitems`) once prod has
  run on documents a while.
- A foreign key from `work_items` to its document in `space_docs`, once
  the dev seed no longer inserts work items without bodies.

## Later

- **Cleaning up orphaned records**: a background job (`backend::jobs`)
  that deletes rows pointing at objects gone from their document for some
  time (`deck_progress` for a card deleted from its deck, ...).
- **More from Loro's history**: every document's versions come from it
  now (`space_doc_versions`, page revisions too). Left: some of board
  history, undo of only your own edits, and live cursors (Loro's
  `EphemeralStore`, in place of `diagram_cursors`, and in the text
  editors).
