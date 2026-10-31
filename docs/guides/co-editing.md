# Editing together

How the app keeps two people (or a person and an assistant) editing the
same thing from overwriting each other, and what to keep true when you
add a way to change something. Read this before touching how pages,
diagrams or slides save.

## The rule

Nobody's change replaces changes it never saw.

| What | How | Where |
|---|---|---|
| Pages (pages spaces, wikis, study notes) | a shared document per page: edits merge as they're made | `models::collab`, `backend::db::page_docs`, `api::page_docs`, `ui::pages::board::{page, page_sync}` |
| Diagrams | saves over a version, merged by shape and arrow id (`DiagramDoc::merge`) | `board/diagram/editor/save.rs` |
| Presentations | saves over a version, merged by slide id (`SlideDoc::merge`) | `board/slides/editor.rs` |

Work item fields and flash cards don't check anything yet: the last save
wins there. Diagrams and slides are next to move onto the shared
documents.

## Pages

### The document

A page's body is a [yrs](https://docs.rs/yrs) document (the Rust Yjs)
with one text in it, wrapped as `models::collab::PageDoc`. Each change
is an *edit* (bytes: "insert this here", "remove those"), and edits merge
in any order to the same text, the same one twice changing nothing. The
same code runs in the browser, the apps and the server.

- **`PageDoc::edit_to(text)`** turns a whole new text into edits: lines
  that match (the LCS `merge_text` uses) are kept, and within the lines
  that don't, only the characters that changed. That's how the editor
  (which reports whole texts) and any whole-body write become edits, and
  why two people changing one line both keep their words.
- **Only the server makes a document from text** (`PageDoc::from_text`).
  Two made separately would each insert it, and merged they'd say it
  twice. Editors always start from the server's state.
- yrs is pinned to **0.26**: 0.27 and up need a newer Rust than the
  workspace's 1.90.
- Offsets are bytes (`OffsetKind::Bytes`), as Rust strings count them;
  `edit_to` cuts only at character boundaries.

### The server

- **Tables** (`migrations/20261109000001_page_docs.sql`): `page_docs`
  holds a snapshot of each page's document up to edit `folded`, the
  `head` (last edit's number) and the page `version` it last matched;
  `page_edits` holds the edits after the snapshot, numbered per page. A
  page gets its document the first time it's opened.
- **`board_pages.body` stays the text** that everything else reads
  (search, the wiki, PDFs, MCP, links, history). Each edit that lands
  writes it in the same transaction, with a revision (`pages::record`).
- **`open`** (inside every read and write) locks the page row, loads the
  snapshot and the edits after it, and if the page's `version` has moved
  past the one the document matched, the body was written some other way
  (MCP's `update_page` via `save_over`, restoring a revision, an older
  app's `save_page_over`/`save_page`). The difference becomes a server
  edit appended to the log, so it merges with everyone's typing instead
  of replacing it. So a new way of writing a page body needs nothing
  extra, as long as it writes the row.
- **`push`** takes an edit (Edit permission, page and space not trashed),
  refuses what doesn't decode, builds on edits the server hasn't got, or
  makes the body longer than `Page::MAX_BODY`, and skips one it already
  has. "Already has" is the text unchanged *and* nothing new seen
  (`PageDoc::seen`, the state vector): an edit that only deletes
  (Backspace, undoing typing) doesn't move the state vector, so checking
  that alone drops it while answering "kept". LaTeX files
  (`latex_docs::push`) check the same way. **`pull(since)`** returns the edits after `since`, or the whole
  document (`Pulled::Whole`) if those were folded away.
- **`fold`** (every minute in `backend::jobs`) puts a log longer than
  `FOLD_AFTER` into the snapshot.
- **Hearing about edits:** triggers notify `Topic::Page(id)` on each new
  edit and on any other body write; `gateway::may_hear` lets anyone who
  can read the page listen.
- **The title isn't in the document.** It saves with `rename_page`
  (last rename wins), and the editor takes someone else's only if its own
  is untouched.

### The editor's side

`page_sync::DocSync` holds two documents: **main**, with everything
known, and **mirror**, what the editor shows. They differ between
others' edits arriving and the editor showing them: main's text is
*offered* (passed as `source`), and the editor (`components::editor::code`,
its bridge `cm_bridge.js`) takes it in as the smallest change, so the
cursor keeps its place, and says so (`on_shown`). If it has typing it
hasn't sent yet, that goes first and the offer comes again. Typing is
turned into edits against mirror, the text it was typed into, so it never
undoes something the typist hadn't seen, and those edits go into main as
well, which merges them.

- Edits go out `PUSH_MS` after typing pauses, one send at a time,
  everything unconfirmed merged into one (`next_send`). Sending one
  again is harmless, so a send that may or may not have landed just goes
  again.
- Unconfirmed edits are kept in the device's `localStorage`
  (`sandhouse.page-edits.<page>`) and sent the next time the page opens.
  When the server can't be reached the page says so and tries again every
  `RETRY_MS`.
- A send the server refuses (400) drops what was unconfirmed and reopens
  from the server's document; the client holds back a body over
  `MAX_BODY` instead, so a big paste isn't lost.
- The page pulls when the gateway says `Topic::Page` changed, or every
  `CHECK_MS` without it. Leaving the page sends what's left on the app's
  root (`spawn_forever`); a PDF export waits for everything to land.
- The tests in `page_sync.rs` (and `models::collab`, `tests/db/page_docs.rs`)
  walk through these cases; add one when you change the rules.

### Older ways in

`api::pages::save_page_over` and `page_version` (saves over a version,
merged line by line with `models::merge::merge_text`, `Saved::Behind`)
and `save_page` (last save wins) stay for apps released before pages were
edited together; remove them once `MIN_APP_VERSION` passes them (see
[Native apps](native-apps.md#versions-and-updates)). MCP's `update_page`
still saves over the version it read, and the server merges its write in
as above.

## LaTeX files

A LaTeX document's text files (`.tex`, `.bib`, `.sty`, …) work the same
way as pages, one shared document per file:

- **Server**: `db::latex_docs` is `db::page_docs` for `latex_files`:
  `latex_file_docs` (snapshot, `folded`, `head`, `version`) and
  `latex_file_edits`, the same `open` (locks the file, makes the document
  from `body` the first time, takes in a body written some other way as an
  edit), `state`, `pull`, `push` and `fold` (run by the same job). Writing a
  file whole (`db::latex::write`: an upload, MCP's `write_latex_file`)
  bumps its `version`, so it merges in.
- **API**: `api::latex::{open,pull,push}_latex_file`, by document and
  file id. The gateway's `Topic::Latex(doc)` fires on any change to the
  document: an edit to any of its files, a file added, moved or deleted, a
  compile.
- **Editor**: `pages/board/latex/doc.rs` reuses `page_sync::DocSync` for
  the open file. CodeMirror sends the file's whole text after each pause
  (`bridge.js`), and `DocSync::typed` makes the difference into edits.
  Others' edits are offered back as whole text, which the bridge applies
  as a minimal change unless it has typing Rust hasn't heard yet; then it
  sends that instead, and Rust offers again with both merged. Opening
  another file sends whatever the last one hadn't (`Work::leave`).
- Unlike pages, unsent edits aren't kept on the device yet.

## Diagrams and slides

Saves say which version they started from; if someone saved in between,
the save comes back with theirs, the editor merges the two (by shape,
arrow or slide id) and tries again. The plan is to move them onto shared
documents like pages; the design is drawn in the SandHouse board's
*System Design* diagrams ("Co-editing without overwrites" and the rest).
