# Docs

Notes for working on SandHouse, for people and agents alike. The code's own
comments explain *why* a piece is the way it is; these docs cover what spans
many files, like the steps of a change.

## Layout

One folder per kind of doc, one file per topic. Add a folder only when a
second doc of a new kind shows up.

- `guides/`: step-by-step checklists for recurring changes.
  - [Model changes](guides/model-changes.md): adding or changing a table,
    column, enum or wire type, end to end.
  - [Testing](guides/testing.md): unit tests, and database tests against
    throwaway Postgres databases.
  - [Board spaces and roles](guides/spaces-and-roles.md): what a board
    holds (pages, todo boards, wikis, study, diagrams, custom apps,
    meetings), who may do what, and how to add a kind of space or gate
    something by role.
  - [Board settings](guides/board-settings.md): the settings page's tabs,
    how a board looks, who can find and join it, posts about it, deleting
    it.
  - [MCP](guides/mcp.md): the MCP server for AI assistants and other
    tools, signing in with OAuth, access tokens, who may do what through
    it, adding a tool, and setting up each assistant.
  - [Voice channels](guides/voice.md): how calls go browser to browser,
    what the server passes between them, relays, and trying it locally.
  - [Admins and moderation](guides/admin.md): making someone an admin,
    reviewing reports, suspending accounts, and what blocking covers.
  - [CI and deploying](guides/ci-and-deploy.md): what CI checks, the
    production image it pushes to GHCR, and running that image.

When you add a doc, link it here.
