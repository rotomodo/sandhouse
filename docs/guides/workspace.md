# The workspace: which crate code goes in

The app is a Cargo workspace. The repo root is the `ant` package, the one
`dx` builds, and four library crates under `crates/` hold nearly all the
code, with three more binaries beside them: `worker`, `pdf` and `latex`.
They're split so the browser build can't pull in server code by accident,
and so a change to a page doesn't recompile the database layer.

## The crates

| Crate | Package | Path | What it holds | Builds for |
|---|---|---|---|---|
| `models` | `ant-models` | `crates/models/` | Wire types: what the server and the browser send each other, and their `validate` methods. | Server and wasm |
| `backend` | `ant-backend` | `crates/backend/` | Everything only the server runs: `db`, `auth`, `actions`, `mcp`, `oauth`, `embed`, `mail`, `voice`, `jobs`, axum `routes`, `AppState`. | Server only |
| `api` | `ant-api` | `crates/api/` | Server functions. On the server they run (calling into `backend`); in the browser they become fetches. | Server and wasm |
| `markdown` | `ant-markdown` | `crates/markdown/` | Markdown to HTML (made safe), equations as MathML (`mathml` feature), tables' Markdown (`table`). No Dioxus: `ui` draws it, and the editor calls it as wasm. | Server and wasm |
| `editor-core` | `ant-editor-core` | `crates/editor-core/` | The Markdown editor's Rust as wasm (wasm-bindgen), which the editor's JS calls directly: its pictures, links to other things and table changes. Built by its `build.sh` into `crates/ui/assets/markdown/core/`, committed. | wasm (in the editor's page) |
| `ui` | `ant-ui` | `crates/ui/` | The router, pages and components, the help articles, and `assets/`. | Server, wasm and the native apps |
| `worker` | `ant-worker` | `crates/worker/` | A binary that runs only the background jobs (`backend::jobs`), so production can keep them off the instances answering requests. | Server only |
| `pdf` | `ant-pdf` | `crates/pdf/` | The PDF service: turns a page into a PDF with Typst, for "Export to PDF". Its own binary and container, so Typst stays out of the app; depends only on `models`. See [PDF export](pdf.md). | Server only |
| `latex` | `ant-latex` | `crates/latex/` | The LaTeX service: compiles a LaTeX space's documents to PDF with Tectonic, each compile in a sandbox. Its own binary and container (it runs what people write, and carries a 2.8 GB TeX bundle); runs Tectonic's prebuilt binary, so no C libraries in the workspace; depends only on `models`. See [LaTeX compiling](latex.md). | Server only (Linux at runtime) |
| `ant` | `ant` | the root | `src/main.rs`, and `src/site/`: the `/` redirect, `robots.txt` and `sitemap.xml`. | Everything |

Code imports them by the short name (`models::board::Board`,
`backend::db`); cargo commands take the package name (`-p ant-models`).

## Where new code goes

- **A type both sides see**: `models`. It compiles to wasm, so no sqlx,
  tokio or axum in it; sqlx derives go behind its `server` feature
  (`#[cfg_attr(feature = "server", …)]`).
- **A query, or anything that touches the database, mail, sessions or
  files**: `backend`. A change both the app and MCP make goes in
  `backend::actions` ([Actions](actions.md)).
- **Something the UI calls**: a server function in `api`, kept thin: check
  who's asking, validate, call `backend`.
- **A page or component**: `ui`. Images, fonts and CSS go in
  `crates/ui/assets/`: `asset!` paths are relative to the crate that uses
  them, so an asset outside `crates/ui/` can't be named from there.
- **A plain axum route** (not a server function): `backend::routes`, unless
  it needs the UI's router to know what's a page, as the `/` redirect and
  the sitemap do. Those go in `src/site/`, the only place that sees both.

## What may depend on what

- `models` depends on none of ours.
- `backend` depends on `models` only. Of Dioxus it only uses what server
  functions answer in (`HttpError`, `FileStream`), all of it in
  `backend::server_fns` behind its `dioxus` feature ([below](#features)).
- `api` depends on `models`, and on `backend` only with its `server`
  feature.
- `ui` depends on `models` and `api`, **never** on `backend`. That's what
  keeps sqlx and axum out of the wasm build: a `ui` module can't reach for
  `backend::db` and quietly pull the server into the browser.
- `backend` and `api` **never** depend on `ui`. The server code would
  otherwise rebuild on every change to a page, and `ui` already depends on
  `api`, so it would be a cycle.
- `ant`, the root, depends on all four (`backend` only with `server`).

Server-only code lives in `backend`, or in `api`/`ui` behind that crate's
own `server` feature.

### When the server needs the router

Some server code has to know whether a path is a page in a board: saving
where someone is in a board (`api::boards`), and sending them back there
from `/` (`src/site/home.rs`). Only the UI's router can say, and `api` and
`backend` can't see it. So `src/main.rs`, which sees everything, puts the
router's check (`ui::board_place`) into `AppState::site` (a
`backend::state::Site`) when it builds it, and the server code calls it
from there. The same goes for anything else the
server needs from `ui`: the root passes it in; `backend` doesn't import it.

## Features

The root `ant` package keeps the features `dx` and the docs use: `web`,
`server`, `mobile`, `desktop` (`native` is what both apps share) and
`db-tests`. Each forwards to the crates that need it: `web` turns on
`ui/web`; `server` turns on `ui/server` and `api/server` and pulls in
`backend`; `mobile`, `desktop` and `native` turn on the same in `ui`. The
crates pass them down again: `ui/server` turns on `api/server`, which pulls
in `backend`, which always builds `models` with its `server` feature.
`ui/native` also turns on `api/native` and `models/native`, which leave
out what only the web app has: the admin page's server functions and
types (`api::admin`, `models::admin`), as `#[cfg(not(feature = "native"))]`
leaves the page itself and its stylesheet out of `ui`.

`backend` is only ever built for the server, and has one feature,
`dioxus`, which `api/server` turns on. It compiles `backend::server_fns`:
the error helpers server functions use (`OrInternal`, `Found`,
`bad_request`, `From<ActionError> for HttpError` and the like), the
`require_verified` checks on `CurrentUser` and `BoardUser`, and reading
uploads (`images::accept`, `read_upload`). `error` and `images` re-export
theirs, so server functions name them from there. The rest of `backend`
answers in its own error types and never names Dioxus, so the worker
builds without it. Something new that answers a server function in
Dioxus's types goes in `server_fns` too. Without Dioxus, `backend` also has
to name the dependency features it uses itself (axum's `multipart`,
reqwest's `json`): Dioxus used to turn them on for it.

`backend`'s `dioxus` also turns on `models`' own `dioxus` feature, for one
impl: `From<Invalid> for HttpError`, so a server function answers a failed
check (`validate` and friends answer in `models::Invalid`) as a 400 with
`?`. It can't live in `backend` or `api`, which own neither type. Actions
take it with `?` too (`From<Invalid> for ActionError`).

Dependency versions, and the features every crate gets, are set once in
the root `Cargo.toml`'s `[workspace.dependencies]`; a crate names what it
uses with `dep.workspace = true`, adding `optional = true` or features of
its own.

A `#[cfg(feature = "server")]` checks the feature of the crate it's in, not
the root's. So when a crate grows a feature-gated part, its feature has to
be forwarded from the root, or that code silently isn't built.

`dx` picks what to build from the root package's features: it looks for
the one that turns on `dioxus/web`, `dioxus/server`, `dioxus/mobile` or
`dioxus/desktop`. So those stay on the root's features, alongside the
forwarding to `ui`. Run `dx serve` and `dx bundle` from the repo root.

It also builds a server alongside the client when the root's `dioxus`
dependency has the `fullstack` feature, or an enabled root feature turns on
`dioxus/fullstack`. So `fullstack` isn't in `[workspace.dependencies]`:
`ui`, `api` and `backend` turn it on for themselves, and of the root's
features only `web` names it. That way web builds get their server and the
native apps (`mobile`, `desktop`) don't.

## Checking it on the host

```sh
cargo lint          # clippy, server build, every crate, tests included
cargo lint-web      # clippy, browser build (ant, ui, api, models; wasm32)
cargo test --workspace
DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests --test db
cargo clippy -p ant-worker -- -D warnings   # backend without Dioxus
```

The last matters after touching `backend`'s errors or dependencies:
`cargo lint` builds every crate together, so `backend` gets Dioxus there
through `api` and a stray use of it outside `server_fns` still passes. CI's
`binaries` job builds the worker on its own, so it would fail there.

`cargo lint` and `cargo lint-web` are aliases in `.cargo/config.toml`. A
bare `cargo test` or `cargo clippy` at the root only covers the `ant`
package, so keep `--workspace` (or the aliases). The native apps' check is
in [Native apps](native-apps.md).

`migrations/`, `.sqlx/` and `tests/db/` stay at the repo root. The
migrations are embedded by `backend` (`sqlx::migrate!("../../migrations")`,
with `crates/backend/build.rs` rebuilding it when one is added); the query
macros look for `.sqlx/` in the crate's directory, then the workspace root.
