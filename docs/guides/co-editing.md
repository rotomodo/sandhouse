# Editing together

How the app keeps two people (or a person and an assistant) editing the
same thing from overwriting each other, and what to keep true when you
add a way to change something. Read this before touching how pages,
LaTeX files, work items, diagrams or slides save.

## The rule

Nobody's change replaces changes it never saw.

| What | How | Where |
|---|---|---|
| Pages (pages spaces, wikis and study notes), folders, LaTeX documents | a space document each (Loro), kept on the device (`ui::device_docs`): its text (a page's body, each LaTeX text file) edited live, edits merging as they're made; its title, icon, template flag, main file and text files' names are fields of it, merged by field and by id | `models::{collab, text_changes}`, `ui::device_docs`, `ui::components::editor::{shared_text, text_sync}`, `actions::sync` |
| Work items' bodies | a space document each (`models::work_item::WORK_ITEM`, with the item's id), on the device as pages are: its description edited live as a page's body is; its title, checklists and sub-items are edits of it, merged by field and by id | as pages, and `db::work_items`, `db::subitems` (the server's changes) |
| Work items' other fields | in the item's row, each field saved on its own (`WorkItemChange`), so changing one never touches the rest | `db::work_items::change`, `api::work_items::change_work_item` |
| Decks and their saved quizzes | a space document each (Loro), kept on the device (`ui::device_docs`): the app writes changes there, and they go up as edits, merged by field and by card id, as assistants' whole files are; a quiz's questions change as a whole, so the last write of them wins | `models::space_doc`, `ui::device_docs`, `db::space_docs`, `actions::space_docs`, `actions::sync` |
| Diagrams, sketches, presentations | a space document each, kept on the device as decks are: merged by shape and arrow id, stroke id, or slide id. The editors write the whole drawing or deck of slides to the device's copy (below) | `ui::device_docs::use_synced`, `board/diagram/editor/save.rs`, `board/draw/editor.rs`, `board/slides/editor.rs` |
| Where a document sits, and the trash | its row's (`space_docs.space_id`, `parent_id`, `position`, `trashed_at`), changed by a device's push (`PushDoc::place`, `trash`) or MCP's file tools: the last to reach the server wins, and a device shows its own until the server has it | `ui::device_docs::pending`, `db::sync::push`, `actions::space_docs` |

### Diagram and slide editors

These editors keep their own copy of the drawing or slides (for gestures
and undo) beside the device's (`ui::device_docs`), and `use_synced` keeps
the two together. It remembers the doc as the device last had it (the
base). A moment after each change, it writes the whole `DiagramDoc` or
`SlideDoc` to the device's copy (`DeviceDocs::write`), which turns it into
Loro edits and sends them up with the board's next push. When the
device's copy moves on without it (others' edits pulled in), it takes
that in over what it has changed since the base (`DiagramDoc::merge`,
`SlideDoc::merge`: shape by shape and arrow by arrow, or slide by slide,
what I touched mine, the rest theirs), and only then writes again. The
diagram editor waits until no gesture is under way, and its undo steps
carry over onto the merged drawing the same way. `use_synced` also
keeps the editor's status line (`SaveStatus::line`).

## Shared documents

All text edited together is in a space document, on the device
(`ui::device_docs`), and runs on the same code. Which text is a `DocOf`
(`Page(id)`, `LatexFile { doc, file }`, `WorkItem(id)`: the body
document has the item's id), and where it is in its document a `TextAt`
(`DocOf::text_at`): a field (a page's `body`, a work item's
`description`) or a LaTeX document's text file by its id. Its `DocKind`
has its size limit and what it's called in messages (`DocKind::fits`,
`noun`), the same on both sides.

### The document

A space document is a [Loro](https://loro.dev) document; its texts are
Loro texts. Each change is an *edit* (bytes: "insert this here", "remove
those"), and edits merge in any order to the same text, the same one
twice changing nothing. The same code runs in the browser, the apps and
the server.

- **`collab::edit_text(text, new)`** turns a whole new text into edits:
  lines that match (the LCS `merge_text` uses) are kept, and within the
  lines that don't, only the characters that changed. That's how any
  whole-text write (`space_doc::write`) becomes edits, and why two
  people changing one line both keep their words. Editors don't need
  it: they report changes (below).
- **Texts made apart merge as one.** A document can be made on a device
  (`DeviceDocs::create`), and writes go through `ensure_mergeable_text`,
  so two sides writing a text field neither had seen yet land in the
  same container rather than one replacing the other.
- Offsets are bytes (`insert_utf8`, `delete_utf8`), as Rust strings
  count them; `edit_text` cuts only at character boundaries.
- `PageDoc` (one text, opened from a document) is for tests of merging.

### The server

Every text is in its space document (`db::space_docs`; see
[the plan](../plans/document-store.md)), a work item's description in
the item's body (`WORK_ITEM`):

- An app's edits come with the board's push (`api::sync::push_board`,
  `actions::sync::push`, `db::sync::push`), each document's checked by
  its kind's rules (`space_doc::accept`, with the limits of its `Shape`:
  `Page::MAX_BODY`, `latex::MAX_TEXT_FILE`,
  `WorkItemInput::MAX_DESCRIPTION`) and saved with what SQL reads from it
  (title, plain text, summary) and a version in its history
  (`space_doc_versions`) in the same transaction. A pull
  (`api::sync::pull_board`) gives each document the edits after what the
  app has, or the whole document if those were folded away.
- Whole writes (MCP's `write_file` and `edit_file`, with or without a
  LaTeX `path`; restoring a version; a work item's `change_work_item`
  and sub-item moves) are server changes to the document
  (`space_docs::change_open`, `write`), made into edits from the document as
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
- **Hearing about edits:** the gateway brings the edits of the documents
  open on the device as they're made (`device_docs::use_doc_stream`,
  docs/plans/doc-stream.md); `Topic::BoardList` says the board's list
  changed, and the board's sync pulls it, with the documents not open.
  A LaTeX document's
  uploads and compiles are `Topic::Latex`, a work item's row
  `Topic::WorkItem`.
