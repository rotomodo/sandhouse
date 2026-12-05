# Model changes

What to touch, in order, when adding or changing a table, a column, an enum
or a type the browser sees.

## Where things live

| Layer | Path | Notes |
|---|---|---|
| Schema | `migrations/` | Plain SQL, applied in filename order. Run in prod too. |
| Wire types | `crates/models/src/` | Compiled into the server **and** the wasm bundle. |
| Queries | `crates/backend/src/db/` | Server only. sqlx macros, checked against the schema at compile time. |
| Query cache | `.sqlx/` | What those checks use when no database is reachable. Committed. |
| Server functions | `crates/api/src/` | What the UI calls. Validate input here, again. |
| UI | `crates/ui/src/` | Pages and components. |
| Dev data | `build/dev/seed/` | Dev only. Rows in `seed.sql` and `after.sql`, documents as files in `files/` (`backend::seed`). Idempotent: fixed ids, `ON CONFLICT DO NOTHING`. |

## Checklist

1. **Write a migration.** Add a new file,
   `migrations/<YYYYMMDD><NNNNNN>_<what>.sql`, dated after the last one,
   e.g. `20261011000001_user_profiles.sql`. Never edit a migration that has
   already run anywhere; add another one that alters it. Start the file with a
   comment saying what it's for, like the others. If it renames, splits or
   repurposes a column of a table in a board's spaces
   (`history::scope::TABLES`), old snapshots need an upgrade step to
   restore right; see [Board history](board-history.md#whats-in-a-snapshot).
   Data only Rust can write (Loro documents) moves in a data migration
   beside it: see [Data SQL can't move](#data-sql-cant-move).
2. **Apply it to the dev database:**
   `docker exec ant_dev_app sqlx migrate run`. `dx` doesn't do this on a
   change, and the next build checks queries against the live schema, so do
   it before touching Rust.
3. **Update the wire type** in `crates/models/src/`. It compiles to wasm, so
   field types must be plain (`String`, `Uuid`, `Vec<…>`, your own enums), and
   anything from sqlx goes behind `#[cfg_attr(feature = "server", …)]`.
   Limits and checks go in a `validate` method there, so the browser and the
   server run the same code; it answers in `Invalid`, a message for the
   user, and checks lengths with `models::text`'s helpers. An input type
   that's tidied first (trimmed) has `clean(self) -> Result<Self, Invalid>`
   doing both, which server functions and actions call. The desktop and phone apps aren't updated
   with the server: a change older apps can't read (a field removed or
   renamed, a new required one, an enum variant they don't know) needs
   `MIN_APP_VERSION` raised (see [Native apps](native-apps.md#versions-and-updates)).
4. **Update the queries** in `crates/backend/src/db/`. Rows read with
   `SELECT *` (like `User`) fail to compile until every column has a field and vice
   versa. Elsewhere, add the column to the `SELECT` list and the row struct.
5. **Regenerate the query cache** on the host, with the stack up:
   `./sqlx-prepare.sh`. It makes a throwaway database holding only the
   migrations, deletes `.sqlx/*.json`, touches `crates/backend/src/lib.rs`
   and runs `cargo check --workspace --all-targets --features db-tests`
   against it with `SQLX_OFFLINE_DIR="$PWD/.sqlx"` set, which makes the
   query macros write one file per query there (the `touch` makes them all
   run again; the database tests' queries rebuild with `backend`). Don't
   point it at the dev database: sqlx works out which columns can be NULL
   from the query plan, and the plan depends on what's in the tables, so a
   cache made against the seeded data can differ from CI's, which
   regenerates it the same way against an empty database and fails if the
   result differs from what's committed. Commit what changed in `.sqlx/`
   (old files deleted, new ones added). If CI's check fails anyway, the
   failed run uploads its `.sqlx/` as the `sqlx` artifact: unzip it over
   `.sqlx/` and commit. `cargo sqlx prepare` in the app container doesn't
   work: it tries to delete the target directory, which there is a mounted
   volume, and fails after it has already emptied `.sqlx/`.
6. **Update server functions and UI**: `crates/api/src/`, then
   `crates/ui/src/`.
7. **Update the seed** if the table is one `build/dev/seed/seed.sql` (or
   `after.sql`, for rows that point into documents) fills: new `NOT NULL`
   columns without a default need a value there, and any example data is
   worth adding. Its inserts skip rows that exist, so new columns stay
   empty on an existing dev database; to fill one on seeded rows, add an
   `UPDATE` that only touches rows still empty (see how the seed links
   posts to their boards). What's in spaces is documents, as files in
   `seed/files/` (layout in `backend::seed`); a kind of document whose
   file changes needs them to still read. The dev worker seeds on every
   start; to run it now:
   `docker exec ant_dev_worker /worker-target/debug/ant-worker seed`.
8. **Test it.** New or changed queries get a database test in `tests/db/`
   (see [Testing](testing.md)); validation gets unit tests next to it.
9. **Verify on the host:**
   ```sh
   cargo lint
   cargo lint-web
   cargo test --workspace
   DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests --test db
   ```
   `cargo lint` and `cargo lint-web` are aliases (`.cargo/config.toml`) for
   clippy over the server build and the browser build.

## Rules of thumb

### `User` is read with `SELECT *`

`crates/backend/src/db/users.rs` reads rows straight into the shared `User`,
so every column on `users` must be safe to show its owner and decodable without a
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

### Enums with slugs

An enum whose values also go in URLs, form values, CSS or a `TEXT` column
is declared with `slug_enum!` (`crates/models/src/slug.rs`): each variant is
written once with its slug, and a label and description if it has them
(`InProgress = "in_progress" { label: "In Progress" },`). That generates
`ALL`, `slug()`, `from_slug()`, `label()`/`description()`, `Display` and
the `Slugged` trait, so a new variant is one line. The macro doesn't touch
serde or sqlx, but one kept in a `TEXT` column (under a `CHECK` of its
slugs) goes in `text_column!`'s list at the bottom of `slug.rs`, and
queries read it as itself (`visibility AS "visibility: Visibility"`): a
slug it doesn't know fails the query rather than reading as a default.
Keep the enum's `rename_all` agreeing with its slugs, and
add it to its module's test with `round_trips::<T>()` and, where the wire
name is the slug, `serde_is_slug::<T>()`.
MCP tool schemas list the slugs from `ALL` too (`enum_schema::<T>()` in
`crates/backend/src/mcp/tools.rs`), so a new variant is offered to assistants as
soon as it's declared.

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

### Data SQL can't move

Space documents (`space_docs`) are Loro's format, which only Rust writes,
so moving rows into them (as spaces' content was: study, diagrams and
slides, pages and LaTeX, work items' bodies) can't be an SQL migration.
It's a data migration, in `backend::migrate`
(`crates/backend/src/migrate/`):

1. An SQL migration makes room for it (tables, columns) and leaves the old
   tables in place, unread; a later one, in a release of its own, drops
   them, refusing to run while anything is unmoved (as
   `20261211000001_drop_old_document_tables.sql` does), and the move's
   code goes with them.
2. The move goes in `migrate::ALL`, under that SQL migration's version,
   with a module of its own, which `needed` and `apply` call by version
   (git history has the last ones, e.g. `migrate/pages.rs` before
   20261211000001). It reads the old tables,
   skips what it has moved already (so running it again is safe), and
   checks what it wrote before it returns.
3. `ant-worker migrate` applies the SQL migrations, then each move with
   something left to move (`needed`: never, on a new database), each in
   one transaction (under an advisory lock, so two at once take turns),
   and logs it in `data_migrations`. In dev the worker does the
   same when it starts (`DATA_MIGRATIONS=auto`), then seeds
   (`DEV_SEED`). The seed writes documents itself, from files, so it
   never fills the old tables. To run one now:
   `docker exec ant_dev_worker cargo run --locked -p ant-worker -- migrate`.
4. Until a move has run, what it moves isn't in the app: the app logs an
   error at startup (`migrate::warn_pending`), and board history neither
   takes snapshots nor restores
   ([Board history](board-history.md#while-data-waits-to-move)). On prod,
   back up and run it before starting the release
   ([CI and deploying](ci-and-deploy.md#a-release-with-a-data-migration)).
5. If the old tables were in board history's scope, convert their rows in
   `history::restore::upgrade` too, with the same code as the move, so
   older snapshots restore as documents, until the old tables go.

### Lists of plain values

A `TEXT[]` column maps to `Vec<String>` with no wrapper, so it works on
tables read with `SELECT *` (`users.social_links`).
Cap its length with `CHECK (cardinality(col) <= n)`.

### A new kind of thing in a space, and its trash

Things in a space (pages, work items, decks, diagrams, presentations) and spaces
themselves share one trash. To give a new kind of thing one (a new kind of
space document, `models::space_doc::Kind`, has steps 1 and 2 already:
`db::space_docs::trash` and `restore` work for every kind):

1. Its table gets `board_id`, `space_id`, `trashed_at TIMESTAMPTZ` and
   `trashed_by UUID REFERENCES users (id) ON DELETE SET NULL`.
2. In its `crates/backend/src/db/` module, write `trash`, `restore` and
   `delete`, found by board and key, each saying with `Affects::one`
   whether it changed the row: in the trash means `trashed_at` is set
   (out of sight, can't be changed), and `delete` only works from there.
   `db::spaces` has the plain three; some do more (pages take the pages
   under them along; a work item comes back on top of its column).
   Regenerate `.sqlx/` (step 5) for the new queries.
3. Write its `trashed` list by hand: it joins the space, to leave out
   things whose space is in the trash or private to someone else.
4. Add a `Holder` variant and arm to `db::spaces::space_of` (which
   `db::spaces::sight` uses).
5. Test it with the shared trash tests: see [Testing](testing.md#the-trash).
6. List it on the trash page (`crates/ui/src/pages/board/trash.rs`): a
   `TrashTarget` arm (its restore and delete calls), a `TrashEntry`
   constructor (its icon, title, link and what Delete asks) and a
   `Trashed` field with its fetch and heading. The empty trash's line
   names it from that heading.

### A new kind of space

`SpaceKind` (`crates/models/src/space.rs`) is a Postgres enum: the migration
first (`ALTER TYPE space_kind ADD VALUE …`), then the variant in its
`slug_enum!`. From there the compiler points you to every place that
differs by kind: its view (`ui/pages/board/space.rs`), its icon
(`icon::space_kind`), `Space::summary`, and the `SpaceKind` methods
(`has_page_tree`, `starts_expanded`, `reads_as_wiki`, …),
each a `match` with no `_` arm. Keep new checks that way: a method with
an exhaustive `match` on `SpaceKind`, not `matches!` or `==` at the call
site, which a new kind would slip past. What the compiler can't see is SQL
naming kinds (`kind = 'wiki'`, `kind IN ('pages', 'wiki', 'study')`):
grep `crates/backend/src/db/` for them, and the MCP tools for `SpaceKind::`.
A new table for the kind's content also goes in board history's scope
(`history::scope::TABLES` and its change trigger; see
[Board history](board-history.md#whats-in-a-snapshot)), or a restore won't
bring it back.

## JSON columns (`JSONB`)

The Django `JSONField` equivalent. Reach for it when a value is always read
and written whole along with its row, and you never filter, join or index on
what's inside. If you'd want to query into it ("users with a GitHub link"),
edit one item at a time, or reference it from elsewhere, use a child table
(`<parent>_<things>` with a `<parent>_id` foreign key) instead.

To use one:

1. sqlx's `json` feature is on (`[workspace.dependencies]` in the root
   `Cargo.toml`), and `serde_json` is a backend dependency (see `db::apps`,
   `db::latex`).
2. Column: `ALTER TABLE t ADD COLUMN things JSONB NOT NULL DEFAULT '[]';`
3. Keep the wire type plain, e.g. `pub things: Vec<Thing>` with
   `Thing: Serialize + Deserialize`. sqlx's `Json<T>` wrapper is server only,
   so it can't be a field type in `crates/models/src/`.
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
