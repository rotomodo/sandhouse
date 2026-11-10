# Editing together

How the app keeps two people (or a person and an assistant) editing the
same thing from overwriting each other, and what to keep true when you
add a way to change something. Read this before touching how pages,
LaTeX files, work items, diagrams or slides save.

## The rule

Nobody's change replaces changes it never saw.

| What | How | Where |
|---|---|---|
| Pages (pages spaces, wikis, study notes), LaTeX documents | a space document each (Loro), its text (a page's body, each LaTeX text file) edited live: edits merge as they're made | `models::collab`, `db::space_docs`, `api::docs`, `ui::pages::board::{shared_text, page_sync}` |
| Work items' bodies | a space document each (`models::work_item::WORK_ITEM`, with the item's id): its description edited live as a page's body is; a new title and checklist and sub-item changes are edits of it, merged by field and by id | `models::collab`, `db::work_items`, `db::subitems`, `db::space_docs`, `api::docs`, `ui::pages::board::{shared_text, page_sync}` |
| Work items' other fields | in the item's row, each field saved on its own (`WorkItemChange`), so changing one never touches the rest | `db::work_items::change`, `api::work_items::change_work_item` |
| Decks and their saved quizzes | a space document each (Loro): the app's changes and assistants' whole files become edits, merged by field and by card id; a quiz's questions change as a whole, so the last save of them wins | `models::space_doc`, `db::space_docs`, `actions::space_docs` |
| Diagrams, presentations | a space document each, as decks: merged by shape and arrow id, or slide id. The editors save the whole drawing or deck of slides from the version they started from, and the server merges it (below) | `db::diagrams::save`, `db::presentations::save`, `board/diagram/editor/save.rs`, `board/slides/editor.rs` |

### Diagram and slide editors

These editors don't run Loro yet (the text editor does, below). Each keeps
the version it last saved or loaded (a Loro version, a string) and the doc
as it was then, and a moment after each change sends the whole
`DiagramDoc` or `SlideDoc` with that version (`save_diagram`,
`save_presentation`). The server writes it as an edit from that version
(`db::space_docs::write`), so what others changed since stays, and answers
`Saved::Saved` or, when the result isn't what was sent, `Saved::Merged`
with the merged doc. The editor takes that in over what it has changed
since sending (`DiagramDoc::merge`, `SlideDoc::merge`: shape by shape and
arrow by arrow, or slide by slide, what I touched mine, the rest theirs),
as it does others' saves when `diagram_version` or `presentation_version`
has moved (both editors check when `Topic::SpaceDoc` says so, or every few
seconds without the gateway). The diagram editor's undo steps carry over
onto the merged drawing the same way.

## Shared documents

All text edited together is in a space document and runs on the same
code. Which text is a `DocOf` on the wire (`Page(id)`, `LatexFile { doc,
file }`, `WorkItem(number)`), and where it is in its document a `TextAt`
(`DocOf::text_at`): a field (a page's `body`, a work item's
`description`) or a LaTeX document's text file by its id. Its `DocKind`
has its size limit and what it's called in messages (`DocKind::fits`, `noun`),
the same on both sides.

### The document

`models::collab::PageDoc` is one text in a [Loro](https://loro.dev)
document: a space document opened at its `TextAt`
(`PageDoc::from_state_at`), whose edits are then edits of that document
(`TextAt::Own`, a document of text alone, is only for tests). Each
change is an *edit* (bytes: "insert this here", "remove those"), and
edits merge in any order to the same text, the same one twice changing
nothing. The same code runs in the browser, the apps and the server.

- **`PageDoc::edit_to(text)`** turns a whole new text into edits: lines
  that match (the LCS `merge_text` uses) are kept, and within the lines
  that don't, only the characters that changed. That's how the editor
  (which reports whole texts) and any whole-text write become edits, and
  why two people changing one line both keep their words.
- **Only the server makes a document from text** (a space document's
  `create`). Two made separately would each insert
  it, and merged they'd say it twice. Editors always start from the
  server's state.
- Offsets are bytes (`insert_utf8`, `delete_utf8`), as Rust strings
  count them; `edit_to` cuts only at character boundaries.
- **Unsent edits are a version, not a list.** Loro can't put edits
  together on their own, so the editor (`page_sync::DocSync`) keeps where
  it was before its first unconfirmed edit (`unsent_from`) and sends
  everything since (`PageDoc::since`). That carries others' edits it
  heard meanwhile too; the server already has them and passes over them.

### The server

Every text is in its space document (`db::space_docs`; see
[the plan](../plans/document-store.md)), a work item's description in
the item's body (`WORK_ITEM`, `api::docs::space_doc_of` finds it by
number):

