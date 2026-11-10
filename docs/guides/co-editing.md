# Editing together

How the app keeps two people (or a person and an assistant) editing the
same thing from overwriting each other, and what to keep true when you
add a way to change something. Read this before touching how pages,
LaTeX files, work items, diagrams or slides save.

## The rule

Nobody's change replaces changes it never saw.

| What | How | Where |
|---|---|---|
| Pages (pages spaces, wikis, study notes), LaTeX text files, work items' descriptions | a shared document each: edits merge as they're made | `models::collab`, `backend::db::docs`, `api::docs`, `ui::pages::board::{shared_text, page_sync}` |
| Work items' other fields | each field saved on its own (`WorkItemChange`), so changing one never touches the rest | `db::work_items::change`, `api::work_items::change_work_item` |
| Decks and their saved quizzes | a space document each (Loro): the app's changes and assistants' whole files become edits, merged by field and by card id; a quiz's questions change as a whole, so the last save of them wins | `models::space_doc`, `db::space_docs`, `actions::space_docs` |
| Diagrams, presentations | a space document each, as decks: merged by shape and arrow id, or slide id. The editors save the whole drawing or deck of slides from the version they started from, and the server merges it (below) | `db::diagrams::save`, `db::presentations::save`, `board/diagram/editor/save.rs`, `board/slides/editor.rs` |

Pages, LaTeX and work items' bodies are next to move onto space
documents ([the plan](../plans/document-store.md)).

### Diagram and slide editors

The editors don't run Loro yet (that comes with pages). Each keeps the
version it last saved or loaded (a Loro version, a string) and the doc as
it was then, and a moment after each change sends the whole
`DiagramDoc` or `SlideDoc` with that version (`save_diagram`,
`save_presentation`). The server writes it as an edit from that version
(`db::space_docs::write`), so what others changed since stays, and
answers `Saved::Saved` or, when the result isn't what was sent,
`Saved::Merged` with the merged doc. The editor takes that in over what
it has changed since sending (`DiagramDoc::merge`, `SlideDoc::merge`:
shape by shape and arrow by arrow, or slide by slide, what I touched
mine, the rest theirs), as it does others' saves when `diagram_version`
or `presentation_version` has moved (both editors check when
`Topic::SpaceDoc` says so, or every few seconds without the gateway).
The diagram editor's undo steps carry over onto the merged drawing the
same way.

## Shared documents

All text edited together runs on the same code, whatever holds it. Which
text is a `DocOf` on the wire (`Page(id)`, `LatexFile { doc, file }`,
`WorkItem(number)`) and an `Owner` on the server; its `DocKind` has its
size limit and what it's called in messages (`DocKind::fits`, `noun`),
the same on both sides.

### The document

