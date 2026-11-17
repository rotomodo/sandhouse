# Feature pages

`/features` and `/features/<slug>`: what SandHouse does, one page per
feature, written for people searching for a tool like it ("free
collaborative flash cards", "MCP server for Claude"). The help centre says
how to use a feature; a feature page says what it is and why you'd want
it, and links to the help article for the rest. Website only, like
[the blog](blog.md): the apps don't have them.

## How it fits together

| Piece | Where |
|---|---|
| The pages: `FEATURES` (slug, name, title, description, heading, lead, category, questions) and a Markdown body per feature | `crates/backend/src/features/` |
| Wire types (`FeatureInfo`, `Feature`, `Question`) | `crates/models/src/feature.rs` |
| Server functions (`features`, `feature`) | `crates/api/src/features.rs` |
| The pages | `crates/ui/src/pages/features.rs`, styled in `assets/styles/features.css` |
| Structured data (`CollectionPage` and `ItemList`; each page's `WebPage`, `SoftwareApplication`, `BreadcrumbList` and `FAQPage`) | `FeaturesData`, `FeatureData` in `crates/ui/src/components/seo.rs` |
| The sitemap's entries | `feature_entries` in `src/site/seo.rs` |

They're on the server for the same reasons as the blog's posts: the wasm
bundle doesn't carry them, and they're rendered on the server for
crawlers. The routes exist in every build (the router's derive allows no
`#[cfg]`), but in the apps they're the "on the website" stand-ins
(`pages::website`), and nothing in the apps links to them: the footer's
**Features** link and Discover's "What you can do here" are web only.

What links in: the footer, Discover's heading for signed-out visitors,
About, and the pages themselves (each links to its neighbours, to related
features, and to its help article).

## Changing one

- **The body** starts with a `##` section (the page shows the heading and
  lead above it), describes the feature only as the help articles do, with
  buttons in **bold** as they're labelled, and ends by linking its help
  article. Root-relative links (`/docs/study`, `/features/diagrams`) are
  checked to go somewhere.
- **The title** is the phrase people search for, 60 characters or fewer:
  "free", "collaborative", "together" and the tool's common name
  ("flash cards", "kanban", "MCP server") are worth having.
- **The description** is 155 characters or fewer.
- **Questions** are real ones, answered in a few plain sentences: they're
  shown on the page and given to search engines as an FAQ.
- **No em dashes**: commas, or two sentences. A test checks.
- **`category`** is one of the `applicationCategory` values Google reads
  (the test lists them).
- A slug never changes once published.

When a change to SandHouse makes a page wrong (a renamed button, a new
limit), fix the page in the same change, as for the help articles. Search
`crates/backend/src/features/` for the button's name.

Run `cargo test -p ant-backend features` and `cargo test -p ant site::seo`,
then look at a page as in [Search engines](search-engines.md#checking):

```sh
curl -s http://127.0.0.1:8099/features/flash-cards | grep -o '<h1.*</h1>\|application/ld+json'
curl -s http://127.0.0.1:8099/sitemap.xml | grep features
```