- `api::docs` sends an editor the whole document (`space_doc::whole`: the
  snapshot with the edits after it) and pushes and pulls through
  `actions::space_docs::{state, push}`, so typing is just an edit of the
  document, checked by its kind's rules (`space_doc::accept`, with the
  limits of its `Shape`: `Page::MAX_BODY`, `latex::MAX_TEXT_FILE`,
  `WorkItemInput::MAX_DESCRIPTION`) and saved with what SQL reads from it
  (title, plain text, summary) and a version in its history
  (`space_doc_versions`) in the same transaction. **`pull(since)`**
  returns the edits after `since`, or the whole document
  (`Pulled::Whole`) if those were folded away.
- Whole writes (MCP's `write_file` and `edit_file`, with or without a
  LaTeX `path`; restoring a version; a work item's `update_work_item`
  and `change_work_item`) are server changes to the document
  (`space_docs::change`, `write`), made into edits from the document as
  it is (or the version the writer read), so they merge with everyone's
  typing instead of replacing it.
- What SQL reads is only ever taken from the document: a page's or LaTeX
  document's `space_docs.title` and `plain_text` (search, the wiki, PDFs,
  links), and a work item's `work_items.title` and `description` (search,
  links, the inbox, notifications), which saving its document writes in
  the same transaction (`space_docs::mirror`, for kinds that are
  `Kind::record`). A compile reads the document's files.
- **`fold`** (every minute in `backend::jobs`, `db::space_docs::fold`)
  puts a log longer than `FOLD_AFTER` into the snapshot.
- **API**: `api::docs::{open_doc, pull_doc, push_doc}`, by board and
  `DocOf`, check reading (or `Edit`, to push) on the thing it names.
- **Hearing about edits:** `Topic::SpaceDoc` for a page or a LaTeX
  document (every edit moves the space document's `head`,
  `space_docs_edited`), `Topic::WorkItem` for a work item (its row's
  copy is written with every edit, `work_items_heard`).
  `gateway::may_hear` lets anyone who can read it listen. A LaTeX
  document's uploads and compiles are `Topic::Latex`.
- **What the editor doesn't type** saves on its own: a page's title, icon
  and whether it's a template (`rename_page`, `set_page_emoji`,
  `set_page_template`: server changes to its document; the editor takes
  someone else's title only if its own is untouched), a work item's title,
  checklists and fields (`change_work_item`, `add_subitem`, ...).

### The editor's side

`shared_text::SharedText` does the same for every kind: an editor wires it
to its screen with `Hooks` (new text to show, an edit landed, others'
edits came in) and calls `typed`, `took` and `push` as the editor reports,
and opens its `DocSync` at the text's `TextAt`. A page's and a work item's
editor pass its `shown` as the `LiveEditor`'s `source`; a LaTeX file's
sends it to its own bridge, and `switch`es as files are opened.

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
  everything since the first unconfirmed edit as one (`next_send`).
  Sending one again is harmless, so a send that may or may not have landed
  just goes again.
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
- The tests in `page_sync.rs` (and `models::collab`,
  `tests/db/space_docs.rs`, `tests/db/latex.rs`, a work item's in
  `tests/db/actions_files.rs`) walk through these
  cases; add one when you change the rules.

### A new kind of text to edit together

Put it in a space document:

1. Its kind's `Shape`: the field as `Field::Text` with its limit.
2. `models::collab`: a `DocOf` variant, with its `text_at` and a
   `DocKind` (its limit and noun); `api::docs::space_doc_of` for which
   document it's in.
3. The editor: `use_shared_text` with the new `DocOf`, listening on
   `Topic::SpaceDoc` (or its row's topic, for a `Kind::record`).
4. Tests in `tests/db/space_docs.rs` (see [Testing](testing.md)).

### Older ways in

`update_work_item` (the whole item) stays for apps released before work
items' descriptions were edited together; remove it once
`MIN_APP_VERSION` passes them (see
[Native apps](native-apps.md#versions-and-updates)). The old page and
LaTeX file endpoints went with the move to space documents. MCP's
`write_file` writes a document whole (from the version it read), and
`update_work_item` the whole item; the server merges their writes in as
above.
