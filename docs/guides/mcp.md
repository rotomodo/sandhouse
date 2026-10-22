# MCP

How AI assistants and other tools work in boards over the Model Context
Protocol: the endpoint, tokens, who may do what, the tools, and adding
one. Board permissions are in
[Board spaces and roles](spaces-and-roles.md#roles-and-permissions).

## The pieces

| What | Where |
|------|-------|
| Endpoint, JSON-RPC, auth, origin check | `src/server/mcp/mod.rs` |
| The tools: schemas, access checks, handlers | `src/server/mcp/tools.rs` |
| Tokens (hash, list, revoke, authenticate) | `src/server/db/api_tokens.rs`, `src/models/token.rs`, `src/api/tokens.rs` |
| Making tokens | Account → Access tokens (`ui/pages/account/tokens.rs`, `/account/tokens`) |
| The board's switch and who can use it | Board settings → MCP (`ui/pages/board/settings/mcp.rs`) |
| Tables | `boards.mcp_enabled`, `api_tokens` (`migrations/20261025000005_mcp.sql`) |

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

Connecting Claude Code:

```sh
claude mcp add --transport http sandhouse "$PUBLIC_URL/mcp" --header "Authorization: Bearer $TOKEN"
```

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
`401` with a `WWW-Authenticate: Bearer` challenge. `last_used_at` is
written at most once a minute. Twenty live tokens per person.

## Who may do what

A call goes through only if all of these allow it (`Ctx::board` in
`tools.rs`):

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
work items), `list_pages`, `read_page`, `list_work_items`,
`get_work_item`, `list_decks`, `get_deck`, `list_meetings`.

Write: `create_space`, `create_page`, `update_page` (replace or append;
each save is a revision), `trash_page`, `create_work_item` (notifies the
board, like the app), `update_work_item` (assign by username),
`trash_work_item`, `create_deck` (with cards), `add_cards`,
`update_card`, `delete_card`.

Not yet: meetings (scheduling, RSVPs), restoring from the trash, moving
pages, channels and chat, and anything in a board's settings. Settings stay
in the app on purpose.

## Adding a tool

1. A `Tool` in `TOOLS`: a snake_case name, a title, a description written
   for the model (what it does, what ids it takes and where they come
   from), `writes`, `destructive`, and its JSON Schema (`object(...)`,
   with every required field among the properties; a unit test checks).
2. An arm in `run`, and a handler that starts with
   `ctx.board(board, Need::Read)` or `Need::Write(<the app's permission>)`,
   then does what the app's server function does, with the same
   validation and the same `db` calls. Refuse with `refused(...)`, worded
   for the assistant to fix or pass on.
3. New queries get a database test (`tests/db/`); see
   [Testing](testing.md).
4. The list above, and `TokenAccess::description` if what a token can do
   reads differently.

## OAuth (later)

Clients like Claude.ai's connectors prefer OAuth to pasted tokens. The
table is ready for it: `api_tokens.kind` is `personal` or `oauth`, with
`client_id` for the client an OAuth token was issued to, so OAuth tokens
would authenticate through the same `db::api_tokens::authenticate` and
checks. What's missing, none of it advertised yet:

- `/.well-known/oauth-protected-resource` (RFC 9728) pointing at the
  authorization server, and `resource_metadata` in the `401` challenge;
- `/.well-known/oauth-authorization-server` (RFC 8414), dynamic client
  registration (RFC 7591) or a fixed client list, an authorization
  endpoint with a consent page (which boards, read or write) and PKCE, and
  a token endpoint issuing short-lived `oauth` tokens with refresh tokens;
- a list of connected apps on the account page beside the tokens, to
  revoke them.
