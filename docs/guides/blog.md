# The blog

`/blog`: guides written to be found by people searching the web and to be
quoted by answer engines (Google's AI Overviews and AI Mode, ChatGPT
search, Perplexity, Claude). Each post answers a question people ask,
like how to find a cofounder, and then shows how SandHouse helps with it.
It's on the website only: the native apps don't have it.

## How it fits together

| Piece | Where |
|---|---|
| The posts: Markdown files, and `POSTS` (slug, title, description, dates) | `crates/backend/src/blog/` |
| Wire types (`BlogPostInfo`, `BlogPost`) | `crates/models/src/blog.rs` |
| Server functions (`blog_posts`, `blog_post`) | `crates/api/src/blog.rs` |
| The pages (`/blog`, `/blog/<slug>`) | `crates/ui/src/pages/blog.rs`, styled in `assets/styles/blog.css` |
| Structured data (`Blog`, `BlogPosting`, `BreadcrumbList`) | `BlogData`, `BlogPostData` in `crates/ui/src/components/seo.rs` |
| The sitemap's entries, the Atom feed (`/blog/feed.xml`) | `src/site/seo.rs` |

**Why the posts are on the server.** The help centre's articles are
compiled into the UI, so they're in the wasm bundle and the apps. The
blog's posts are in `backend`, which only the server has, and the pages
fetch them like any other page's data. So the bundle doesn't grow with
each post, and the apps don't carry them. The pages are rendered on the
server, so crawlers that don't run scripts still read the whole post.

**Why the apps have the routes.** The router's derive doesn't allow
`#[cfg]` on a route, so `Route::Blog` and `Route::BlogArticle` exist in
every build. In the apps (`native`), they render the "not found" page,
and the footer leaves out the link. Nothing else in the UI should link to
the blog; posts link to the rest of the site, not the other way around.

## Adding a post

1. Write `crates/backend/src/blog/<slug>.md`. It starts with the opening
   paragraph: no front matter, no title (the page shows it), and sections
   are `##`.
2. Add it at the top of `POSTS` in `crates/backend/src/blog/mod.rs`: its
   `slug` (lowercase words and hyphens, never changed once published),
   `title` (the phrase people search for, about 60 characters or fewer),
   `author` (who wrote it, by full name; the byline, the feed and the
   structured data show it), `description` (what the reader gets, 155 characters or fewer),
   `published` as `YYYY-MM-DD`, and `updated: None`.
3. Run `cargo test -p ant-backend blog` and `cargo test -p ant site::seo`.
   They check the dates, lengths and order, that the body doesn't start
   with a heading, and that every link to the site goes to a page that's
   there (a help article, Discover, About, another post, `/signup`).
4. Look at it in a browser (see [Checking](#checking)).

When a post is revised in a way readers should know about (new steps, a
changed feature), set `updated`. The byline, the structured data, the
sitemap's `lastmod` and the feed all show it. Fixing a typo isn't an
update.

When a change to SandHouse makes a post wrong (a renamed button, a feature
gone), fix the post in the same change, as for the help articles. Search
`crates/backend/src/blog/` for the button's name.

## Writing one that gets quoted

What answer engines quote is what search engines already rank: a useful
page that answers the question. These make that easy to see:

- **Answer first.** The opening paragraph answers the title's question in
  about 50 words, so it can be quoted on its own.
- **Question-shaped headings.** `## Where do founders find cofounders?`,
  not `## Sources`. Each section's first sentence answers its heading and
  names its subject ("A trial task is…", not "It is…"), so it still makes
  sense quoted alone.
- **Short paragraphs, lists and tables** where they help: a table of where
  to look, a checklist, a template to copy.
- **Facts you can stand behind.** Describe SandHouse only as the help
  articles do, with buttons in **bold** as they're labelled. No invented
  statistics: a number needs a link to its source, on the source's own
  page. Be fair to other tools, and never run them down.
- **Mostly a guide.** SandHouse is about the last quarter of a post, plus
  mentions where they help. End with `## Questions people ask`: three to
  five `###` questions, each answered in a few sentences.
- **Plain words**, like the help articles: second person, short sentences,
  no filler ("unlock", "seamless", "in today's fast-paced world").
- **3–6 links to the site** where they help the reader, as root-relative
  Markdown links (`[Boards](/docs/boards)`, `[Discover](/discover)`).
- `$` starts an equation in this Markdown: keep dollar signs in code.

## Checking

Run the server binary on the host as in
[Search engines](search-engines.md#checking), then:

```sh
curl -s http://127.0.0.1:8099/blog/<slug> | grep -o '<h1.*</h1>\|application/ld+json'
curl -s http://127.0.0.1:8099/blog/feed.xml
curl -s http://127.0.0.1:8099/sitemap.xml | grep blog
```

In production, Google's Rich Results Test reads a post's structured data,
and Search Console's URL Inspection shows what Google made of the page.
