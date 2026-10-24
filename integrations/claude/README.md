# SandHouse for Claude

A Claude Code plugin marketplace with one plugin, `sandhouse`. It connects
Claude to the SandHouse MCP server (`/mcp`, see `docs/guides/mcp.md`) and adds
skills for writing content into board spaces:

| Skill | What it does |
|---|---|
| `sandhouse` | Loaded automatically when you talk about your boards: how to find spaces, write Markdown that renders well, and stay within what you asked. |
| `/sandhouse:draft-page` | Writes a page into a pages space. |
| `/sandhouse:write-wiki` | Plans and writes a set of linked wiki pages. |
| `/sandhouse:study-deck` | Makes a flash card deck in a study space. |
| `/sandhouse:plan-work` | Breaks a goal into work items, after you agree to the list. |

This folder is laid out as the root of its own repository, so it can be
published as-is (the marketplace file must sit at the repository root).

## Install

```sh
claude plugin marketplace add <owner>/<repo>   # or a local path to this folder
claude plugin install sandhouse@sandhouse
```

Then in Claude Code run `/mcp`, pick `plugin:sandhouse:sandhouse`, and sign in.
Your browser opens SandHouse, where you choose read or write and which boards.

The server defaults to `https://sandhouse.app/mcp`. To point it elsewhere (a
dev server, say), set `SANDHOUSE_MCP_URL` before starting Claude Code:

```sh
SANDHOUSE_MCP_URL=http://localhost:8035/mcp claude
```

Boards only answer once someone who manages them turns MCP on in Board
settings → MCP.

## Other assistants

The skills are Claude Code's, but the server works with any MCP client that
supports OAuth: in Claude (web and desktop), add a custom connector with the
server's URL; in other assistants, add it as a remote MCP server.
