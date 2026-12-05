# Board spaces and roles

What a board holds (its spaces and meetings), and who may do what with it. Read this before adding
something that lives on a board, or anything a role should allow or stop.

## Spaces

A board starts with only its channels. Everything else lives in a
**project space** that a member adds from the overview's + tile or the side
panel (`spaces` table, `models::space`). Each space has a kind:

| Kind  | Label      | Holds                                   | UI                          |
|-------|------------|-----------------------------------------|-----------------------------|
| pages | Pages      | pages, a tree of Markdown notes, as space documents (`space_docs`, `models::page::PAGE`; a page's `parent_id` is the page above it, `position` its place among its siblings) | `board/pages_space.rs`      |
| todo  | Todo board | work items, as a list or a kanban: a `work_items` row each (number, state, assignee, labels, ...) and a space document with the row's id for its body (`models::work_item::WORK_ITEM`: title, description, checklists), not a file of its own (`Kind::record`) | `board/work_items/`         |
| wiki  | Wiki       | pages, as a pages space's, read like a docs site, opening on `spaces.home_page_id` (`wiki::home`) | `board/wiki.rs`, `pages/public_wiki.rs` |
| study | Study      | decks and their quizzes, as space documents (`space_docs`; [Flash cards](#flash-cards)), plus notes (pages) | `board/study/`, `pages/public_items.rs` |
| diagram | Diagrams | diagrams, each a canvas of shapes and arrows, as space documents (`space_docs`; [Diagram spaces](#diagram-spaces)) | `board/diagram/`, `pages/public_items.rs` |
| draw | Draw | sketches, each freehand pen and highlighter strokes on lined, squared, dotted or blank paper, as space documents (`space_docs`; [Draw spaces](#draw-spaces)) | `board/draw/` |
| slides | Slides | presentations, each a deck of slides presented live, as space documents (`space_docs`; [Slide spaces](#slide-spaces)) | `board/slides/`, `pages/public_items.rs` |
| app   | Custom app | `space_apps` (one HTML file) and `space_app_data` (what it keeps) | `board/app.rs` |
| latex | LaTeX | LaTeX documents, each a space document of its text files (`models::latex::LATEX`) with its uploads beside it, compiled to PDF, and a library of references (`latex_refs`); see [LaTeX spaces](latex.md) | `board/latex/` |

A board can have several spaces of one kind. `/boards/<id>/s/<space>` shows
any space; `board/space.rs` picks the component by kind. Every space that
holds documents (all but todo boards and apps) can have folders
(`models::folder`, `?folder=<id>` in its address): a document of their own
that others sit under by `parent_id`. The side panel's tree shows them for
pages and wikis; the other spaces' lists show the open folder's folders
atop their cards (`board/folders.rs`), and a card's ⋯ moves it into one.

Things to keep true:

- **Contents point at their space and their board.** `work_items`
  and `space_apps` have `space_id NOT NULL` with a composite
  foreign key `(space_id, board_id) REFERENCES spaces (id, board_id)`, so a
  row can't sit in another board's space. `space_docs` has both keys but
  not the composite one: `actions::space_docs::create` finds the space on
  the board first. Writes still check the space's
  kind and that it isn't in the trash (see `db::pages::create`,
  `db::work_items::create`, `actions::space_docs::create`).
- **A space in the trash takes its contents along** without touching their
  own `trashed_at`. Lists and the trash's own sections leave out rows whose
  space is trashed (join `spaces` and filter `s.trashed_at IS NULL`);
  restoring the space brings them back as they were. Deleting it cascades.
- **Numbers stay per board.** Work item numbers come from
  `boards.work_item_seq`, whichever todo board they're in, so `#12` links
  keep working.
- **Public spaces.** Wikis, diagram, slides and study spaces can be public
  (`SpaceKind::can_be_public`; a `CHECK` says the same); plain pages, todo
  boards and apps can't. Anything served to signed-out readers goes
  through a query that answers `None` for private, trashed and missing
  alike, and strips who edited: `db::spaces::public_wiki` for the space
  and its pages (`api::spaces::public_wiki`, `api::pages::public_wiki_page`;
  a study space's notes read like a wiki's pages), and
  `db::items::public_diagram` / `public_presentation` / `public_deck` for
  the rest (`api::items`, shown by `pages/public_items.rs`). Pictures on
  cards and pages are served to anyone once something public shows them
  (`db::study::card_image`). Making a space private or unpublishing it
  first says what links and embeds it would hide
  ([Links between things](links.md#who-sees-what-a-link-points-at)).
- **Private spaces are their creator's alone.** `spaces.private_to` is the
  one member who sees a private space (`Space::private`); `NULL` means the
  whole board shares it. Any member can add one, whatever their role, and
  does anything in it (edit, delete, rename, write its app). Only the creator
  (`created_by`) makes a shared space private, which unpublishes a public
  wiki and clears other people's inbox notices about its work items. Sharing
  it again takes `Permission::Spaces`. A private space can't be a public
  wiki (a `CHECK`). Deleting the account deletes their private spaces
  (`ON DELETE CASCADE`); leaving the board keeps them, hidden.
- **Members-only spaces are their members'.** Between private and the
  whole board: `spaces.members_only`, with the members in
  `space_members` (`Space::members`, `Visibility::Members`). Members on the
  list do what their role allows in it, as in a shared space. Whoever sets
  the list is always on it, and only the board's members go on it; leaving
  the board takes you off (a trigger). It can't be public either (a
  `CHECK`).
- **Changing who sees a space** is one action,
  `actions::spaces::set_visibility` (`api::spaces::set_space_visibility`,
  MCP's `set_space_visibility`), from any level to any other: private
  takes being its creator; chosen members, being its creator or `Spaces`;
  the whole board, `Spaces`; public, `Publish` (and `Spaces` from private
  or members only); leaving public, `Publish`. It clears inbox notices
  about its work items for whoever can't see it now. In the app it's every
  space's ⋯ → Visibility (`pages/board/visibility.rs`), and the space's
  settings.

  Everything that reaches into a space goes through one check:
  - **Server:** `api::boards::ensure_in(&state, board, user, Holder::X(id),
    Some(Permission::Y))` in place of `ensure_can`/`ensure_member`. It
    finds how they see the holding space (`db::spaces::sight`: shared,
    their own, on its list, or hidden) and answers 404 for one they can't
    see, lets the owner do anything in their own private space, and
    otherwise checks the permission (`None` for reads). MCP tools use
    `Ctx::within` the same way.
  - **Lists across a board** (side panel, search, the trash, inbox
    notices) take the viewer and filter with the database's
    `space_visible(s.id, s.private_to, s.members_only, $viewer)`.
  - **UI:** `use_board().can_in(space, Permission::X)` rather than `can`
    for anything inside a space.

- **Pages are seen by whoever sees their space**: no limits of their own.
  (They had some, `PageLimit`, before pages were space documents; the
  move, `backend::migrate::pages`, put each limited page and the pages
  under it in a space of its own with that limit.)

### Adding a kind

1. Add it to `space_kind` in a migration (`ALTER TYPE space_kind ADD VALUE`)
   and to `SpaceKind`, with its label, description, placeholder and slug.
2. Give it an icon in `components/icon.rs` (`space_kind`): a line icon in
   the same style as the others, not an emoji.
3. Teach `db::spaces::list` what to count for it, and `Space::summary` how
   to say it.
4. Add its component and a match arm in `SpacePage`.
5. Add a row to the table above.
6. Have its server functions and MCP tools check `ensure_in` (and
   `Ctx::within`) with a `Holder` for what they take, adding a variant to
   `db::spaces::Holder` if it's a new kind of thing, so private spaces stay
   private.
7. If what it holds should be linkable from pages (`/link`), follow
   [Links between things](links.md#making-a-new-kind-of-thing-linkable).
8. Give its tables a `space_activity` trigger (`note_space_activity` for a
   table with a `space_id`; one joining to it otherwise), so work in it
   counts towards the new space menu's order. The kind is in the order
   anyway, through `SpaceKind::ALL`; see
   [Background jobs](background-jobs.md#the-new-space-menus-order).

## Flash cards

A study space's decks and their saved quizzes are space documents
(`models::space_doc`, `db::space_docs`; see
[the plan](../plans/document-store.md)): Loro documents in `space_docs`,
with their edits in `space_doc_edits`. A deck (`models::study::DECK`,
`DeckFile`, a `.sdek` file to MCP) holds its title, description and cards
in order; a quiz (`QUIZ`, `QuizInput`, `.squiz`) its title and questions,
and its row's `parent_id` is its deck, so it goes to the trash and is
deleted with it. The app keeps them on the device (`ui::device_docs`):
it lists them from the board's metas, reads and writes them there, and
the device sends its changes up as edits; MCP writes whole files
([MCP](mcp.md#files)). What isn't in the documents stays online: each
person's progress and quiz scores (`api::study::space_records`,
`deck_records`, `answer_card`, `finish_quiz`), and copying between decks,
trash, restore and delete.

Each side of a card is
Markdown, written in the same live editor as pages
(`components::editor::LiveEditor`) and rendered by `components::Markdown`, and
each side may also have a drawing (`front_diagram`, `back_diagram`, a
`DiagramDoc` as JSON, drawn with the same canvas as diagram spaces,
`diagram::DiagramCanvas`). Things to keep true:

- **A card's id is its own**: 8 characters, kept in its deck's document,
  not a uuid. Each person's progress (`deck_progress`, by deck and card
  id) and finished quizzes (`quiz_attempts`) are rows of their own. Deleting a
  card leaves its progress, unread (reads go through the deck's
  `space_docs.item_ids`), so it comes back if the card does.
- **A side needs text or a drawing** (`CardInput::validate`), checked by
  the deck's kind on every write (`DeckKind::parse`), whoever makes it.
- **Pictures on cards** are uploaded (`api::study::upload_card_image`),
  redrawn by `backend::images` like every other upload, recorded in
  `card_images` (the bytes in R2 under the board's prefix; see
  [Uploaded files](file-storage.md)) and served at `/api/card-images/<id>` only to the board's
  members. Markdown shows pictures from https and from exactly that path
  (`markdown::safe_image`), nowhere else on the site. A picture belongs to
  the board, not a card, so deleting a card leaves it; deleting the board
  takes them all.
- **Quizzes** choose between backs' text, so a card whose back is only a
  drawing isn't quizzed (`models::study::quiz`).
- Adding and changing a card is a popup the size of the card when
  studying (`study/card.rs`); both take their size from `--st-card-w` and
  `--st-card-h` in `study.css`.

## Diagram spaces

A diagram space holds diagrams (`models::diagram`, `db::diagrams`), each
one canvas: shapes (boxes, ellipses, decisions, databases, sticky notes,
text) and arrows between them. Each is a space document
(`models::diagram::DIAGRAM`, `DiagramFile`: its title and `DiagramDoc`; a
`.sdiag` file to MCP), as decks are ([Flash cards](#flash-cards)).
The editor is `board/diagram/editor/`; drawing, shared with the
thumbnails, is `canvas.rs`. Things to keep true:

- **Changes merge.** The editor writes the whole drawing to the device's
  copy (`ui::device_docs`), which sends it up as Loro edits, and takes
  others' changes in over its own unwritten ones (`DiagramDoc::merge`).
  See [Editing together](co-editing.md#diagram-and-slide-editors). MCP
  writes the same document as a file ([MCP](mcp.md#files)).
- **Arrows stick to shapes by id.** An end with `shape` set follows the
  shape; `DiagramDoc::remove` and `merge` drop arrows whose shape is
  gone, and `validate` refuses one that points nowhere.
- **The browser makes the ids** (`Uuid::new_v4`, uuid's `v4` and `js`
  features), so a shape keeps its id from the moment it's drawn, and
  merges can match it.
- **One check for both sides.** `DiagramDoc::validate` (sizes, counts,
  colors as `#rrggbb`, finite numbers) runs on the device before writing
  and on the server before writing.
- **Who may:** any member looks; `Permission::Edit` draws, renames and
  copies; `Permission::Delete` trashes, restores and deletes.

MCP clients write `.sdiag` files, where shapes take any id the assistant
likes (`"api"`, `"db"`) and arrows point at those
(`models::diagram::file`).

## Draw spaces

A draw space holds sketches (`models::sketch`), each a space document
(`SKETCH`, `SketchFile`, a `.ssketch` file to MCP): a title, the paper
(blank, lined, squared, dotted) and strokes, each a pen's or a
highlighter's line through its points (flat, `[x0, y0, x1, y1, …]`). The
editor is `board/draw/editor.rs`; drawing, shared with the thumbnails,
is `canvas.rs`. Things to keep true:

- **Strokes are whole.** One is only ever added or rubbed out entirely
  (the eraser takes the strokes it touches), never changed, so changes
  merge stroke by stroke (`SketchDoc::merge`, via `models::merge`), and a
  stroke is a plain value in the document, not an object of its own.
- **Changes merge** as diagrams' do: the editor writes to the device's
  copy and holds others' changes back while a stroke is under way.
- **The browser makes the ids** (`Uuid::new_v4`), as for diagrams.
- **One check for both sides.** `SketchDoc::validate` (counts, colors as
  `#rrggbb`, widths, finite points within bounds) runs on the device
  before writing and on the server before writing.
- **The paper is always paper-white**, in every theme, so ink reads the
  same to everyone and in downloads (PNG, from the canvas).
- **With a stylus, fingers move the paper**, so a resting palm doesn't
  draw; two fingers pinch to zoom. Shift, Ctrl, Cmd or Space held while
  dragging moves it too, and `BackToContent` (shared with diagrams,
  `components::canvas`) brings back a sketch scrolled out of sight.
- **Any color, any width.** Pens and highlighters have a few preset
  colors and a `ColorWheel` for the rest, and a slider for their width
  (`MIN_WIDTH` to `MAX_WIDTH` in the document).
- **Who may:** any member looks; `Permission::Edit` draws, renames and
  copies; `Permission::Delete` trashes, restores and deletes.

Not yet: public sketches, links to them (`ItemKind`), others' pointers,
text and shapes on the page, pressure.

## Slide spaces

A slide space holds presentations (`models::slides`),
each a space document (`PRESENTATION`, `PresentationFile`, a `.sslides`
file to MCP): a title, a theme, and slides that each pick a layout
(title, content, two columns, section, picture) and fill it with a title,
Markdown and speaker notes. The editor and the present modes are
`board/slides/`. Things to keep true:

- **Changes merge**, exactly as for diagrams: the editor writes to the
  device's copy and takes others' changes in slide by slide
  (`SlideDoc::merge`, via `models::merge`).
- **Slides keep their ids.** The browser makes them (`Slide::new`), MCP
  keeps the ones it's sent back, and merging and following a live
  presentation both find slides by id, so a slide moved or edited mid-talk
  is still the slide people are on.
- **One check for both sides.** `SlideDoc::validate` (counts, lengths,
  unique ids) runs on the device before writing and on the server before
  writing.
- **Pictures** are uploaded like flash cards' (`api::slides::upload_slide_image`
  stores them in `card_images`), so only the board's members see them.
- **Presenting live** is in memory (`backend::presenting::PresentHub`), like
  voice calls: one presenter per presentation (their other tab takes over),
  a websocket each for them and every follower (`api::slides::present_live`,
  `follow_live`), each re-checking access on every ping. Trashing or
  deleting a presentation ends it (`PresentHub::end`, also from
  `actions::space_docs::trash`). It's per process; a
  restart ends every live presentation, and more than one server would
  need the moves to go through something shared.
- **Who may:** any member looks, presents and follows; `Permission::Edit`
  edits, renames and copies; `Permission::Delete` trashes, restores and
  deletes.

MCP clients write `.sslides` files.

## App spaces

A board's own small web app: one HTML file (`space_apps.source`, up to
512 KB), written in the space's editor by someone with
`Permission::Spaces`, or by an AI assistant through MCP (`set_app`). It's
code that runs for everyone who opens the space, which is why writing it is
a space setting and not content. Things to keep true:

- **The frame is sandboxed without `allow-same-origin`** (`board/app.rs`,
  `SANDBOX`). That gives it an opaque origin: it can't read our cookies,
  our page or `localStorage`, and requests it makes to our API go
  signed out. Never add `allow-same-origin` or `allow-top-navigation`;
  with the first, the app would be running as the site. The HTML goes in
  `srcdoc`, so there's no URL on our origin that serves it.
- **All it reaches is `sandhouse`** (`models::app::BRIDGE`, put at the
  top of the HTML by `with_bridge`), which posts messages to the page.
  `board/app.js` takes only messages whose `source` is the frame, passes
  them to `serve` in `app.rs`, which calls the server functions in
  `api::apps` as the viewer, and posts the answer back. So what an app can
  do is what its viewer may do: members read, `Permission::Edit` writes.
  - `get(key)`, `set(key, value)`, `delete(key)`, `list(prefix)`: JSON
    values by key (`space_app_data`), shared by the board. Values cross
    the wire as JSON text, parsed on the server (`serde_json` is
    server-only).
  - `me()` (`{ id, username, canEdit }`), `board()` (`{ id, name }`).
  - `onChange(callback)`: the page checks `app_data_stamp` (key count and
    last change) every 4 seconds while the space is open, and on a change
    sends every entry.
- **A bar above the frame** says it's the board's own app and can't see
  your account, since an app can draw anything, a sign-in form included.
- **Limits** (`models::app`, and `CHECK`s on the tables): keys up to 200
  characters, values up to 64 KB of JSON, 2,000 keys and 4 MB per app
  (`db::apps::set`, which locks the space so two sets can't both slip
  under).
- **Trash:** the app and its data go with the space and come back with
  it; deleting the space deletes them (`ON DELETE CASCADE`).

## Meetings

Not a space: every board has one list of meetings (`board_meetings`,
`models::meeting`), at `/boards/<id>/meetings` (`board/meetings.rs`).
Meetings are off for new boards: the board's settings turn them on
(`boards.show_meetings`), which adds Meetings to the side panel and the
next few to the overview's "Coming up" card. While they're off, the page
still opens from a link or an invite in the inbox, and says they're off.
The dev seed has meetings on the showcase board (Marine Biology 210).
Things to keep true:

- **Occurrences aren't stored.** A meeting is its first start, a length,
  a repeat (none, weekly, every two weeks) and an optional end.
  `meeting_starts()` (in the migration) works out its times, stepping
  through the wall clock of the time zone it was set in, so a 6pm meeting
  stays at 6pm when the clocks change. Use it for anything that needs the
  times; don't add a week in Rust.
- **Anything about one time is keyed by `(meeting_id, occurs_at)`**:
  answers (`meeting_rsvps`), skipped times (`meeting_skips`) and sent
  reminders (`meeting_reminders`). Writes check `occurs_at` is a real time
  of the meeting, and changing a meeting drops answers and skips for times
  it no longer meets (`db::meetings::forget_lost_times`).
- **Reminders** come from one of the background jobs (`backend::jobs`),
  once a minute. Only one process runs the jobs at a time, but claiming the
  `meeting_reminders` row first is what makes sure a handover between
  processes, or a restart, never sends one twice. The same loop clears out
  what's a month past.
- **Times show in the viewer's zone** (`ui::local_time`), so meeting
  lists load in the browser, not with the server's render.
- **Who may:** any member answers; `Permission::Meetings` schedules, changes,
  skips one time or stops a series; cancelling is `Meeting::cancellable_by`
  (whoever scheduled it, or `Permission::Delete`).

## Roles and permissions

What a member may do is a set of **permissions** (`models::permission`).
Each comes from their **role**: one of the built-in roles
(`board_members.role`, `Role`), or one the board made itself
(`board_custom_roles`, `CustomRole`), set on the member as
`custom_role_id`.

| Permission (slug)              | `Permission` | Lets them                                              |
|--------------------------------|--------------|--------------------------------------------------------|
| `content.edit`                 | `Edit`       | add and change pages, work items, decks, cards         |
| `spaces.manage`                | `Spaces`     | add, rename, reorder and set up spaces                 |
| `meetings.schedule`            | `Meetings`   | schedule and change meetings                           |
| `content.delete`               | `Delete`     | trash, restore, delete; cancel anyone's meeting        |
| `members.invite`               | `Invite`     | let people in, invite them, turn requests down         |
| `members.manage`               | `Members`    | change roles, remove people, pick the joining role     |
| `roles.manage`                 | `Roles`      | create, change and delete roles                        |
| `channels.manage`              | `Channels`   | add and remove channels                                |
| `wiki.publish`                 | `Publish`    | make spaces public (wikis, diagrams, slides, study)    |
| `board.customize`              | `Customize`  | name, picture, color, theme, background, overview      |
| `board.settings`               | `Settings`   | who can find and join, posts about the board, MCP      |
| `board.post`                   | `Post`       | post about the board on Discover                       |
| `mcp.read` / `mcp.write`       | `McpRead` / `McpWrite` | use the board through MCP (see [MCP](mcp.md)) |
| `integrations.manage`          | `Integrations` | make, change and delete webhooks (see [Webhooks](webhooks.md)) |

Everyone on a board can read it, chat, talk in voice, study and answer
meetings; those need no permission.

Without `Delete`, `Edit` still trashes, restores and deletes a document
(a page, diagram, deck, folder…) that only you have worked on: you made
it and everything under it, and nobody else has changed any of them
(`space_docs.others_edited`, kept by a trigger from `updated_by`;
`Actor::may_bin`). So a page made by mistake needs no admin to clear it.
Work items and spaces still need `Delete`.

The built-in roles' default sets (`Role::default_permissions`, and
`builtin_role_permissions()` in the migration, which a database test keeps
equal):

| Role         | Default set                                                    |
|--------------|----------------------------------------------------------------|
| Viewer       | nothing                                                        |
| Collaborator | edit, spaces, meetings, MCP read and write                     |
| Editor       | and delete                                                     |
| Admin        | everything                                                     |
| Owner        | everything, always; also makes admins and deletes the board. One per board; never changes. |

A board can change the set of any built-in role but the owner's
(`board_role_permissions`, a row only for roles it changed), and add its
own roles, each a name and a set. A member with a custom role holds its set
instead, and their built-in `role` is `viewer`, which is what they're left
with if it's deleted. People who join start in the board's default role:
viewer, collaborator or editor (`default_role`), or a custom one
(`default_custom_role_id`).

**Nobody hands out more than they hold** (`Access::can_handle`,
`Access::can_grant`): you change or remove a member, give a role, or define
or edit one, only if what's involved is strictly less than your own set.
The owner is the exception. Since an admin holds everything, only the owner
makes admins, and admins can't change each other.

Check permissions, never roles:

- **Server:** `api::boards::ensure_can(&state, board, user, Permission::X)`
  at the top of the server function; it returns the member's `Access`.
  Reads need only `ensure_member`. Anything inside a space uses `ensure_in`
  instead (see private spaces, above).
- **Database:** don't check permissions in queries, except where a query is
  the whole check (`db::boards::accept`, `invite`, `decline` take `by`);
  those, and anything else that needs to know in SQL (`notify_managers`,
  `mine`), ask `board_member_permissions(board, user)`.
- **UI:** `use_board().can(Permission::X)` (or `can_in(space, …)` inside a
  space) to hide buttons, menus and drag handles. It's only for looks; the
  server check is what counts.

When something new needs its own permission: add the variant (with its
slug, label, description and refusal) to `Permission`, put it in
`PERMISSION_GROUPS`, give it to the right built-in roles in
`Role::default_permissions`, and in a new migration replace
`builtin_role_permissions()` to match. Boards that changed a built-in role
keep their set as it was, without the new permission, so think about
whether to add it to their `board_role_permissions` rows too.

The settings page (`board/settings/`) lists the roles and their sets in its
Roles tab, and members (their roles, the default role and Invite) in its
Members tab: the members card (`board/members.rs`), which
`/boards/<id>/members` also shows to those without that tab.

## Seed

The migration that added spaces gave existing boards a Todo and a Pages
space, with random ids; on a fresh database it runs before the seed, when
there are no boards. So `build/dev/seed/seed.sql` adds spaces only where
the board has none of that kind, and seeded rows (work items, labels) find
theirs with `pg_temp.space_of(board, kind)`, defined in the seed. Use it
for anything new that goes in a space. The seed's documents
(`seed/files/<board>/<space kind>/`) go in the same space, the board's
first of that kind (`backend::seed`). See "Rows a migration also makes"
in [Model changes](model-changes.md).