Each is a [yrs](https://docs.rs/yrs) document (the Rust Yjs) with one text
in it, wrapped as `models::collab::PageDoc`. Each change is an *edit*
(bytes: "insert this here", "remove those"), and edits merge in any order
to the same text, the same one twice changing nothing. The same code runs
in the browser, the apps and the server.

- **`PageDoc::edit_to(text)`** turns a whole new text into edits: lines
  that match (the LCS `merge_text` uses) are kept, and within the lines
  that don't, only the characters that changed. That's how the editor
  (which reports whole texts) and any whole-text write become edits, and
  why two people changing one line both keep their words.
- **Only the server makes a document from text** (`PageDoc::from_text`).
  Two made separately would each insert it, and merged they'd say it
  twice. Editors always start from the server's state.
- yrs is pinned to **0.26**: 0.27 and up need a newer Rust than the
  workspace's 1.90.
- Offsets are bytes (`OffsetKind::Bytes`), as Rust strings count them;
  `edit_to` cuts only at character boundaries.

### The server

- **Tables** (`migrations/20261122000001_shared_docs.sql`, which moved
  pages' and LaTeX files' over from their own tables): `docs` holds a
  snapshot of each document up to edit `folded`, the `head` (last edit's
  number), the owner's `version` it last matched, and its `kind` and
  `scope` (the board, or the LaTeX document); `doc_edits` holds the edits
  after the snapshot, numbered per document. Both are keyed by the
  owner's id (`owner`), and a trigger on each owner's table
  (`forget_doc`) deletes its document with it. A document is made the
  first time it's opened.
- **The owner's text stays the plain text** that everything else reads
  (`board_pages.body`: search, the wiki, PDFs, MCP, links, history;
  `latex_files.body`: compiles; `work_items.description`: lists, search,
  MCP). Each edit that lands writes it in the same transaction
  (`Owner::write`), with what goes with it: a page's revision
  (`pages::record`), a LaTeX document's last change (`latex::touch`).
- **`open`** (inside every read and write) locks the owner's row, loads
  the snapshot and the edits after it, and if the owner's `version` has
  moved past the one the document matched, the text was written some
  other way (MCP's `update_page` and `update_work_item`, restoring a
  revision, uploading over a LaTeX file, an older app's whole saves). The
  difference becomes a server edit appended to the log, so it merges with
  everyone's typing instead of replacing it. So a new way of writing the
  text needs nothing extra, as long as it writes the row (each owner's
  table bumps `version` when its text changes).
- **`push`** takes an edit (Edit permission, owner and space not
  trashed), refuses what doesn't decode, builds on edits the server hasn't
  got, or makes the text longer than its kind allows, and skips one it
  already has. "Already has" is the text unchanged *and* nothing new seen
  (`PageDoc::seen`, the state vector): an edit that only deletes
  (Backspace, undoing typing) doesn't move the state vector, so checking
  that alone drops it while answering "kept". **`pull(since)`** returns
  the edits after `since`, or the whole document (`Pulled::Whole`) if
  those were folded away.
- **`fold`** (every minute in `backend::jobs`) puts a log longer than
  `FOLD_AFTER` into the snapshot, for every kind at once.
- **API**: `api::docs::{open_doc, pull_doc, push_doc}`, by board and
  `DocOf`, check reading (or `Edit`, to push) on the thing it names.
  `api::page_docs` and `api::latex`'s `*_latex_file` functions are the
  same for apps released before; remove them once `MIN_APP_VERSION`
  passes those (see [Native apps](native-apps.md#versions-and-updates)).
- **Hearing about edits:** each owner's own row says it changed, as every
  edit writes it: `Topic::Page` (`board_pages_body_written`),
  `Topic::Latex` (the file's document, `latex_files_changed`),
  `Topic::WorkItem` (any change to the item, `work_items_heard`).
  `gateway::may_hear` lets anyone who can read it listen.
- **What isn't in the document** saves on its own: a page's title
  (`rename_page`; the editor takes someone else's only if its own is
  untouched), a work item's fields (`change_work_item`).

### The editor's side

`shared_text::SharedText` does the same for every kind: an editor wires
it to its screen with `Hooks` (new text to show, an edit landed, others'
edits came in) and calls `typed`, `took` and `push` as the editor
reports. A page's and a work item's editor pass its `shown` as the
`LiveEditor`'s `source`; a LaTeX file's sends it to its own bridge, and
`switch`es as files are opened.

Under it, `page_sync::DocSync` holds two documents: **main**, with
everything known, and **mirror**, what the editor shows. They differ
between others' edits arriving and the editor showing them: main's text
is *offered*, and the editor (`components::editor::code`, its bridge
`cm_bridge.js`; LaTeX's `bridge.js`) takes it in as the smallest change,
so the cursor keeps its place, and says so (`on_shown`). If it has typing
it hasn't sent yet, that goes first and the offer comes again. Typing is
turned into edits against mirror, the text it was typed into, so it never
undoes something the typist hadn't seen, and those edits go into main as
well, which merges them.

- Edits go out `PUSH_MS` after typing pauses, one send at a time,
  everything unconfirmed merged into one (`next_send`). Sending one
  again is harmless, so a send that may or may not have landed just goes
  again.
- Unconfirmed edits are kept on the device (`ui::stored`, under
  `sandhouse.page-edits.<page>` and the like, `kept_key`) and sent the
  next time it's open there. When the server can't be reached it says so
  and tries again every `RETRY_MS`.
- A send the server refuses (400) drops what was unconfirmed and reopens
  from the server's document; the client holds back a text over its
  kind's limit instead, so a big paste isn't lost.
- It pulls when the gateway says its topic changed, or every `CHECK_MS`
  without it. Leaving sends what's left on the app's root
  (`spawn_forever`); a page's PDF export and a LaTeX compile wait for
  everything to land.
- The tests in `page_sync.rs` (and `models::collab`, `tests/db/docs.rs`,
  `tests/db/latex.rs`) walk through these cases; add one when you change
  the rules.

### A new kind of text to edit together

1. A migration: a `doc_kind` value, the owner's table's `version` (bumped
   by a trigger when the text changes), a `forget_doc` trigger on it, and
   a notice its editors hear (`notify_changed`).
2. `models::collab`: a `DocOf` and a `DocKind` variant (its limit and
   noun), and a `gateway::Topic` if there's none to reuse.
3. `backend::db::docs`: an `Owner` variant and its arms (`lock`,
   `version`, `write`, ...); the compiler lists them. `gateway::may_hear`
   for the topic.
4. `api::docs::owner`: who may, for the new `DocOf`.
5. The editor: `use_shared_text` with the new `DocOf`, and its topic.
6. Tests in `tests/db/docs.rs`, and regenerate `.sqlx/` (see
   [Model changes](model-changes.md)).

### Older ways in

`api::pages::save_page_over` and `page_version` (saves over a version,
merged line by line with `models::merge::merge_text`, `Saved::Behind`)
and `save_page` (last save wins) stay for apps released before pages were
edited together, and `update_work_item` (the whole item) for those before
work items' descriptions were; remove them once `MIN_APP_VERSION` passes
them. MCP's `update_page` still saves over the version it read, and
`update_work_item` the whole item; the server merges their writes in as
above.
