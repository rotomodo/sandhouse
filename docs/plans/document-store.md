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
- **Shape of a space**: each file is its own document, and so is each
  folder (`models::folder::FOLDER`, kind `folder`, holding only its
  name), in every document space. Where one sits is its row's:
  `space_docs.parent_id` (a folder, or for kinds that `Kind::nests` one
  of its own kind: a page under a page; `space_doc::goes_under`) and its
  place among its siblings, of every kind, in `space_docs.position`.
  There's no manifest document: a move is a row change, and loops are
  refused under the board's lock (`db::space_docs::place`). A folder goes
  to the trash, comes back and is deleted with everything in it.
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
  included. `push` takes several documents in one transaction, new ones
  among them, with their moves and the trash.

- **On the device** (`ui::device_docs`): the app keeps each board's
  documents whole as Loro documents, with how far the server has each
  (`head`) and the version vector of what the server is known to have
  (`server`): whatever the document has past that is unsent (the
  device's own edits, a text editor's merged forks), so nothing else is
  kept for it. Editors read a document as its kind's file type
  (`use_device_doc`, `use_doc`, `DeviceDocs::value`) and write a whole
  new value (`DeviceDocs::write`, `change`; Loro makes the smallest
  edits, and the kind's checks run first) or edit its live text in
  place (`edit`); lists read every document's
  place, title and size (`DocMeta`, `DeviceDocs::metas`). A document
  made on the device gets its id there (`DeviceDocs::create`) and goes
  up with its first push, after its parent if that's new too (the server
  checks the parent). Each board syncs in a loop
  (`use_board_sync`): push what's unsent, then pull what's new
  (`api::sync::{push_board, pull_board}`), when something changes here,
  when the gateway says the board's documents changed
  (`Topic::BoardDocs`), and every 30 s. A document opened that isn't on
  the device yet comes alone, at once (`api::sync::open_docs`), never by
  pulling the board. A pull's statements don't grow with the documents
  it brings (`db::space_docs::states`), and it brings about 2 MiB at most,
  open ones first.
  An editor's quiet status line says "Not sent yet" while its changes
  wait for the server. The apps keep the documents of every board
  opened on the device, on disk (`docs/<server>/<board>/`, gone on
  sign-out), but keep only the open board in step (a board left with
  changes unsent sends them from the shell, `BoardSyncs`); the website
  keeps the open board's list and
  the documents opened there (its pulls ask for no others' contents), in
  memory, and what's unsent in the browser's storage too
  (`device_docs::browser`, only until it's sent, and gone on sign-out),
  so a tab closed before its push sends it the next time. Both keep a
  board in one format (`device_docs::index`). On the website each tab
  keeps its own key and holds a Web Lock of that name while it's open,
  so no two tabs write one key; a key with no lock held was left by a
  closed tab, and the next tab on that board takes it in (when it opens
  the board, and after each pull), keeps it under its own key, sends
  it, and only then removes the closed tab's. Every kind is
  read and written there: decks, quizzes, diagrams, slides, pages,
  folders, LaTeX documents and work items' bodies. A page's, LaTeX
  file's or work item's text is edited in place (`shared_text`, see
  [Editing together](../guides/co-editing.md));
  the side panel's page trees and a LaTeX space's list are the device's
  `DocMeta`s (with who made and last changed each, for bylines), and so
  is the board's trash (`trashed_at`, `trashed_by`). Moving a document
  (`DeviceDocs::place`) and the trash (`DeviceDocs::trash`, both ways)
  are the device's too: kept beside the unsent edits until the server
  takes them (`device_docs::pending`; on disk in the apps, in the
  browser's storage with the unsent edits on the website), shown in
  `metas` at once and again over every pull, and sent with the next
  push. One made here moves in the push after its
  first, and a move into a folder made here waits for it.

- **Push**: several documents in one transaction; each one's outcome
  apart (`models::sync::Pushed`), so one refused leaves the rest. A
  refused or gone document is dropped on the device and loaded again
  from the server's. Making one takes what `space_docs::create` takes;
  its edit is checked against an empty document of its kind. A
  `PushDoc` also carries where it was moved (`DocPlace`: another space,
  if it changed space, with what's under it; parent; and the sibling it
  goes before) and whether it went in the trash or came out:
  the server takes a restore first, then the edit (which may be empty),
  then the move, then the trash, with the checks `space_docs::place`,
  `trash` and `restore` make (`check_place`, `check_bin`; a move holds the
  board's lock, `boards::hold_board`). One it won't make leaves the edit
  beside it kept (`Pushed::Unmoved`); the device drops it, and its next
  list shows where the document is.

- **Online only**: what only the server can do to a document, through
  one endpoint as MCP's file tools do it (`api::space_docs::doc_action`
  with a `DocAction`: delete for good, duplicate, beside it or into
  another parent, as a quiz into another deck; and put back a version),
  and its history (`doc_versions`, `doc_version`, which a page's history
  shows); records (work items' rows and new items, a sub-item moved to
  another item or made an item, study progress and quiz scores:
  `api::study::space_records`, `deck_records`), diagram pointers, LaTeX
  uploads and compiles. Copying cards into another deck is a change to
  that deck on the device (`DeckFile::copy_cards`).

- **Offline**: every device keeps every board's documents, without their
  history (a board of a few hundred is tens of MB at most). Files and
  pictures are one toggle per board in a settings page that lists each
  board's size: on by default, off for boards whose files pass about
  100 MB. With it off, files once opened stay cached. Built so far: the
  apps keep every board you're on: the open one in step, the others
  checked every 5 to 10 minutes and pulled when they've changed
  (`BackgroundBoards`), so an offline copy is at most that far behind;
  Preferences → "On this
  device" lists each with its size, and "Remove from this device" drops
  it (`DeviceDocs::drop_board`) until it's opened again. Uploaded
  pictures (cards, pages, slides) and LaTeX files seen in the apps are
  kept in the board's folder (`files/`, by a hash of the address) as the
  app's proxy fetches them (`native::use_api_proxy`), served from there
  when the server can't be reached, counted in the board's size and gone
  with it. Not yet: fetching a board's files before they're seen, and
  the per-board toggle.

## Moving over

Only the maintainer and test accounts use it, so no compatibility layer
for older apps: convert in one go, raise `MIN_APP_VERSION`.

- **Order**: study (decks, quizzes) first, building the core with it
  (done: `DECK` `.sdek`, `QUIZ` `.squiz`, a quiz's deck its `parent_id`;
  progress and scores in `deck_progress` and `quiz_attempts`); then
  diagrams and slides (done: `DIAGRAM` `.sdiag`, `PRESENTATION`
  `.sslides`; their editors keep their own copy for gestures and undo,
  write it whole to the device's, and merge others' changes into it,
  `device_docs::use_synced`); then pages, wikis and
  LaTeX (done: `PAGE` `.smd`, Markdown under a header of title, emoji and
  template; `LATEX` `.stex`; the text editor runs Loro on the text's place
  in the document, `collab::TextAt`; `migrate::pages`); then work items'
  bodies (done: `WORK_ITEM` `.sitem`, a record's document, `Kind::record`:
  made, trashed and deleted only with its row, in one transaction
  (`db::work_items`), and not a file; checklists and sub-items in it by
  id (`db::subitems`); the row keeps what's queried plus a copy of the
  title and description, which every save of the document writes
  (`space_docs::mirror`) for search, links, the inbox and notifications;
  every work item has one, `work_items_body_fkey`).
- **Conversions are Rust** (only Loro writes its format): steps numbered
  by the SQL migration that made room for them, in
  `crates/backend/src/migrate/`, logged in `data_migrations`, each in one
  transaction, safe to run again. A step is pending while its old tables
  hold something it hasn't moved, so a new database never waits. Run by
  hand (`ant-worker migrate`, which applies the SQL migrations first)
  during downtime; the app logs an error at startup while one is pending
  (refusing to start would hold up the dev worker, which waits on the
  app), and no board snapshot is taken or restored meanwhile. The dev
  worker runs them before its jobs (`DATA_MIGRATIONS=auto`). Each checked
  itself (every document read back had to match what was written, and
  every old row have its new one, or the transaction rolled back). They
  went with the old tables (below); the runner stays for the next.
- **Dev seed**: documents are readable files (`build/dev/seed/files/`,
  as each kind's `render` writes them), which the dev worker makes on
  every start (`backend::seed`, `DEV_SEED`), between the seed's rows
  (`seed.sql`) and the rows that point into documents (`after.sql`), in
  one transaction. The files were exported from what the data moves made
  of the old seed. A card's id came from its old UUID (a hash, the same
  every time), so progress landed on the same card; the seed's decks and
  `after.sql` keep those ids.
- **Board history**: a snapshot keeps each document as what it reads as
  (`value`) beside its row's columns, not Loro's bytes; a restore writes
  that back as a new edit (`db::space_docs::bring_back`), so apps holding
  a later version merge it in rather than undo it. Snapshots from before
  the moves are refused (`history::restore::DOCUMENTS_SINCE`); restores
  reach back a week, so once the old tables have been gone that long,
  none is left.
- **Before running on prod**: stop the server and worker; take a backup
  in PlanetScale and a `pg_dump -Fc` locally; restore the dump into a
  local database and run the conversion there first. The old tables
  (`board_pages`, `page_revisions`, `page_members`, `latex_docs`,
  `latex_files`, the study and drawing ones, `work_item_checklists` and
  `work_item_subitems`) and the moves' code go in the release after
  (`20261211000001_drop_old_document_tables.sql`), which refuses to run
  while any row is unmoved.

## Open

- Files and pictures on the device: fetching them before they're seen,
  and the per-board toggle (above).
- `MIN_APP_VERSION`: the old per-document endpoints (`api::docs`, page
  renames and icons, LaTeX renames, checklists) are gone; raise it once
  the matching app is out.

## Later

- **Cleaning up orphaned records**: a background job (`backend::jobs`)
  that deletes rows pointing at objects gone from their document for some
  time (`deck_progress` for a card deleted from its deck, ...).
- **More from Loro's history**: every document's versions come from it
  now (`space_doc_versions`, page revisions too). Left: some of board
  history, undo of only your own edits, and live cursors (Loro's
  `EphemeralStore`, in place of `diagram_cursors`, and in the text
  editors).
