# Board settings

What a board's settings page holds, where each setting lives, and what to
keep true when adding one. Who may change what is in
[Board spaces and roles](spaces-and-roles.md#roles-and-permissions).

## The page

`/boards/<id>/settings?tab=<tab>` (`ui/pages/board/settings/`), one module
per tab. A tab shows only for those whose role has something to do in it
(`Tab::visible`), and the page only for those with any
(`Access::sees_settings`); the side panel's Settings link follows the same
rule. Everything but the Posts and History tabs loads in one call
(`api::boards::board_settings`, `BoardSettings`), shared through
`SettingsCtx`; a tab calls `reload()` after a change, and
`refresh_board()` when the change alters what the board itself says about
you (your role's permissions, its name or look).

| Tab        | Module          | Needs                    | Holds |
|------------|-----------------|--------------------------|-------|
| General    | `general.rs`    | `Customize`              | name, description; whether meetings are on (`show_meetings`: the side panel's Meetings link and the overview's next few) |
| Appearance | `appearance.rs` | `Customize`              | picture, tile color, theme, background |
| Members    | `members.rs`    | `Members` or `Invite`    | the joining role, everyone's role, Remove |
| Roles      | `roles.rs`      | anyone on the page; `Roles` to change | built-in and custom roles |
| Access     | `access.rs`     | `Settings`               | visibility, join policy |
| Posts      | `posts.rs`      | `Settings` or `Post`     | posts about the board; unlink, close |
| MCP        | `mcp.rs`        | `Settings`               | whether MCP clients may work in it (`mcp_enabled`); which roles may, and how to connect; see [MCP](mcp.md) |
| Integrations | `integrations.rs` | `Integrations`         | webhooks other apps post in its channels through; see [Webhooks](webhooks.md) |
| History    | `history.rs`    | the owner                | restoring the board's spaces to an earlier snapshot ([Board history](board-history.md)) |
| Delete     | `danger.rs`     | the owner                | deleting the board |

## How a board looks

`BoardLook` on `Board` (and the picture and color on `BoardSummary`, for
the board switcher, lists and posts):

- **Picture** and **background picture**: `board_images` rows, one per
  kind, replaced in place (a new object each time; see
  [Uploaded files](file-storage.md)). Uploads go through `backend::images`
  like avatars (a 256px square; a background at most 1920px). They're served
  at `/api/board-images/<board>/<kind>?v=<ms>` (`routes/uploads.rs`),
  `v` being when it was uploaded, so the response is cached for good and a
  new upload gets a new URL. Uploading a background picture makes it the
  background; taking it down makes a board showing it plain.
- **Tile color**: `boards.color`, one of `--tile-0…5`, or `NULL` to pick by
  the board's id (`tile_color`). `BoardTile` takes `image` and `color`;
  pass both wherever you have them.
- **Theme** and **background**: slugs in `boards.theme` and
  `boards.background` (`BoardTheme`, `BoardBackground`), `TEXT` with a
  `CHECK` so adding one is a migration replacing the check. Unknown slugs
  read as the default rather than failing. `BoardFrame` sets
  `data-board-theme` on `.bw` and `data-board-bg` on `.bw-main`;
  `board_themes.css` swaps the accent tokens and draws the backgrounds,
  from tokens only, so they follow light and dark.

To add a theme: a variant with its slug and label, its tokens in
`board_themes.css` (under both `.bw[...]` and `.bs-theme[...]`, the
settings swatch), and a migration widening `boards_theme_check`.

## Who can find and join it

`boards.visibility` (`Visibility`) and `boards.join_policy`
(`JoinPolicy`):

- **Public** boards show anyone their overview: name, description,
  members. **Private** ones show outsiders only their name and owner
  (`Board::hidden`, enforced in `db::boards::find`), take invites only
  whatever the join policy says (`JoinPolicy::effective`), and can't be
  posted about.
- **Open**: `join_board` adds them at once in the default role
  (`db::boards::join_open`), unless they asked before and were turned
  down. **Request**: they ask, as before. **Invite**: only an invite gets
  them in. `JoinButton` takes the effective policy to say Join, Ask to join
  or Invite only.

## Posts about it

`posts.board_id`. Anyone whose role has `Post` can link a public board to
a post (`api::posts::create_post`); the overview's "Post on Discover" and
the Posts tab's "Write a post" open `/post?board=<id>`, which starts with
the board picked and its name and description filled in. The composer's
board menu lists your boards with `BoardSummary::can_post`. The Posts tab lists them (`db::boards::posts_about`);
`Settings` can take the board off one (`unlink_post`; the post stays), and
a post's author can close or reopen theirs there.

## Deleting it

The owner only, typing its name (`api::boards::delete_board`). Everything
in the board cascades, posts about it too (`posts.board_id` is `ON DELETE
CASCADE`), with their comments, likes and responses. To keep a post, unlink
it first.
