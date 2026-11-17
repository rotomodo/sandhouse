# Actions: one change, two ways in

Most changes in a board can be made two ways: from the app, through a
server function in `crates/api/src/`, and by an assistant, through an MCP
tool in `crates/backend/src/mcp/tools/` (a file per area). Both do the
work in one place, `crates/backend/src/actions/` (server only), so the
access check, validation, `db` calls and side effects (revisions, notices)
can't drift apart.

| What | Where |
|------|-------|
| Who's asking, and may they (`Actor`, `Need`, `Via`) | `crates/backend/src/actions/actor.rs` |
| `ActionError`, and how it becomes an HTTP status | `crates/backend/src/actions/mod.rs` |
| The actions, one module per kind of thing | `crates/backend/src/actions/{spaces,pages,work_items,space_docs,sync,diagrams,apps,meetings,images,latex,chats,webhooks}.rs` |

## Adding a change both the app and MCP make

Write one action and two thin adapters.

1. **The action**, `pub async fn` in `actions::<thing>`, taking
   `&Actor` and plain, typed arguments (ids, `&str`, the model's input
   type). In order:
   - `actor.require_verified()?` if the app wants a confirmed email for it
     (adding things, copies). Through MCP every change needs one, which the
     access check covers, so this is nothing there.
   - The access check: `actor.within(board, Holder::X(id), Need::Write(Permission::Y))`
     for anything in a space, `actor.board(board, need)` for the board
     itself. It's the app's `ensure_in` / `ensure_can`, and for MCP also
     the token, the board's MCP switch and the role's `mcp.read` /
     `mcp.write` ([MCP](mcp.md#who-may-do-what)).
   - Trim and validate with the model's own `clean` (an input type's
     `normalize`, then `validate`), `?` on it: a `models::Invalid` is a
     `BadRequest`.
   - The `db` calls, `?` on each; a row that should have been there is
     `.found(message)`.
   - Side effects both ways in want: notices (`notify_members`, written in
     the transaction that makes the thing, so a failed one doesn't answer
     an error for something that exists), logs.
2. **The server function** builds the actor and calls the action:

   ```rust
   Ok(actions::spaces::trash(&Actor::app(&state, &user), board, space).await?)
   ```

   `ActionError` becomes `HttpError`: `BadRequest` 400, `NotFound` 404,
   `Forbidden` 403, and a database error a logged, bare 500, as
   `or_internal` does.
3. **The MCP handler** parses its arguments (by username, slug, a partial
   edit), does what only assistants need, and calls the same action with
   `&ctx.actor`. `?` turns `ActionError` into a refusal the assistant reads
   (a database error stays internal). Shape the answer for assistants
   (JSON with ids and a `url`).

## Things to keep true

- **Each way in keeps its own words.** People in the app and assistants
  have always been told different things when something's missing; an
  action says both with `actor.say(app, mcp)`. Validation messages come
  from the models and are the same for both. `tests/e2e/mcp.py` checks some
  of MCP's.
- **Check first, then the adapter's own steps, then the action.** When an
  adapter has steps of its own that must come after the access check
  (reading the page it's about to append to, a clearer "that's a todo
  space" for an assistant, parsing pasted cards), it calls
  `actor.within(...)` itself first. The actor remembers the board's access
  and each space's `sight` it looked up, so the action's own check costs no
  more queries. Don't skip the action's check because the adapter did one.
- **What only one way in does stays in its adapter**: MCP's `append` mode,
  `@username` assignees and `YYYY-MM-DD` dates, the app's "Untitled
  diagram" for a blank title.
- **Every write goes through it, however small.** A rename or one card
  is still a change both ways make; a server function that writes the
  `db` itself drifts from the tool that doesn't (they once validated
  cards differently). Whether someone may is `Actor`'s answer too, even
  in a summary like MCP's `list_boards`, which reads every board at once
  (`db::boards::reached`) and asks `Actor::reach_from` of each.
- **One change, one transaction.** An action that writes more than once
  opens one (`actor.state.db.begin()`) and passes `&mut *tx` to each `db`
  function, which takes `impl PgExecutor` or `impl Acquire` for that (see
  `crates/backend/src/db/mod.rs`); a failure halfway then leaves nothing
  half made. `actions::space_docs::create` is the pattern.
- **Reads stay where they are.** They share only the access check and a
  `db` lookup; the app wants the wire type, an assistant a JSON shape made
  for it.
- **Test the action** like any server code: pure helpers with unit tests
  next to them (`actions::spaces`' `checked`), the queries it uses with
  [database tests](testing.md), and the action itself, from both ways in,
  in `tests/db/actions.rs`.
