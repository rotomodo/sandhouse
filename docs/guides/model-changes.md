# Model changes

What to touch, in order, when adding or changing a table, a column, an enum
or a type the browser sees.

## Where things live

| Layer | Path | Notes |
|---|---|---|
| Schema | `migrations/` | Plain SQL, applied in filename order. Run in prod too. |
| Wire types | `src/models/` | Compiled into the server **and** the wasm bundle. |
| Queries | `src/server/db/` | Server only. sqlx macros, checked against the schema at compile time. |
| Query cache | `.sqlx/` | What those checks use when no database is reachable. Committed. |
| Server functions | `src/api/` | What the UI calls. Validate input here, again. |
| UI | `src/ui/` | Pages and components. |
| Dev data | `build/dev/seed.sql` | Dev only. Idempotent: fixed ids, `ON CONFLICT DO NOTHING`. |

## Checklist

1. **Write a migration.** Add a new file,
   `migrations/<YYYYMMDD><NNNNNN>_<what>.sql`, dated after the last one,
   e.g. `20261011000001_user_profiles.sql`. Never edit a migration that has
   already run anywhere; add another one that alters it. Start the file with a
   comment saying what it's for, like the others.
2. **Apply it to the dev database:**
   `docker exec ant_dev_app sqlx migrate run`. `dx` doesn't do this on a
   change, and the next build checks queries against the live schema, so do
   it before touching Rust.
3. **Update the wire type** in `src/models/`. It compiles to wasm, so field
   types must be plain (`String`, `Uuid`, `Vec<…>`, your own enums), and
   anything from sqlx goes behind `#[cfg_attr(feature = "server", …)]`.
   Limits and checks go in a `validate` method there, so the browser and the
   server run the same code.
4. **Update the queries** in `src/server/db/`. Rows read with `SELECT *`
   (like `User`) fail to compile until every column has a field and vice
   versa. Elsewhere, add the column to the `SELECT` list and the row struct.
5. **Regenerate the query cache** on the host, with the stack up:
   ```sh
   rm -f .sqlx/*.json && touch src/lib.rs &&
     SQLX_OFFLINE_DIR="$PWD/.sqlx" DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant \
     cargo check --all-targets --features db-tests
   ```
   Compiling against a live database with `SQLX_OFFLINE_DIR` set makes the
   query macros write one file per query there; the `touch` makes them all
   run again. Commit what changed in `.sqlx/` (old files deleted, new ones
   added); CI regenerates it the same way and fails if the result differs
   from what's committed. `cargo sqlx prepare` in the app container doesn't work: it tries
   to delete the target directory, which there is a mounted volume, and
   fails after it has already emptied `.sqlx/`.
