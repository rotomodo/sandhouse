# Testing

Four kinds of tests. Unit and database tests run with `cargo test`, and CI
runs both on every push to `main` (and when started by hand), from one
build (`cargo test --workspace --features db-tests`), with the embedding
model present, so its test runs there too (see
[CI and deploying](ci-and-deploy.md)). The end-to-end ones are run by
hand.

| Kind | Where | Needs | Run |
|---|---|---|---|
| Unit | `#[cfg(test)] mod tests` at the bottom of the file they test | Nothing | `cargo test --workspace` |
| Database | `tests/db/` | A Postgres to make throwaway databases in | see below |
| MCP end to end | `tests/e2e/mcp.py` | A running server and the dev stack | see [MCP](mcp.md#testing-it-end-to-end) |
| iOS app end to end | `tests/e2e/ios/` | The dev stack, a booted simulator, Maestro | see [Native apps](native-apps.md#usage-tests) |

## Unit tests

For anything that doesn't touch the database: validation in
`crates/models/src/`, parsing, image handling, ranking. They sit next to the
code, so private helpers are testable too. Keep them free of I/O so
`cargo test --workspace` works anywhere, with no database and no network.

Keep the `--workspace`: the repo root is a package of its own (`ant`, the
app), so a bare `cargo test` there only tests that one and skips the tests
in `crates/`. `cargo test -p ant-models` (or `ant-backend`, `ant-api`,
`ant-ui`) tests one crate.

## Database tests

For queries in `crates/backend/src/db/`: what they return, what they filter
out, and who they let change what. sqlx's compile-time checks only prove a query
is valid SQL with the right types; these prove it does the right thing.

```sh
DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests --test db
```

That's the dev stack's Postgres (`./start.sh` must be up). They're tests of
the root `ant` package, importing `backend::…` and `models::…`, so they run
from the repo root. Plain `cargo test` skips them: the `db` test target only
builds with the `db-tests` feature. Add a test name to run one:
`... cargo test --features db-tests --test db likes`.

### How they work

Each `#[sqlx::test]` gets a database of its own, with every migration in
`migrations/` applied, created on the server `DATABASE_URL` points at and
dropped when the test passes. So tests start empty, run in parallel, and
never see the dev data or each other's rows. sqlx keeps its bookkeeping in a
`_sqlx_test` schema in the database you point it at; a failed test's
database is left behind for a look, and cleaned up on a later run.

Only the SQL migrations run there, not the data migrations in Rust
(`backend::migrate`). That's fine: a data migration is pending only while
its old tables hold something it hasn't moved, which a new database
doesn't. A test of one fills its old tables, then runs it with
`migrate::run`.

### Layout

`tests/db/` is one test binary:

- `main.rs`: shared setup, like `user(&pool, "maya")` and
  `post(&pool, author, kind, title)`.
- One module per `crates/backend/src/db/` module (`users.rs`, `posts.rs`,
  …).
- `actions.rs`: the shared actions in `crates/backend/src/actions/` (see
  [Actions](actions.md)), for what they add on top of their queries: who
  may (an `Actor::app` or `Actor::mcp`, with a `Bearer` built by hand),
  and side effects like notices and revisions. Its `state(&pool)` is an
  `AppState` with nothing optional configured (no mail, Google or
  embedding model), and a board-place check that takes any path as is
  (the real one is the UI router's; see [Workspace](workspace.md)).

### The trash

What every kind with a trash does the same way (goes in once, still opens,
comes back, is deleted only from the trash, stays on its board, private
spaces' trash is their owner's) is tested once, in `tests/db/trash.rs`. A
kind's test module implements its `Kind` trait (make one, trash, restore,
delete, list) and calls `trash_contract!(Diagrams in a space)` (just
`trash_contract!(Spaces)` for spaces), which adds those tests as
`diagrams::trash::*`. Its own tests then cover only what's particular to
it, like what can't be changed while it's in the trash.

### Round trips

Every statement is a round trip to the database, which in production is
across a network: a read that queries once per document (or per embed,
per row) gets slower with every one. `statements(future)` (in
`tests/db/main.rs`) gives what the future returned and how many statements
it sent. Test a read path at a small size and a large one and assert the
counts are equal, as `sync::a_pull_is_a_few_queries_however_many_documents_it_brings`
and `items::embeds_are_a_few_queries_however_many` do. sqlx's own type
lookups (a connection's first use of a type, in `pg_catalog`) aren't
counted: they're once a connection, and which connection a test gets
depends on what else is running.
Several documents' contents in one statement: `db::space_docs::states`
and `values_of`.

### Writing one

```rust
#[sqlx::test]
async fn only_the_author_can_change_a_post(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = post(&pool, maya.id, PostKind::Game, "Co-op puzzler").await;

    assert!(!db::posts::set_status(&pool, id, jonah.id, PostStatus::Closed).await.unwrap());
}
```

- Set up through the real `db::` functions, so tests exercise the code
  paths the app uses. For a state the app can't reach on its own, use
  runtime `sqlx::query(...)`, not the `query!` macros: those would need
  their own `.sqlx/` entries.
- Name tests after the behavior (`closed_posts_leave_the_feed_but_stay_on_the_profile`),
  so a failure reads as what broke.
- Worth a test: permission checks (writes matching on the author),
  filters (open vs closed, kinds, search), constraints the database
  enforces as a backstop to `validate`, and anything that once broke.
