# Agent guidelines

## Containers and Testing
- Don't test at every turn. `cargo build`, `cargo lint`, and the database tests
  are computationally expensive and bloat the cargo cache. After the user is
  satisfied with your changes or is ready to merge and push, that is a good time to
  test and fix bugs.
- Don't build, rebuild or restart the Docker containers after making changes
  (`./build.sh`, `./start.sh`, `docker compose build` / `up`). The maintainer
  handles container builds: they're slow, and repeated rebuilds eat disk space.
  That includes the dev app's hot rebuild: don't touch or edit files just to
  make `dx` rebuild, and don't wait on or watch its logs. Only rebuild when
  the maintainer explicitly asks you to, for testing; otherwise say what
  needs rebuilding and stop.
- Verify changes on the host instead: `cargo build`, `cargo lint` (clippy,
  server build, every crate), `cargo test --workspace`, and for the wasm
  half `cargo lint-web` (aliases in `.cargo/config.toml`), and for the
  native apps
  `cargo clippy -p ant -p ant-ui -p ant-api -p ant-models --no-default-features --features desktop`
  (see `docs/guides/native-apps.md`), and after touching `backend`'s
  errors or dependencies `cargo clippy -p ant-worker -- -D warnings`
  (`backend` without Dioxus; see `docs/guides/workspace.md`). A bare
  `cargo test` / `cargo clippy` at the root only covers the `ant` package.
- CI fails on any warning: pass the lints `-- -D warnings`, as it does. It
  also runs `cargo audit`. It never builds or lints the native apps
  (`release-apps.yml` does, starting with the desktop clippy), so run the
  desktop clippy above for anything in `crates/ui/src/native/` or behind
  `#[cfg(target_os)]`, and run `release-apps.yml` by hand before tagging
  `app-v*`.
  With no database reachable, sqlx checks queries against the committed
  `.sqlx/`; after adding or changing a query, regenerate it on the host with
  the stack up with `./sqlx-prepare.sh` (step 5 of
  `docs/guides/model-changes.md`), never against the dev database (its data
  changes what sqlx infers) nor with `cargo sqlx prepare` in the container,
  which fails.
- Database tests (`tests/db/`) run against the dev stack's Postgres, each in
  a throwaway database:
  `DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests --test db`.
  Add one when adding or changing a query (see `docs/guides/testing.md`).

## Code layout

