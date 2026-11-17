# Search engines

How pages tell search engines what they are, and what to do when you add
one anyone can read without signing in.

## What's in place

| Piece | Where | What it does |
|---|---|---|
| `PageMeta` | `crates/ui/src/components/seo.rs` | The page's title, description, canonical address, Open Graph tags (with a shorter `share` preview when asked), and `noindex` when asked. |
| `StructuredData` | same file | schema.org `Organization` and `WebSite` (name, logo, description), on Discover. |
| `BlogData`, `BlogPostData` | same file | schema.org `Blog`, and each post's `BlogPosting` (dates, author, publisher) and `BreadcrumbList`. See [The blog](blog.md). |
| `FeaturesData`, `FeatureData` | same file | The feature pages' `ItemList`, and each page's `WebPage`, free `SoftwareApplication`, `BreadcrumbList` and `FAQPage`. See [Feature pages](feature-pages.md). |
| `TAGLINE`, `TITLE`, `DESCRIPTION` | `crates/ui/src/components/brand.rs` | The short line shared links show and the footer; the site's title; the one-sentence description search results and answer engines get. |
| Discover's headings | `crates/ui/src/pages/feed/heading.rs` | A title, `<h1>`, intro line and description for Discover and for each kind and view, so they aren't duplicates of each other. |
| `Missing` | same file | For a page whose thing isn't there: its title, `noindex`, and a **404** status. |
| `/robots.txt` | `src/site/seo.rs` | Keeps crawlers off signed-in-only pages (`DISALLOW`); points at the sitemap. |
| `/sitemap.xml` | same file, `crates/backend/src/db/sitemap.rs` | Every public board, open post, public wiki page and study note, public diagram, presentation and deck, help article, About, the download page, Discover, and Discover's page of each kind with at least `KIND_PAGE_POSTS` open posts, the blog and its posts, and the feature pages. |
| `/blog/feed.xml` | `src/site/seo.rs` | The blog's posts as an Atom feed. |
| Addresses | `ui::address`, `ui::public_paths` | A route as search engines see it; the sitemap builds its links with these too. |
| Headers | `security_headers` in `crates/backend/src/lib.rs` | HSTS, `nosniff` and `Referrer-Policy` on every response. |

## Rules

- **One description per page.** Dioxus doesn't merge `<meta>` tags, so
  `App` sets none. A public page sets its own with `PageMeta`; a page
  without one has no description, which is fine for signed-in pages.
- **Canonical is the router's address.** Pass `address(&Route::…)` for the
  thing the page is about, not the address it was reached by: the board
  overview gives the overview's address even when a non-member opened a
  channel link, and a public wiki's home page gives its own address when
  opened at `/w/<space>`.
- **Not found is a 404.** Render `Missing { title }` in the branch that says
  something isn't there. The status is read once the page's data has
  loaded (streaming is off), so it works after a server future. Without it,
  search engines index "not here" pages.
- **Searches, private things and empty lists are `noindex`.** `/discover?q=…`
  points at Discover without the search; private boards say `noindex`, and
  so does a kind's Discover page while nobody's posted in it.
- **Discover is the home page.** `/` redirects there (or to your last board
  once you've signed in; see `src/site/home.rs`), so Discover carries the
  site's title, description and `StructuredData`. Its heading and intro
  show only to the signed out; signed in, the `<h1>` is `visually-hidden`.
  A new kind of post gets its words in `heading.rs` (the match there is
  exhaustive, so the compiler asks).
- **Structured data is built, not written.** Each `…Data` component
  builds a `serde_json::json!` value and hands it to `JsonLd`, which
  writes the `<script type="application/ld+json">` with every `<` escaped
  (`script_json`), so a `</script>` in a title can't end it. Where a page
  sits is `breadcrumbs(id, &[(name, url), …])`. No `format!` templates of
  JSON. Its keys come out in alphabetical order, which JSON-LD doesn't mind.
- **Two lengths of what the site is.** `TAGLINE` is for shared links (a
  page's `share`, Discover's preview) and stays short; `DESCRIPTION` is
  for results and says what SandHouse is in one sentence. Change the words
  in `brand.rs`, not where they're used. About (`crates/ui/src/pages/about.md`)
  says it at length.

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
mkdir -p /tmp/srv/public && cp target/debug/sandhouse /tmp/srv/ &&
  cd /tmp/srv && DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant \
  IP=127.0.0.1 PORT=8099 PUBLIC_URL=http://localhost:8099 ./sandhouse
```

Then `curl -i http://127.0.0.1:8099/<path>` shows the status, and the
`<head>` has the tags. In production, Google Search Console's URL
Inspection shows what Google made of a page.
