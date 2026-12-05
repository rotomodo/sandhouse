# MCP

How AI assistants and other tools work in boards over the Model Context
Protocol: the endpoint, signing in (OAuth) and tokens, who may do what, the
tools, adding one, and setting up each assistant. Board permissions are in
[Board spaces and roles](spaces-and-roles.md#roles-and-permissions).

## The pieces

| What | Where |
|------|-------|
| Endpoint, JSON-RPC, auth, origin check | `crates/backend/src/mcp/mod.rs` |
| The tools: schemas, handlers | `crates/backend/src/mcp/tools/`, a file per area (`files.rs`, `work_items.rs`, ...) |
| What every tool shares: `Tool`, the catalog, `Ctx`, schema helpers, lookups | `crates/backend/src/mcp/tools.rs` |
| Access checks, and the changes the app makes too | `crates/backend/src/actions/` ([Actions](actions.md)) |
| Tokens (hash, list, revoke, authenticate) | `crates/backend/src/db/api_tokens.rs`, `crates/models/src/token.rs`, `crates/api/src/tokens.rs` |
| Making tokens | Account → Access tokens (`ui/pages/account/tokens.rs`, `/account/tokens`) |
| The board's switch and who can use it | Board settings → MCP (`ui/pages/board/settings/mcp.rs`) |
| Tables | `boards.mcp_enabled`, `api_tokens` (`migrations/20261025000005_mcp.sql`) |
| OAuth: discovery, registration, sign-in, tokens | `crates/backend/src/oauth.rs`, `crates/backend/src/db/oauth.rs`, `models::oauth` |
| The consent page, and connected apps | `ui/pages/oauth.rs` (`/oauth/consent/<id>`), Account → Access tokens |
| OAuth tables | `oauth_clients`, `oauth_requests`, `oauth_grants`, `oauth_refresh_tokens`, `api_tokens.grant_id` (`migrations/20261026000001_oauth.sql`) |
| Assistants on this computer: the desktop app as their MCP server (`--mcp`), connecting them | `crates/ui/src/native/agents/` (`relay.rs`, `clients.rs`), Account → Access tokens (`ui/pages/account/tokens.rs`, `ThisComputer`) |
| WebMCP: the tools for an agent in the browser | `crates/ui/src/webmcp.{rs,js}`, `crates/backend/src/mcp/browser.rs` (`POST /api/webmcp`) |
| Setup for each assistant, and the plugin | [Rotomodo/sandhouse-mcp-server](https://github.com/Rotomodo/sandhouse-mcp-server) |

## The endpoint

`POST /mcp`, the Streamable HTTP transport in its plainest form: each
request is one JSON-RPC message (or a batch) and gets one
`application/json` response; notifications get `202`. There's no event
stream and no session, so `GET` and `DELETE` answer `405`. It speaks
protocol versions `2025-06-18`, `2025-03-26` and `2024-11-05` (whichever
the client asks for, else the newest), and answers `initialize`, `ping`,
`tools/list`, `tools/call`, and empty `resources/list`,
`resources/templates/list` and `prompts/list`.

A request with an `Origin` header that isn't `PUBLIC_URL`'s gets `403`,
so a web page elsewhere can't drive it through someone's browser. MCP
clients don't send one.

To try it by hand:

```sh
curl -s "$PUBLIC_URL/mcp" -H "Authorization: Bearer $TOKEN" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_boards","arguments":{}}}'
```

Connecting Claude Code, which signs in through OAuth (run `/mcp` and pick
the server):

```sh
claude mcp add --transport http sandhouse "$PUBLIC_URL/mcp"
```

or with a personal token, for scripts and clients without OAuth:

```sh
claude mcp add --transport http sandhouse "$PUBLIC_URL/mcp" --header "Authorization: Bearer $TOKEN"
```

In Claude on the web or desktop: Settings → Connectors → Add custom
connector, with `$PUBLIC_URL/mcp`. Hosted Claude has to reach the server,
so not `localhost`.

## One set of tools, three ways in

The tools, and every check of who may use them, are written once, on the
server (`backend::mcp`). Each way in only carries messages to them:

- **`/mcp`**, for any MCP client, with a token (personal, or OAuth).
- **WebMCP**, for an agent in the browser, with the website's session
  (below).
- **The desktop app**, for an assistant on the same computer: `SandHouse
  --mcp <assistant>`, which sends each message on to `/mcp` with a token
  the app made for it (below).

A new tool, or a change to who may use one, reaches all three at once.

## WebMCP: agents in the browser

The website offers the same tools to an agent built into the browser
([WebMCP](https://webmachinelearning.github.io/webmcp/)): while someone's
signed in, `ui::webmcp` (in `Shell`, web only) asks `/api/webmcp` for
`tools/list` and registers each tool with `document.modelContext` (or
`navigator.modelContext`, Chrome's early preview), and each call is a
`tools/call` sent back there. The apps' web views have no agent, so they
don't.

The page decides nothing. `/api/webmcp` (`mcp::browser`) takes the session
cookie in place of a token, as a read-and-write `Bearer` for all the user's
boards with no `token_id`, and runs the same dispatch as `/mcp`, so the
board's switch, `mcp.read` / `mcp.write`, the role's permissions and a
verified email all hold, checked on the server. Hiding tools in the page
would check nothing: an agent in the browser can run any script there. It
only takes JSON from our own origin (`Origin`, and `Sec-Fetch-Site` when
sent), which a page elsewhere can't send without a CORS preflight we never
answer. Changes are logged as `browser session (WebMCP)`.

An agent driving the page itself (clicking, typing) is the person, as far
as the server can tell; WebMCP is the way in that's held to MCP's rules.

## Assistants on this computer

The desktop apps connect Claude Code, Claude Desktop and Cursor with a
click (Account → Access tokens → Assistants on this computer), so nobody
copies a token or signs in again (`ui::native::agents`):

- **Connecting** adds a server `sandhouse` to the assistant that runs the
  app's own program with `--mcp <assistant>` (`claude-code`,
  `claude-desktop`, `cursor`), replacing any `sandhouse` it had. Claude
  Desktop's and Cursor's are JSON files, changed in place
  (`clients::change_servers`, everything else kept; a file that isn't JSON
  is refused, not written over); Claude Code is asked with `claude mcp add
  --scope user`, or, if its command isn't found, shown the command. Then
  the app makes a personal token, read only or read and write as picked,
  all boards, never expiring, named "<assistant> on <computer>", keeps
  it in the credential store beside the session (`mcp.<assistant>`), and
  revokes the one it had before. It's in the token list like any other;
  revoked there, the assistant shows as not connected.
- **`--mcp`** (`relay`, before the window or the one-copy check in
  `main`): reads JSON-RPC lines on stdin, sends each to `/mcp` with the
  token (read again each time, so connecting again needs no restart), and
  writes the answer as a line on stdout; stdout is the protocol, so
  anything else goes to stderr. Not connected, revoked or offline, each
  request gets a JSON-RPC error saying what to do.
- **Disconnecting** takes `sandhouse` out of the assistant (only if it's
  the app's, started with `--mcp`), and revokes and forgets the token.
  **Signing out** of the app forgets every assistant's token on the
  computer (`agents::forget_all`); the tokens stay in the list until
  revoked.

The program is the AppImage's own file (`$APPIMAGE`) on Linux, else the
running executable, so moving the app means connecting again. Not on iOS.

## Tokens

Personal access tokens, `sh_pat_` and 43 URL-safe characters, made on the
account page and shown once. Only a SHA-256 of each is stored
(`auth::session::hash_token`, as for sessions), with its first characters
(`prefix`) so people can tell theirs apart. A token says:

- **access**: `read` (only tools that read are listed or run) or `write`;
- **boards**: all the user's (`board_ids` NULL, including boards joined
  later) or a list of them, checked to be theirs when made;
- **expiry**: 30, 90 or 365 days, or never.

A missing, revoked or expired token, or one whose user is suspended, gets
`401` with a `WWW-Authenticate: Bearer` challenge naming the OAuth
metadata (`resource_metadata`), which is how clients know to sign in. `last_used_at` is
written at most once a minute. Twenty live tokens per person.

## Who may do what

A call goes through only if all of these allow it (`Actor` in
`backend::actions::actor`, which tools reach through `ctx.actor`,
`ctx.board` and `ctx.within`):

1. The token: its access (`write` for any change) and its boards.
2. The board: `boards.mcp_enabled`, off until someone whose role has
   `board.settings` turns it on in the MCP tab.
3. The user's role there: `mcp.read` to use MCP at all; `mcp.write`, a
   verified email, and the permission the same change needs in the app
   (`Edit` to write a page, `Delete` to trash it, `Spaces` to add a space)
   to change anything.

By default collaborators and up have `mcp.read` and `mcp.write` and
viewers neither; custom roles have whatever they're given. MCP never lets anyone
do more than their role does in the app.

Failures that the assistant can act on (no access, a bad argument, nothing
by that id) come back as a tool result with `isError: true` and a sentence
saying why; only an unknown tool or broken JSON-RPC is a protocol error.
Every change is logged with the tool, user and token.

## The tools

Read: `list_boards` (what the token can do on each board), `get_board`
(spaces with their ids, members, your permissions), `search` (pages and
work items), `list_trash` (everything in the board's trash you can see,
with the tool that restores each), `list_work_items` (with each item's
sub-items done and total, labels and comment count), `get_work_item`
(with its labels, its checklists and their sub-items' ids, and its
comments), `list_labels`, `list_meetings`, `get_app` (a custom app's
HTML), `get_app_data`, and `list_files`, `read_file`, `file_history` and
`read_file_version` (below).

Write: `create_space`, `create_work_item` (notifies the board, like the
app), `update_work_item` (assign by username; labels by name, all of
them), `trash_work_item`, `set_app` (writes a custom app's HTML; needs
`spaces.manage`, like the app's own editor), and the file tools (below).

More writes, each the same action as the app's (one file per area in
`mcp/tools/`):

- Files (`tools/files.rs`): every space document (`models::space_doc`:
  pages, decks and quizzes, diagrams, presentations, LaTeX documents)
  read and written as files, moved, copied, trashed and put back to an
  old version, below.
- Work items (`tools/work_items.rs`): `move_work_item` (another state's
  column, or a place in one), `restore_work_item`, `create_label` (on a
  todo board; the next color round if none is given) and
  `add_work_item_comment` (tells whoever it @mentions and the assignee).
- Spaces (`tools/spaces.rs`): `update_space` (title, emoji), `move_space`,
  `set_space_visibility` (private, chosen members by username, the board,
  or public), `trash_space`, `restore_space`.
- Apps (`tools/apps.rs`): `set_app_data` and `delete_app_data` (what a
  custom app keeps; `Edit`).
- Sub-items (`tools/subitems.rs`; `Edit` on the item's todo board, and on
  the other item's to move one there): `add_subitems` (several at once,
  all checked before any goes in; into the checklist titled `checklist`,
  made if there's none, or the item's last), `update_subitem` (tick, rename),
  `move_subitem` (to another work item with `to`, or reorder within its
  own with `before`), `promote_subitem` (a work item of its own) and
  `delete_subitem` (gone for good: a sub-item has no trash).
- Meetings (`tools/meetings.rs`): `create_meeting` (RFC 3339 times and an
  IANA time zone; a voice channel by name), `update_meeting` (what's left
  out stays), `skip_meeting` and `stop_meeting` (one time of a series, or
  all after one, by its `starts_at` from `list_meetings`),
  `cancel_meeting` (your own, or anyone's with `content.delete`),
  `answer_meeting` (going, maybe, not_going or none).
- Pictures (`tools/images.rs`): `upload_image`, below.
- LaTeX (`tools/latex.rs`): `compile_latex_doc` (a `.stex` file's id;
  the errors with their files and lines, the end of the log and the
  PDF's address), and the space's library: `list_references`,
  `find_references` (DOI, arXiv id or title), `add_references` (BibTeX)
  and `remove_reference`. The documents and their files are files
  (below).

Not yet: channels and chats, and anything in a board's settings. Deleting anything for good stays
in the app, as do settings, on purpose.

### Files

Everything spaces hold but work items and apps (pages, decks and
quizzes, diagrams, presentations, LaTeX documents) is a space document
([the plan](../plans/document-store.md)), and assistants edit them as
files, the way they edit code: one set of tools for every kind, each
kind's file its text (`Kind::render`, `unrender`: JSON, or Markdown for
a page). How to write each kind (`Kind::guide`) is in `create_file`'s
description of `content`.

A work item's body (`models::work_item::WORK_ITEM`: title, description,
checklists) is a space document too, with the item's id, but not a file:
`list_files` leaves it out, `read_file`, `file_history` and
`read_file_version` take its id, and the rest refuse it
(`actions::space_docs::not_record`); the work item and sub-item tools
change it.

- A page is `.smd` (`models::page::PageFile`): Markdown under a header,
  `---`, `title:`, and if wanted `emoji:` and `template: true`, `---`.
  Pages nest: one under another is in its folder.
- A folder (`models::folder::FOLDER`) is a directory, in any document
  space: its text is its name, and anything but a quiz goes in one
  (`parent_id`), folders too.

- A deck is `.sdek` (`models::study::DeckFile`: title, description,
  cards with their ids, fronts, backs and drawings); a quiz `.squiz`
  (`QuizInput`: title and questions, each with two to six choices, or one
  to type, and which is right).
- A diagram is `.sdiag` (`models::diagram::file`: title, shapes, edges).
  A shape's id may be any short name (`"api"`), which
  `space_doc::object_uuid` turns into the same uuid every time, so a file
  written again by names finds the same shapes; sizes may be left out
  (the kind's own); an arrow's ends are a shape's id or `{x, y}`.
  `read_file` gives it in that form, with the real ids.
- A sketch is `.ssketch` (`models::sketch::SketchFile`: title, paper,
  and strokes, each a tool, a color, a width and flat points); a stroke's
  id may be left out.
- A presentation is `.sslides` (`models::slides::PresentationFile`:
  title, theme, and slides each with an id, a layout, a title, Markdown
  `body` and `aside`, and `notes`).
- A LaTeX document is `.stex` (`models::latex::LatexProject`: title, the
  main file's path, and its text files, each an id, a path and a body),
  one file for the whole project. Uploaded files (figures, fonts) aren't
  in it: they're kept beside it (`latex_uploads`), and `read_file` lists
  them with the last compile. With a `path`, `read_file`, `write_file`
  and `edit_file` work on one file of it as it is (no JSON escaping of
  backslashes): `write_file` with `content` or, for an upload, `data`
  (base64), through `actions::latex::write_file`; `edit_file` edits that
  file's body in the document from the version just read. `move_file`
  with `path` and `to` renames one (uploads too), `trash_file` with
  `path` deletes one. A text file is removed or renamed by writing the
  whole `.stex` without it or with its new path; a whole write (or a
  version put back) is refused if a text file would be where an upload
  is (`actions::latex::check_texts_clear`).

The tools:

- `list_files`: the board's files (or one space's), as paths
  `<space>/<title>.<extension>` (`file_name`, ` (2)` after a repeated
  title in the same folder), with ids, in order. A folder's path ends in
  `/`. What's in a folder or another file follows it, under its path,
  with its `parent_id`: a page under a page at
  `<space>/<page>/<title>.smd`, a deck's quizzes at
  `<space>/<deck>/<quiz>.squiz`.
- `read_file`: the text, and a `version` to write from
  (`space_doc::version`: Loro's frontiers, base64).
- `write_file`: the whole text, with the `version` it was read at. It's
  made into an edit from that version, so what others changed since is
  kept (the same merge as two people typing, `db::space_docs::write`).
  Items keep their `id`s; new ones may leave it out and get one
  (`fill_ids`; a slide or arrow, one made from where it is, so writing
  the same file again gives the same one). A card's id is its own, 8
  characters, kept in its deck: everyone's progress on it
  (`deck_progress`) goes by it. A quiz's
  questions are one value, so the last write of them wins.
- `edit_file`: one `old_string` → `new_string` in the text, refused unless
  it's there exactly once, written from the version just read.
- `create_file`: `kind` (the extension or the name; `folder` for a
  folder, its name the `content`), `content`, and for a quiz
  `parent_id`, its deck in the same space; for anything else, `parent_id`
  is a folder to put it in (or, for a page, a page to put it under), and
  `template_id` makes a page from a template
  (`actions::pages::create_from_template`: a copy of that page and those
  under it, placeholders filled in at UTC), `content` then written over
  it if given.
- `duplicate_file`: a copy in the same place, as "Copy of …" (a quiz's
  on the same deck), last. Not a folder. A page's is `actions::pages::duplicate`'s:
  with the pages under it, right after it. A LaTeX document's takes
  copies of its uploads.
- `move_file`: within its space (`actions::space_docs::place`): into
  the folder `parent_id` (or a page under a page) or to the top, just
  before `before_id` or last; siblings of every kind share one order.
  Never into itself or something in it; not a quiz, which stays in its
  deck.
- `trash_file`, `restore_file`: everything under it goes along (a
  folder's contents, a deck's quizzes, the pages under a page); one put
  back while its folder is still in the trash comes back at the top. A
  presentation stops being presented.
- `file_history` (`db::space_docs::versions`: each stretch of someone's
  editing is a version), `read_file_version` (the text then, and its
  lines added and removed since the version before),
  `restore_file_version` (`actions::space_docs::restore_version`: written
  from the document as it is now as a version of its own, so the history
  after it stays; like any write it takes `Delete` if it would take out
  cards there now).

There's no tool to rename: writing a new `title` does it.

Each goes through `actions::space_docs`: reading (and the history)
takes what reading the space does, writing and moving `Edit`, taking
things out (cards) and the trash `Delete`, or `Edit` for a file only the
caller has worked on (`Actor::may_bin`).
Pictures on pages, cards and slides are uploaded with `upload_image`
(`page_id`, `deck_id`, `presentation_id`) and written into the Markdown.

### Pictures

`upload_image` takes a picture as base64 (or a `data:` URL; nothing is
fetched from an address) and what it's for: a page (wiki pages and study
notes too), a work item, a deck's cards or a presentation's slides. It
needs `Edit` on that, keeps the picture like one uploaded in the app
(`actions::images::upload`: redrawn, at most 1600 pixels a side, the
hourly limit, members only) and answers its address and `![alt](…)`
Markdown, which the assistant then writes into the page, description,
card or slide with the tools that edit those. `/mcp` takes bodies up to
the picture limit plus base64's third (`mcp::router`).

## Adding a tool

1. A `Tool` in its area's `TOOLS`, in `mcp/tools/<area>.rs` (a new area
   gets a file of its own and an entry in `GROUPS`, in `tools.rs`, which
   sets the order `tools/list` gives): a snake_case name, its handler
   (`run: handler!(the_fn)`, which parses the arguments into the fn's
   `Deserialize` struct), a title, a description written for the model
   (what it does, what ids it takes and where they come from), its
   `effect` (`Effect::Read`, `Write`, or `Destructive` for trashing and
   deleting), and its JSON Schema: `schema_of::<Args>` for its arguments'
   struct, which derives `JsonSchema` beside `Deserialize`, each field's
   doc comment its description (`slugs::<T>` for a field that takes a
   slug). Older tools still write theirs by hand with `object(...)`, with
   every required field among the properties; a unit test checks.
2. The handler. One that changes something the app also changes calls
   the same action as the app's server function (`actions::work_items::change`
   and so on; see [Actions](actions.md)), with `&ctx.actor`, after its
   own parsing; write the action first if there isn't one. One that reads
   starts with `ctx.board(board, need)`, or `ctx.within(board, thing, need)`
   for something in a space, where `need` is `Need::Read` or
   `Need::Write(<the app's permission>)`. The actor remembers what it
   looked up, so checking first and then calling an action, or checking
   twice (see `create_work_item`), costs no more queries. Refuse with
   `refused(...)`, worded for the assistant to fix or pass on. Lookups
   more than one area needs (`live_space`, `spaces_of`, `members_named`)
   are in `tools.rs`.
3. New queries get a database test (`tests/db/`); see
   [Testing](testing.md).
4. The list above, and `TokenAccess::description` if what a token can do
   reads differently.
5. The help article users read, `crates/ui/src/pages/docs/assistant-access.md`
   (its table of what assistants can do), and the skills in the plugin
   repository (below) if the tool changes how they should work.

## OAuth

Clients like Claude connect with the server's address alone: they sign the
user in here and get tokens they renew themselves. It's OAuth 2.1 as the MCP
spec has it, in `backend::oauth` (whose header walks through the flow):

| Route | What it is |
|---|---|
| `GET /.well-known/oauth-protected-resource` (and `…/mcp`) | RFC 9728: this resource (`$PUBLIC_URL/mcp`) and its authorization server (`$PUBLIC_URL`) |
| `GET /.well-known/oauth-authorization-server` | RFC 8414: the endpoints below, PKCE S256, public clients only |
| `POST /oauth/register` | RFC 7591 registration, open to anyone; 300 an hour all told |
| `GET /oauth/authorize` | Checks the request, sends signed-out people to sign in and back, then to the consent page |
| `/oauth/consent/<id>` | The consent page: the app, where it redirects, read or write, which boards |
| `POST /api/oauth/consent` | The consent form; redirects to the app with a code, or `access_denied` |
| `POST /oauth/token` | `authorization_code` (with PKCE) and `refresh_token` grants |
| `POST /oauth/revoke` | RFC 7009 |

What it gives out:

- **A grant** (`oauth_grants`) per "Allow": the access and boards picked,
  like a personal token's. Account → Access tokens lists them as connected
  apps; disconnecting deletes the grant and everything it issued.
- **Access tokens**, `sh_oat_…`, an hour long, stored in `api_tokens` with
  `kind = 'oauth'` and their `grant_id`, so `/mcp` checks them like any
  token. They don't count toward the 20 personal tokens or show in that list.
- **Refresh tokens**, `sh_ort_…`, 90 days unused, each good once: refreshing
  hands out a new pair. A code or refresh token used twice means it leaked,
  so the grant is deleted and the app has to sign in again.

Things to keep true:

- **Redirect URIs are the only thing about a client we trust.** Registration
  takes https anywhere, http only to `localhost`/`127.0.0.1`/`[::1]`, or an
  app's own scheme (`cursor://`), never `javascript:`, `data:` and the like.
  `authorize` matches them exactly, except a loopback one's port (RFC 8252).
  Until both the client and its redirect URI check out, errors are a page
  here, never a redirect.
- **Names are what the app says.** The consent page shows where it redirects
  beside the name, and warns when that's this computer.
- **The consent page can't be framed** (`security_headers` in
  `crates/backend/src/lib.rs`), and its
  form only takes posts from our own origin, signed in.
- **Sign-in comes back.** `authorize` keeps its URL in the `ant_oauth_return`
  cookie for someone signed out; the sign-in routes go there next
  (`oauth::take_return`, which only accepts `/oauth/authorize?…`).
- **Pruning** (with the daily event pruning): sign-ins over a day old,
  expired tokens, and clients nobody approved within a day. Approved
  clients stay, since apps keep their client_id.

Not yet: Client ID Metadata Documents, the newer way to register (the
client_id is a URL we'd fetch, which needs SSRF care). Clients that support
them fall back to registering while we don't advertise
`client_id_metadata_document_supported`.

## Testing it end to end

`tests/e2e/mcp.py` calls every tool over HTTP, as a client would, under
each kind of access: the board's MCP switch off and on, every built-in
role, custom roles with and without `mcp.read` and `mcp.write`, a board
that takes `mcp.write` away from collaborators, an unconfirmed email,
someone not on the board, read-only, board-limited and revoked tokens,
private spaces (their owner's and someone else's, of every kind), the
trash, page, deck, diagram and presentation files written from an older
version keeping what changed since, a LaTeX document's files by path,
moves, and putting back an old version. It makes its own users and boards
in the dev database and deletes them afterwards.

```sh
python3 tests/e2e/mcp.py http://localhost:8035
```

It also calls `/api/webmcp` with sessions of its own (`Browser`): the
origin and JSON checks, and the same refusals as tokens get.

Run it after changing a tool or who may use one, and add a case for what
you changed.

To see how an assistant actually uses the tools and skills, run Claude Code
headless against a local server, with `--keep` for a token. Copy the
plugin from the plugin repository (below) without its `.mcp.json`, and
give Claude a config pointing at the local server instead:

```sh
python3 tests/e2e/mcp.py http://localhost:8035 --keep   # prints a token
# mcp.json: {"mcpServers":{"sandhouse":{"type":"http","url":"http://localhost:8035/mcp",
#            "headers":{"Authorization":"Bearer <token>"}}}}
claude -p "Explain the Architecture diagram on my MCP e2e board" \
  --plugin-dir <plugin copy> --mcp-config mcp.json --strict-mcp-config \
  --allowedTools 'mcp__sandhouse__*' Skill
python3 tests/e2e/mcp.py http://localhost:8035 --cleanup
```

## Assistants and the plugin

Setup for each assistant (Claude, ChatGPT and Codex, Cursor, OpenCode) lives
in its own public repository,
[Rotomodo/sandhouse-mcp-server](https://github.com/Rotomodo/sandhouse-mcp-server):
one plugin with the server's address and skills that teach assistants to write
into spaces, with a manifest per assistant, plus plain config files. When a
tool's arguments, limits or behaviour change here, check its skills still say
the right thing.

Users read how to set each assistant up, and what assistants may do, in the
help centre: `/docs/connect-an-assistant` and `/docs/assistant-access`
(`crates/ui/src/pages/docs/`). Keep those in step with the repository's README.

What the server does for particular clients:

- **ChatGPT's directory** checks the domain by fetching
  `/.well-known/openai-apps-challenge`; set `OPENAI_APPS_CHALLENGE` to the
  token it gives (`backend::oauth::openai_challenge`). Its review also checks
  each tool's `readOnlyHint`, `destructiveHint` and `openWorldHint`.
- **Redirects** clients use, all allowed by the rules above: Claude
  `https://claude.ai/api/mcp/auth_callback`; ChatGPT
  `https://chatgpt.com/connector_platform_oauth_redirect` (because we send
  `iss`, RFC 9207); Cursor `http://localhost:8787/callback` and
  `https://www.cursor.com/agents/mcp/oauth/callback`; Codex, Claude Code and
  OpenCode a loopback port of their choosing.
