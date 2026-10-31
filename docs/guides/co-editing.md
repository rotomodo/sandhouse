# Editing together

How the app keeps two people (or a person and an assistant) editing the
same thing from overwriting each other, and what to keep true when you
add a way to change something. Read this before touching how pages,
diagrams or slides save.

## The rule

Nobody's save replaces changes it never saw. Every save says which version
it started from; if someone saved in between, it's refused with theirs,
and the editor merges the two and tries again.

| What | Version | Merged by | Where |
|---|---|---|---|
| Pages (pages spaces, wikis, study notes) | `board_pages.version`, bumped by a trigger on any title or body change | line by line, `models::merge::merge_text` | `ui::pages::board::page_sync`, `page.rs` |
| Diagrams | `diagrams.version` | by shape and arrow id, `DiagramDoc::merge` | `board/diagram/editor/save.rs` |
| Presentations | `presentations.version` | by slide id, `SlideDoc::merge` | `board/slides/editor.rs` |

Work item fields and flash cards don't check versions yet: the last save
wins there.

## Pages

- **The server.** `api::pages::save_page_over(board, page, base, title,
  body)` saves only over version `base` and answers `Saved::Saved` with
  the page, or `Saved::Behind` with the latest (`db::pages::save_over`).
  `page_version` is a cheap check for an open editor.
- **The version moves with any change to the text**, however it's made:
  the `board_pages_bump_version` trigger bumps it on every update that
  changes the title or body (saves, renames, restored revisions, MCP). So
  a new way of writing a page needs nothing extra to be safe, as long as
  it writes the row. A save of identical text doesn't bump it.
- **MCP's `update_page`** reads the page, makes the edit (a new title, an
  append, a replacement) and saves over the version it read, making the
  edit again from the latest if someone got in first. With `version` from
  `read_page` it's refused instead, like `update_diagram`.
- **`save_page`** (no version, last save wins) is only for apps released
  before versions. Remove it once `MIN_APP_VERSION` passes them (see
  [Native apps](native-apps.md#versions-and-updates)).

### The editor's side

`page_sync::PageSync` holds three copies of the page: what's **typed**,
the **server**'s as last heard, and the **base** both grew from. What the
page should say is the three-way merge of those: my changes since the
base, and theirs. Lines only one side changed go that way; the same change
on both sides is taken once; the same lines changed differently keep both,
theirs first, and the page says so, so nothing is lost.

- Saves send the merge over the server's version. One that comes back
  behind brings theirs, and the next save merges again.
- Every `CHECK_MS` the page asks for the version and, if it moved, fetches
  the page and merges it in. A rename seen in the side panel fetches at
  once.
- **The live editor doesn't take in text while a block's being typed in.**
  So merged text is *offered* (passed as `source`), and only counts once
  the editor says it took it (`on_shown`). Until then the base stays put,
  so typing that carries on still merges cleanly. With `on_shown` set,
  the editor takes an offer as soon as the block is left. Without it
  (work items, cards), an outside change that comes while typing is
  dropped, as before.
- **Nothing is offered while a save is out**: the base the save comes back
  to assumes the editor didn't move under it. The tests in `page_sync.rs`
  walk through these cases; add one when you change the rules.

## Where this is going

Merging whole saves is a stopgap. The plan is one edit engine for every
kind of document: each change sent as a small edit to a shared document
(`yrs`, the Rust version of Yjs, which runs in the browser, the apps and
the server alike), stored in an edit log, passed between servers, and kept
on the device until it's sent, so typing survives going offline. The
design is drawn in the SandHouse board's *System Design* diagrams
("Co-editing without overwrites" and the rest).