- **What the editor doesn't type** is a change to the device's copy like
  any other (`DeviceDocs::change`): a page's title, icon and template
  flag, a folder's name, a LaTeX document's title, main file and text
  files, a work item's title and checklists. The page editor takes
  someone else's title only if its own is untouched.

### The editor's side

The text crosses between the editor (CodeMirror, in JavaScript) and Rust
as **changes, never whole**: `[from, to, insert]` each, in UTF-16 units
(`models::text_changes`). The editor gathers what's typed between sends
(`js/src/shared/text.js`'s `Typing`) and sends it a moment after typing
pauses; others' edits come back as changes for it to apply. A page that
sent its whole text on each pause did work proportional to the page on
every keystroke, and in the apps sent it across the webview's bridge.

`components::editor::shared_text::SharedText` does this for every kind:
it opens once the document is on the device, and an editor hears from
it through `Hooks` (the text to start over from, and offers of others'
changes). The Markdown editor attaches its own when it opens
(`LiveEditor`'s `shared`: pages, work items' descriptions); a LaTeX
file's are given at the start, and it `switch`es as files are opened.
`shown` is the text as known, for what reads it whole (finding links,
showing it read-only).

Under it, `text_sync::DocSync` keeps the version of the document whose
text the editor shows (`base`), and both sides count what's happened to
that text (`rev`): each set of changes typed, each offer taken in.
Others' edits move the document on, and it *offers* the editor the
changes from what it shows, as of a `rev`. The editor (bridges
`cm_bridge.js`, LaTeX's `bridge.js`) applies an offer only if it's still
at that `rev` with no typing waiting; otherwise it sends its typing
first, which moves `rev` on and brings a fresh offer with both in. So
one offer is out at a time, and changes always land on the text they
were made for. Typing is made into edits against `base`, the text it was
typed into, so it never undoes something the typist hadn't seen:
straight into the document when nothing came in meanwhile, else into a
fork of it at `base`, whose edits are then merged in. If the two sides
ever disagree (changes that don't fit, typing at a `rev` that's gone),
the text is opened again and the editor starts over from it; each
opening counts `rev` from its own range, so typing meant for the text
before can't land on it.

- The device's copy goes up with the board's next push (`PUSH_MS`), with
  everything else changed there. It's unsent while the server's version
  vector (`Held::server`) doesn't include the device's, so a push that
  may or may not have landed just goes again, harmlessly. In the apps
  it's kept on disk and goes once there's a connection; on the website
  it's in memory, and while it's unsent in the browser's storage too
  (`device_docs::browser`), under a key of the tab's own that it holds
  a Web Lock on: a tab closed before the push leaves its key unlocked,
  and the next tab on that board (opening it, or with its next pull)
  takes it in and sends it.
- A push the server refuses starts that document over from the server's
  copy; the editor holds back a text over its kind's limit instead
  (`DocKind::fits`), so a big paste isn't lost.
- A page's PDF export and a LaTeX compile wait for the document to be
  sent (`DeviceDocs::until_sent`).
- The tests in `text_sync.rs` and `device_docs/tests.rs` (and
  `models::collab`, `models::text_changes`, `tests/db/space_docs.rs`, `tests/db/latex.rs`, a work
  item's in `tests/db/actions_files.rs`) walk through these cases; add
  one when you change the rules.

### Carets

Everyone else editing a text shows as a caret in their color with a flag
atop it, which hovered shows their avatar and username
(`components::PresenceCard`'s markup), and what they've selected tinted
(`js/src/shared/carets.js`, both editors). Where a caret is goes as a pair of Loro cursors
(`LoroText::get_cursor`, `models::gateway::Caret`), not offsets, so it
stays by the same words through edits made before it arrives
(`DocSync::caret`, `place`). Both ends work only while the editor shows
the document as it is (`DocSync::shows_now`): the editor says where it
is once its typing has gone, at that `rev` (the bridges' `sayCaret`), and
others' are placed for it after it's taken in what's come
(`SharedText::show_carets`), which it applies only if it's still at that
`rev`; between, it moves those it has along with its own typing. A
cursor names its text, so in a LaTeX document only the open file's show.
They travel over the gateway ([The gateway](gateway.md)); who they are
(`components::Person`: name, avatar and color) is the board's
(`BoardCtx::person`, given to editors as `People`), as diagrams'
pointers are, whose card shows while the mouse is near
(`overlays::pointer_under`).

### A new kind of text to edit together

Put it in a space document:

1. Its kind's `Shape`: the field as `Field::Text` with its limit.
2. `models::collab`: a `DocOf` variant, with its `doc`, `text_at` and a
   `DocKind` (its limit and noun).
3. The editor: `use_doc` for the document, and `use_shared_text` with
   the new `DocOf`.
4. Tests in `tests/db/space_docs.rs` (see [Testing](testing.md)).

### Older ways in

None: the old page, LaTeX file, checklist and whole-item endpoints went
with the move to documents on the device, and the per-kind trash, copy
and history ones with moves and the trash going into the push, so older apps need
`MIN_APP_VERSION` raised (see
[Native apps](native-apps.md#versions-and-updates)). MCP's `write_file`
writes a document whole (from the version it read), and
`update_work_item` the whole item; the server merges their writes in as
above.
