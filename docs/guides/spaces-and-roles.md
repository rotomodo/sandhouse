# Board spaces and roles

What a board holds (its spaces and meetings), and who may do what with it. Read this before adding
something that lives on a board, or anything a role should allow or stop.

## Spaces

A board starts with only its channels. Everything else lives in a
**project space** that a member adds from the overview's + tile or the side
panel (`spaces` table, `models::space`). Each space has a kind:

| Kind  | Label      | Holds                                   | UI                          |
|-------|------------|-----------------------------------------|-----------------------------|
| pages | Pages      | `board_pages`, a tree of Markdown notes | `board/pages_space.rs`      |
| todo  | Todo board | `work_items`, as a list or a kanban     | `board/work_items.rs`       |
| wiki  | Wiki       | `board_pages`, read like a docs site    | `board/wiki.rs`, `pages/public_wiki.rs` |
| study | Study      | `study_decks` and their cards, plus notes in `board_pages` | `board/study/` |

A board can have several spaces of one kind. `/boards/<id>/s/<space>` shows
any space; `board/space.rs` picks the component by kind.

Things to keep true:

- **Contents point at their space and their board.** `work_items`,
  `board_pages` and `study_decks` have `space_id NOT NULL` with a composite
  foreign key `(space_id, board_id) REFERENCES spaces (id, board_id)`, so a
  row can't sit in another board's space. Writes still check the space's
  kind and that it isn't in the trash (see `db::pages::create`,
  `db::work_items::create`).
- **A space in the trash takes its contents along** without touching their
  own `trashed_at`. Lists and the trash's own sections leave out rows whose
  space is trashed (join `spaces` and filter `s.trashed_at IS NULL`);
  restoring the space brings them back as they were. Deleting it cascades.
- **Numbers stay per board.** Work item numbers come from
  `boards.work_item_seq`, whichever todo board they're in, so `#12` links
  keep working.
- **Public wikis.** Only a wiki can be public (a `CHECK` says so). Anything
  served to signed-out readers (`api::spaces::public_wiki`,
  `api::pages::public_wiki_page`) goes through `db::spaces::public_wiki`,
  which answers `None` for private, trashed and missing alike, and strips
  who edited.

### Adding a kind

1. Add it to `space_kind` in a migration (`ALTER TYPE space_kind ADD VALUE`)
   and to `SpaceKind`, with its label, description, placeholder and slug.
2. Give it an icon in `components/icon.rs` (`space_kind`): a line icon in
   the same style as the others, not an emoji.
3. Teach `db::spaces::list` what to count for it, and `Space::summary` how
   to say it.
4. Add its component and a match arm in `SpacePage`.
5. Add a row to the table above.

## Meetings

Not a space: every board has one list of meetings (`board_meetings`,
`models::meeting`), at `/boards/<id>/meetings` and, if the board's
settings turn it on (`boards.show_meetings`, off by default), in the
overview's "Coming up" card (`board/meetings.rs`). Things to keep true:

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
- **Reminders** come from a loop in `server::spawn_meeting_reminders`,
  once a minute: claiming the `meeting_reminders` row first is what stops
  a second server, or a restart, sending them twice. The same loop clears
  out what's a month past.
- **Times show in the viewer's zone** (`ui::local_time`), so meeting
  lists load in the browser, not with the server's render.
- **Who may:** any member answers; `Permission::Edit` schedules, changes,
  skips one time or stops a series; cancelling is `Meeting::cancellable_by`
  (whoever scheduled it, or `Permission::Delete`).

## Roles

Each member has a role (`board_members.role`, `models::board::Role`), in
order from least to most:

| Role         | Can                                                         |
|--------------|-------------------------------------------------------------|
| Viewer       | read everything, chat, talk in voice channels, study, answer meetings |
| Collaborator | and add and change spaces, pages, work items, decks, meetings |
| Editor       | and move things to the trash, restore or delete them, cancel any meeting |
| Admin        | and let people in, change roles, manage channels, make wikis public |
| Owner        | and make or remove admins. One per board; never changes.    |

People who join start in the board's `default_role` (viewer, collaborator
or editor; collaborator unless the owner or an admin changes it on the
board's Members and roles page).

What a role allows is one place: `Role::can(Permission)`, with
`Permission::{Edit, Delete, Manage, Own}`. Use it everywhere rather than
comparing roles:

- **Server:** `api::boards::ensure_can(&state, board, user, Permission::X)`
  at the top of the server function. Reads need only `ensure_member`.
  Viewers may still do what's theirs alone, like studying, chatting or
  talking in voice.
- **Database:** don't check roles in queries, except where a query is the
  whole check (`db::boards::accept`, `invite`, `decline` take `by` and look
  for an admin or owner row).
- **UI:** `use_board().can(Permission::X)` to hide buttons, menus and drag
  handles. It's only for looks; the server check is what counts.

`Role::can_assign` says who may give or take which role: nobody touches the
owner, only the owner makes or removes admins, and nobody changes their own.

When you add something with its own actions, decide which permission each
needs, check it in the server function, and gate the UI the same way. Add
a line to the Can column if a role gains something new, and to the
descriptions in `Role::description`, which the settings page shows.

## Seed

The migration that added spaces gave existing boards a Todo and a Pages
space, with random ids; on a fresh database it runs before the seed, when
there are no boards. So `build/dev/seed.sql` adds spaces only where the
board has none of that kind, and seeded pages and work items find theirs
with `pg_temp.space_of(board, kind)`, defined in the seed. Use it for
anything new that goes in a space. See "Rows a migration also makes" in
[Model changes](model-changes.md).
