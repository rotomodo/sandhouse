# Search engines

How pages tell search engines what they are, and what to do when you add
one anyone can read without signing in.

## What's in place

| Piece | Where | What it does |
|---|---|---|
| `PageMeta` | `src/ui/components/seo.rs` | The page's title, description, canonical address, Open Graph tags, and `noindex` when asked. |
| `Missing` | same file | For a page whose thing isn't there: its title, `noindex`, and a **404** status. |
| `/robots.txt` | `src/server/routes/seo.rs` | Keeps crawlers off signed-in-only pages (`DISALLOW`); points at the sitemap. |
| `/sitemap.xml` | same file, `src/server/db/sitemap.rs` | Every public board, open post, public wiki page, help article, and Discover. |
| Addresses | `ui::address`, `ui::public_paths` | A route as search engines see it; the sitemap builds its links with these too. |
| Headers | `security_headers` in `src/server/mod.rs` | HSTS, `nosniff` and `Referrer-Policy` on every response. |

## Rules

- **One description per page.** Dioxus doesn't merge `<meta>` tags, so
  `App` sets none. A public page sets its own with `PageMeta`; a page
  without one has no description, which is fine for signed-in pages.
- **Canonical is the router's address.** Pass `address(&Route::…)` for the
  thing the page is about, not the address it was reached by: the board
  overview gives the overview's address even when a non-member opened a
  channel link, and a public wiki's first page gives its own address when
  opened at `/w/<space>`.
- **Not found is a 404.** Render `Missing { title }` in the branch that says
  something isn't there. The status is read once the page's data has
  loaded (streaming is off), so it works after a server future. Without it,
  search engines index "not here" pages.
- **Searches and private things are `noindex`.** `/discover?q=…` points at
  Discover without the search; private boards say `noindex`.

## Adding a public page

1. Give it a `PageMeta` with a description (`wiki::excerpt(text,
   DESCRIPTION_CHARS)` for user text) and its `address`.
2. Use `Missing` in its not-found branch.
3. If it should be found, list it in the sitemap: a query in
   `db::sitemap` that follows the same visibility rules as the page (a
   database test in `tests/db/sitemap.rs`), and a path in
   `ui::public_paths`. Fixed pages go in `public_paths::fixed`.
4. If it's for the signed in only, add its prefix to `DISALLOW`.

## Checking

Run the server binary on the host against the dev database. Copy it next to
an empty `public/` folder first, since it won't start without one:

```sh
mkdir -p /tmp/srv/public && cp target/debug/ant /tmp/srv/ &&
  cd /tmp/srv && DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant \
  IP=127.0.0.1 PORT=8099 PUBLIC_URL=http://localhost:8099 ./ant
```

Then `curl -i http://127.0.0.1:8099/<path>` shows the status, and the
`<head>` has the tags. In production, Google Search Console's URL
Inspection shows what Google made of a page.
