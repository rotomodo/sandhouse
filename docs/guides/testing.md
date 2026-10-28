# Testing

Two kinds of tests, both run with `cargo test`. CI runs both on every push
and pull request, with the embedding model present, so its test runs
there too (see [CI and deploying](ci-and-deploy.md)).

| Kind | Where | Needs | Run |
|---|---|---|---|
| Unit | `#[cfg(test)] mod tests` at the bottom of the file they test | Nothing | `cargo test` |
| Database | `tests/db/` | A Postgres to make throwaway databases in | see below |
| MCP end to end | `tests/e2e/mcp.py` | A running server and the dev stack | see [MCP](mcp.md#testing-it-end-to-end) |
| iOS app end to end | `tests/e2e/ios/` | The dev stack, a booted simulator, Maestro | see [iOS and macOS apps](native-apps.md#usage-tests) |

## Unit tests

For anything that doesn't touch the database: validation in `src/models/`,
parsing, image handling, ranking. They sit next to the code, so private
helpers are testable too. Keep them free of I/O so plain `cargo test` works
anywhere, with no database and no network.

## Database tests

For queries in `src/server/db/`: what they return, what they filter out,
and who they let change what. sqlx's compile-time checks only prove a query
is valid SQL with the right types; these prove it does the right thing.

```sh
DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests
```

That's the dev stack's Postgres (`./start.sh` must be up). Plain `cargo test`
skips these: the `db` test target only builds with the `db-tests` feature.
Add `--test db` to run only them, and a test name to run one:
`... cargo test --features db-tests --test db likes`.

### How they work

Each `#[sqlx::test]` gets a database of its own, with every migration in
`migrations/` applied, created on the server `DATABASE_URL` points at and
dropped when the test passes. So tests start empty, run in parallel, and
never see the dev data or each other's rows. sqlx keeps its bookkeeping in a
`_sqlx_test` schema in the database you point it at; a failed test's
database is left behind for a look, and cleaned up on a later run.

### Layout

`tests/db/` is one test binary:

- `main.rs`: shared setup, like `user(&pool, "maya")` and
  `post(&pool, author, kind, title)`.
- One module per `src/server/db/` module (`users.rs`, `posts.rs`, …).
- `actions.rs`: the shared actions in `src/server/actions/` (see
  [Actions](actions.md)), for what they add on top of their queries: who
  may (an `Actor::app` or `Actor::mcp`, with a `Bearer` built by hand),
  and side effects like notices and revisions. Its `state(&pool)` is an
  `AppState` with nothing optional configured (no mail, Google or
  embedding model).

### The trash

What every kind with a trash does the same way (goes in once, still opens,
comes back, is deleted only from the trash, stays on its board, private
spaces' trash is their owner's) is tested once, in `tests/db/trash.rs`. A
kind's test module implements its `Kind` trait (make one, trash, restore,
delete, list) and calls `trash_contract!(Diagrams in a space)` (just
`trash_contract!(Spaces)` for spaces), which adds those tests as
`diagrams::trash::*`. Its own tests then cover only what's particular to
it, like what can't be changed while it's in the trash.

### Writing one

```rust
#[sqlx::test]
async fn only_the_author_can_change_a_post(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let id = post(&pool, maya.id, PostKind::Game, "Co-op puzzler").await;

    assert!(!db::posts::delete(&pool, id, jonah.id).await.unwrap());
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