6. **Update server functions and UI**: `src/api/`, then `src/ui/`.
7. **Update the seed** if the table is one `build/dev/seed.sql` fills: new
   `NOT NULL` columns without a default need a value there, and any example
   data is worth adding. Its inserts skip rows that exist, so new columns
   stay empty on an existing dev database; to fill one on seeded rows, add
   an `UPDATE` that only touches rows still empty (see how the seed links
   posts to their boards). To run it now:
   `docker exec -i ant_dev_app sh -c 'psql "$DATABASE_URL" -v ON_ERROR_STOP=1' < build/dev/seed.sql`
   (piped in: the container's mounted copy can be stale until it restarts).
8. **Test it.** New or changed queries get a database test in `tests/db/`
   (see [Testing](testing.md)); validation gets unit tests next to it.
9. **Verify on the host:**
   ```sh
   cargo clippy --all-targets
   cargo clippy --no-default-features --features web --target wasm32-unknown-unknown
   cargo test
   DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests
   ```

## Rules of thumb

### `User` is read with `SELECT *`

`src/server/db/users.rs` reads rows straight into the shared `User`, so every
column on `users` must be safe to show its owner and decodable without a
wrapper type. Secrets and settings live in side tables instead
(`user_passwords`, `user_settings`, `user_avatars`), keyed by `user_id`.

That rules out Postgres enum columns on `users` too: the query macros only
decode one with a type override in the `SELECT` list
(`kinds AS "kinds: Vec<PostKind>"`), which `SELECT *` can't carry. That's
why `user_interests` holds its `post_kind[]` next to `users` rather than on
it.
Anything other people may see goes on `PublicUser`, never the email.

### Per-user settings

Preferences (the theme, whether work items open as a list or a kanban) are
columns on `user_settings`, one row per user who has changed one; no row
means defaults. To add one: a column with a `DEFAULT`, a getter that falls
back to the default when there's no row, and a setter that upserts only its
own column (`ON CONFLICT (user_id) DO UPDATE SET <col> = EXCLUDED.<col>`),
so writing one setting never resets another. See `db::account`.

### Postgres enums must match the Rust enum

sqlx decodes enums strictly: a row holding a value the Rust enum has no
variant for fails the **whole query** (one old `'contract'` post took down
the feed). So:

- **Adding a value:** migration first, then the variant.
  `ALTER TYPE post_kind ADD VALUE IF NOT EXISTS 'music' BEFORE 'other';`
  `BEFORE` keeps the Postgres order matching the Rust order.
- **Turning a value off:** keep the variant and drop it from the list the UI
  offers (see `PostKind::OFFERED`). Validation then rejects new rows with it.
- **Removing a value:** avoid it. Postgres can't drop enum values; you'd
  move every row off it and recreate the type.

If a set of values will churn, consider `TEXT` with a `CHECK` constraint or
a lookup table instead of an enum.

### Columns on a table people already have rows in

Add new columns as nullable or with a `DEFAULT`, or the migration fails on
existing rows. To add a required column without a sensible default: add it
nullable, backfill with an `UPDATE`, then `SET NOT NULL` in the same file.

### Tables with `updated_at`

Add the trigger so it stays current without every query remembering to:

```sql
CREATE TRIGGER <table>_set_updated_at
    BEFORE UPDATE ON <table>
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();
```

### Rows a migration also makes

A migration that backfills rows for existing data (every board gets
`#general` and a voice channel) runs before the seed on a fresh database,
when there's nothing to backfill, and after it on an existing one, where it
already made those rows with random ids. So the seed can't rely on fixed ids
for them. Match them by what makes them unique instead: insert only where
`NOT EXISTS` a row with that natural key, and have child rows join on it to
find their parent (see the board channels and their messages in the seed,
and spaces and what's in them, which find theirs with `pg_temp.space_of`).

### Lists of plain values

A `TEXT[]` column maps to `Vec<String>` with no wrapper, so it works on
tables read with `SELECT *` (`users.social_links`, `posts.looking_for`).
Cap its length with `CHECK (cardinality(col) <= n)`.

## JSON columns (`JSONB`)

The Django `JSONField` equivalent. Reach for it when a value is always read
and written whole along with its row, and you never filter, join or index on
what's inside. If you'd want to query into it ("users with a GitHub link"),
edit one item at a time, or reference it from elsewhere, use a child table
(`<parent>_<things>` with a `<parent>_id` foreign key) instead.

To use one:

1. Turn on sqlx's `json` feature in `Cargo.toml` (it isn't yet):
   `features = [..., "json"]`. `serde_json` is already a server dependency.
2. Column: `ALTER TABLE t ADD COLUMN things JSONB NOT NULL DEFAULT '[]';`
3. Keep the wire type plain, e.g. `pub things: Vec<Thing>` with
   `Thing: Serialize + Deserialize`. sqlx's `Json<T>` wrapper is server only,
   so it can't be a field type in `src/models/`.
4. In queries, override the column's type and unwrap it:
   ```rust
   use sqlx::types::Json;

   struct Row { things: Json<Vec<Thing>>, /* ... */ }

   sqlx::query_as!(Row, r#"SELECT things AS "things: Json<Vec<Thing>>", ... FROM t"#)
   // then Thing list = row.things.0
   ```
   and bind with `Json(&things)` when writing.

That last step means a JSON column can't go on a table read with `SELECT *`
into a shared type, which rules out `users`. Put it in a side table, or use
a child table.

The shape inside should be an array of objects (`[{"kind": "github", "url":
"…"}]`) rather than an object keyed by name (`{"github": "…"}`). Arrays keep
the order people chose and still map to a `Vec<T>` when items gain fields.
