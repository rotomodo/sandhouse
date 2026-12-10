# Docs

Notes for working on SandHouse, for people and agents alike. The code's own
comments explain *why* a piece is the way it is; these docs cover what spans
many files, like the steps of a change.

## Layout

One folder per kind of doc, one file per topic. Add a folder only when a
second doc of a new kind shows up.

- `plans/`: designs not built yet.
  - [Spaces as documents](plans/document-store.md): spaces' content as
    Loro documents in Postgres, each a file the app, the apps and agents
    edit alike; what's decided, what's open, what's for later.
  - [Streaming documents' edits](plans/doc-stream.md): each server sends
    a document's edits to its connections that have it open, as they
    commit, instead of every client pulling the board; with diagrams,
    and how far `NOTIFY` and then Redis take it. Built on the
    `doc-stream` branch.
  - [Leaving Dioxus](plans/client-migration.md): SolidJS (web), SwiftUI
    (iOS, macOS) and GPUI (Windows, Linux) clients over the same server;
    `shared/` TOML generated into each client, a Rust core without I/O,
    an OpenAPI-described `/api/v2`, the order of the work and how to run
    it on few tokens.

- `guides/`: step-by-step checklists for recurring changes.
  - [The workspace](guides/workspace.md): the crates (`models`,
    `backend`, `api`, `ui` and the root `ant`), which one new code goes
    in, what may depend on what, how features are forwarded, and the
    commands that check all of it.
  - [Dev builds and the container's memory](guides/dev-builds.md): what
    makes `dx serve` run out of memory, how to tell (a misleading "Failed
    to write executable"), and the build settings that keep it down.
  - [Model changes](guides/model-changes.md): adding or changing a table,
    column, enum or wire type, end to end, and moving data SQL can't
    write (data migrations in Rust, `ant-worker migrate`).
  - [Testing](guides/testing.md): unit tests, and database tests against
    throwaway Postgres databases.
  - [Board spaces and roles](guides/spaces-and-roles.md): what a board
    holds (pages, todo boards, wikis, study, diagrams,
    LaTeX, meetings), private spaces, who may do what, and how to add a kind of
    space or gate something by role.
  - [Background jobs](guides/background-jobs.md): what runs in the
    background and where, the embedding queue (claiming, failures, what
    happens when it's down), and how the new space menu orders kinds from
    clusters of similar boards.
  - [Board settings](guides/board-settings.md): the settings page's tabs,
    how a board looks, who can find and join it, posts about it, deleting
    it.
  - [Guests](guides/guests.md): starting boards without an account,
    what a guest may and may not do, and how their boards move to the
    account they sign in to.
  - [MCP](guides/mcp.md): the MCP server for AI assistants and other
    tools, signing in with OAuth, access tokens, who may do what through
    it, the same tools for agents in the browser (WebMCP), adding a tool,
    and setting up each assistant.
  - [Editing together](guides/co-editing.md): pages, LaTeX files and work
    items' descriptions edited live (Loro), on one set of code
    (`models::collab`, `text_sync`, `SharedText`), in space documents on
    the device, what writes the text some other way, adding a new kind,
    and how the
    diagram and slide editors' whole saves merge on the server.
  - [Links between things](guides/links.md): how pages, work items,
    diagrams, decks and slides link to and embed each other (`item:`
    links, `/link`, `/embed`), who sees what a link points at, across
    boards too, and making a new kind of thing linkable.
  - [Webhooks](guides/webhooks.md): other apps posting in a board's
    channels through Discord- or Slack-shaped webhooks, the app users
    they post as, who may manage them, and threading by key.
  - [Actions](guides/actions.md): a change both the app and MCP make,
    written once (`backend::actions`) with a thin server function and MCP
    tool over it.
  - [The gateway](guides/gateway.md): how pages hear that what they show
    changed (topics, the triggers that announce changes, the bus between
    servers, who may hear what), and how to make something live.
  - [Uploaded files, and R2](guides/file-storage.md): where the bytes
    of avatars, pictures, files sent in messages and LaTeX uploads go (R2,
    or Postgres without it), the keys under each board, serving them only
    to who may see them, moving to R2 and clearing out, attaching files to
    messages, and setting up the bucket.
  - [Board history](guides/board-history.md): snapshots of a board's
    spaces in R2, what's in them and how they survive schema changes,
    taking and pruning them, and restoring one (and undoing that).
  - [Voice channels](guides/voice.md): how calls go through LiveKit, who
    the app lets in and takes out, one device at a time, setting it up,
    and trying it locally.
  - [Find people](guides/matching.md): onboarding's "How will you use
    SandHouse?", the Find people profile, and who Discover's **Find
    people** lists.
  - [Admins and moderation](guides/admin.md): making someone an admin,
    the admin pages (reports, suspending accounts, the accounts list and
    its filters), what blocking covers, and the content filter.
  - [CI and deploying](guides/ci-and-deploy.md): what CI checks, the
    production image it pushes to GHCR, running that image, and releasing
    a data migration.
  - [Search engines](guides/search-engines.md): page titles,
    descriptions and canonical addresses, 404s, robots.txt and the
    sitemap, and what a new public page needs.
  - [Feature pages](guides/feature-pages.md): `/features`, a page per
    feature for people searching for a tool like it: where the text
    lives, the structured data, what links in, and how to change one.
  - [The blog](guides/blog.md): guides written to be found and quoted
    by search and answer engines, kept on the server so the apps don't
    carry them, and how to add and write a post.
  - [Sign-up sources](guides/signup-sources.md): which link brought
    someone, from a `?src=` tag kept until they make an account, how to
    tag links, and the queries for sign-ups by source.
  - [Native apps](guides/native-apps.md): building and running the
    iOS, macOS, Windows and Linux apps, which server they talk to, how sign-in, forms and
    images work without a browser, and what's left before the App Store.
  - [Notifications](guides/notifications.md): what the apps tell
    people outside the window (messages, inbox notices, friend
    requests), pushes to iOS through APNs and setting that up, and the
    desktop apps' system notifications.
  - [App Store checklist](guides/app-store.md): everything Apple's review
    and App Store Connect require of the iOS and Mac apps, and where we
    stand on each.
  - [PDF export](guides/pdf.md): how "Export to PDF" works, the PDF
    service (`crates/pdf`) and its container, what's safe about the
    Markdown and pictures it's given, and keeping it in step with how
    pages render on screen.
  - [LaTeX spaces](guides/latex.md): documents of LaTeX files written
    together and compiled to PDF: the tables, the editor and PDF viewer
    (CodeMirror and pdf.js bundles), the library of references (DOI,
    arXiv, search), and the LaTeX service (`crates/latex`) that compiles
    with Tectonic in a sandbox.
  - [UI building blocks](guides/ui-building-blocks.md): calling the
    server from a button or form, asking first, loading and empty states,
    popover dialogs, keeping a page up to date (the gateway's topics): the
    shared pieces in `crates/ui/src/components/` and `crates/ui/src/`.
  - [Themes, text size and screen sizes](guides/themes.md): the color
    tokens and where themes are declared (Rust), adding a theme, the
    other tokens (corners, text sizes, shadows, layers, materials), the
    glass look, rem for text, and the breakpoints.

When you add a doc, link it here.

## Help for users

These docs are for people working on SandHouse. Help for people *using*
it, the help centre at `/docs`, is one Markdown file per article in
`crates/ui/src/pages/docs/`, listed in that folder's `mod.rs`. When a change
renames something users click, adds a setting, or changes what a role can
do, fix the article it makes wrong in the same change.