- A Cargo workspace. The root package `ant` is what `dx` builds (run `dx`
  from the root): `server` feature -> axum binary, `web` -> wasm,
  `mobile` / `desktop` -> the iOS / desktop (macOS, Windows, Linux) apps
  (`crates/ui/src/native/`).
  Its `src/` is only `main.rs` and `site/` (the `/` redirect, robots.txt,
  sitemap.xml: server routes that need the UI's router).
- `crates/models` (`models`): wire types, server + wasm; must stay
  wasm-safe (sqlx only behind its `server` feature).
  `crates/backend` (`backend`): server-only code (db, auth, actions, mcp,
  routes, ...). `crates/api` (`api`): server functions; `server` feature
  pulls in `backend`. `crates/ui` (`ui`): router, pages, components, and
  `crates/ui/assets/` (`asset!` paths must be inside the crate using them).
  `crates/markdown` (`markdown`): Markdown to HTML, no Dioxus.
  `crates/editor-core` (`ant-editor-core`): the Markdown editor's Rust as
  wasm, called directly by its JS; rebuild with its `build.sh` after
  changing it or what it uses in `markdown`.
  `crates/worker` (`ant-worker`): a binary running only the background
  jobs (`backend::jobs`). `crates/pdf` (`ant-pdf`): the PDF service, a
  binary of its own (Typst) that the app calls to export pages; see
  `docs/guides/pdf.md`. `crates/latex` (`ant-latex`): the LaTeX service,
  a binary of its own that compiles LaTeX documents with Tectonic in a
  sandbox; see `docs/guides/latex.md`.
- `ui` never depends on `backend`; `backend` and `api` never depend on
  `ui` (what they need from it, like `board_place`, `main.rs` passes in
  through `AppState`). Server-only code lives in `backend` or behind a
  crate's own `server` feature. See `docs/guides/workspace.md`.
- `migrations/`, `.sqlx/` and `tests/db/` stay at the root.
- Dev example data lives in `build/dev/seed/`, not in `migrations/`
  (which also run in prod): rows in `seed.sql`, documents (pages, decks,
  diagrams, work items' bodies, ...) as files in `files/`, and rows that
  point into them in `after.sql` (`backend::seed`). The dev worker re-runs
  it on every start, so keep it idempotent: fixed ids,
  `ON CONFLICT DO NOTHING`. Update it when a migration changes a table it
  fills, or a kind of document changes its file.
- When a change needs a rebuild or restart to take effect (Dockerfile, compose
  file, entrypoint, env files), say so and leave it to the maintainer.

## Code habits

- Write Rust code the right way, not the easy way. Avoid antipatterns. Consult
  the Rust skills in this repo if you are uncertain.
- Formatting: `rustfmt.toml` is the house style, but not every file is in
  it yet. Format only the files you changed (`rustfmt <file>`); never
  `cargo fmt` the workspace, which reflows other sessions' uncommitted work.
- A change both the app and MCP make goes through `backend::actions`,
  however small (a rename, one card). Whether someone may is `Actor`'s
  answer, never worked out again beside it (`docs/guides/actions.md`).
- One change that writes more than once is one transaction: a single `db`
  function that makes every write, or `db` functions that take the
  transaction. Never a chain of separate writes in an action or tool.
- Server functions check, validate, and make one `db` or `actions` call.
  Anything more goes in `backend`, where tests can reach it.
- Before writing a component, validator or wire type, look for the same
  thing in a sibling kind (diagrams, slides and LaTeX each grew their own
  title field, trash banner and save loop). Once two places need it, lift
  it into `components/` or `models`. Don't give a local component the name
  of a shared one.
- UI: use the blocks in `docs/guides/ui-building-blocks.md`
  (`use_mutation`, `ConfirmAction`, `TrashedBanner`, `Loading`,
  `ErrorLine`, ...) rather than hand-rolled busy and error signals. No
  `alert` / `confirm` / `prompt`: the apps' webviews may not show them. JS
  given a value gets it through `send` / `dioxus.recv()`, not pasted into
  the script with `format!`.
- Input checks live in `models`, beside the type (`validate`); server
  functions and tools don't trim or compare limits themselves.
- Renaming a module or crate: grep comments, docs and migrations for the
  old path too.
- Server code logs with `tracing`; `println!` only where stdout is the
  output (the LaTeX service's protocol, CLIs). Every `unsafe` block gets a
  `// SAFETY:` comment saying why it holds.
- Commits: one concern each, with a message that says what changed.
  `[no ci]` only for prose (docs, the blog), never for code or
  `Cargo.toml` / `Cargo.lock`.
- Helper text: when you are writing helper subtext for the ui, keep messages as 
  concise as possible. Refrain from mentioning things that the user can easily
  figure out on their own with usage.

## Docs

- `docs/` holds what spans many files; code comments hold the rest. It's one
  folder per kind of doc, one Markdown file per topic, indexed by
  `docs/README.md`:
  - `docs/guides/`: checklists for recurring changes.
    `model-changes.md` covers migrations, wire types, queries, `.sqlx/` and
    the seed.
    `testing.md` covers unit and database tests.
    `workspace.md` covers which crate code goes in, and feature wiring.
- Read the relevant guide before that kind of change. If a change makes a
  guide wrong, or teaches something the next person would trip on, update it
  in the same change. New docs go in an existing folder when one fits, and
  get a line in `docs/README.md`.
