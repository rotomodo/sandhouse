# Agent guidelines

## Containers

- Don't build, rebuild or restart the Docker containers after making changes
  (`./build.sh`, `./start.sh`, `docker compose build` / `up`). The maintainer
  handles container builds: they're slow, and repeated rebuilds eat disk space.
- Verify changes on the host instead: `cargo build`, `cargo lint` (clippy,
  server build, every crate), `cargo test --workspace`, and for the wasm
  half `cargo lint-web` (aliases in `.cargo/config.toml`), and for the
  iOS/macOS apps
  `cargo clippy -p ant -p ant-ui -p ant-api -p ant-models --no-default-features --features desktop`
  (see `docs/guides/native-apps.md`). A bare `cargo test` / `cargo clippy`
  at the root only covers the `ant` package.
  With no database reachable, sqlx checks queries against the committed
  `.sqlx/`; after adding or changing a query, regenerate it on the host with
  the stack up (see step 5 of `docs/guides/model-changes.md`; not
  `cargo sqlx prepare` in the container, which fails).
- Database tests (`tests/db/`) run against the dev stack's Postgres, each in
  a throwaway database:
  `DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests --test db`.
  Add one when adding or changing a query (see `docs/guides/testing.md`).

## Code layout

- A Cargo workspace. The root package `ant` is what `dx` builds (run `dx`
  from the root): `server` feature -> axum binary, `web` -> wasm,
  `mobile` / `desktop` -> the iOS / macOS apps (`crates/ui/src/native/`).
  Its `src/` is only `main.rs` and `site/` (the `/` redirect, robots.txt,
  sitemap.xml: server routes that need the UI's router).
- `crates/models` (`models`): wire types, server + wasm; must stay
  wasm-safe (sqlx only behind its `server` feature).
  `crates/backend` (`backend`): server-only code (db, auth, actions, mcp,
  routes, ...). `crates/api` (`api`): server functions; `server` feature
  pulls in `backend`. `crates/ui` (`ui`): router, pages, components, and
  `crates/ui/assets/` (`asset!` paths must be inside the crate using them).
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
- Dev example data lives in `build/dev/seed.sql`, not in `migrations/`
  (which also run in prod). It's re-run on every dev start, so keep it
  idempotent: fixed ids, `ON CONFLICT DO NOTHING`. Update it when a
  migration changes a table it fills.
- When a change needs a rebuild or restart to take effect (Dockerfile, compose
  file, entrypoint, env files), say so and leave it to the maintainer.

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
