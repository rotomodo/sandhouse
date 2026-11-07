# PDF export

Every page and wiki page has an **Export to PDF** button at the top (the
download icon), and so does a public wiki's page. It downloads the page as
a PDF: title, when it was last edited, and the Markdown laid out with
tables, code, equations and pictures. There's no print button: people
print the PDF.

## How it fits together

```
browser ──GET /api/boards/{b}/pages/{p}/pdf──▶ app (backend::routes::pdf)
        ◀─────────── the PDF ───────────────   │ checks who may read it,
                                               │ loads the page
                                               ▼
                                   POST {PDF_URL}/pdf (PdfRequest)
                                               ▼
                                   ant-pdf (crates/pdf): Typst
```

- **The button**: `ui::components::PdfButton`. It fetches the file
  (`components::download`) and hands it to the browser as a download, so
  an error shows beside the page instead of downloading; the apps save it
  to Downloads themselves (see [Native apps](native-apps.md)). In the
  editor it first ends any typing and waits for the save (`Draft::flush`
  in `pages/board/page.rs`), so the PDF is the page as shown.
- **The app's routes**: `backend::routes::pdf`.
  `/api/boards/{board}/pages/{page}/pdf` checks access like reading the
  page; `/api/wikis/{space}/pages/{page}/pdf` is a public wiki's page, for
  anyone, without who wrote it. Wiki `[[links]]` become absolute addresses
  through `Site::wiki_page` / `Site::public_wiki_page` (the UI's router,
  passed in from `src/main.rs`).
- **The request**: `models::pdf::PdfRequest`: title, byline, Markdown,
  the wiki's link table, the page's links to other things (looked up as
  on screen; see [Links between things](links.md)), the site's address.
  The app decides all of that; the service only lays it out.
- **The service**: `crates/pdf` (`ant-pdf`), its own binary and container
  so Typst (some 40 MB with its fonts) stays out of the app.
  - `markup`: Markdown to Typst, with the parser and options the pages use
    on screen.
  - `math`: LaTeX to Typst math, built from `pulldown-latex`'s events
    (after `models::math::prepare`, which the pages use too: the commands
    `pulldown-latex` lacks, like `\argmin`, rewritten into ones it has).
  - `pictures`: fetches `![](https://…)` pictures.
  - `render`: compiles with Typst and writes the PDF.

## What keeps it safe

Anyone on a board writes the Markdown, so the service treats all of it as
data:

- **No Markdown reaches Typst as markup.** Text, addresses and alt text go
  in as string literals (`#"…";`); the structure around them is written by
  `markup`. Equations are rebuilt symbol by symbol (`math`): ASCII escaped,
  words quoted, structure through a fixed set of math functions, and the
  result must parse as math on its own. The tests in `math.rs` check that
  nothing in an equation becomes code, a comment or the end of the
  equation.
- **Typst sees nothing else.** Its `World` (`render::Page`) serves only the
  page and its fetched pictures: no files, no packages, no network.
- **Links** keep only `http`, `https` and `mailto` addresses, as on screen;
  `/…` addresses on the site are made absolute.
- **Pictures** come only from `https://` addresses on the public internet.
  Names resolve through a resolver that drops private, loopback, link-local,
  CGNAT and other internal addresses, and IP addresses in the URL or a
  redirect are checked the same way. No proxy, at most 3 redirects, 10 MB a
  picture, 40 pictures and 50 MB a page. Only PNG, JPEG, GIF and WebP, at
  most 40 megapixels, checked before Typst decodes them. Anything else
  shows as its alt text. The service sits on the servers' private network,
  which is why this matters.
- **Load**: `PDF_JOBS` pages lay out at a time (default 2); the rest queue.
  Bodies over `Page::MAX_BODY` are refused.

If Typst fails on an equation or a picture anyway, `render` turns that one
off (it shows as its LaTeX or alt text) and compiles again, a few times,
then once more with all of them off.

## Running it

| Where | How |
|---|---|
| Dev | The compose file's `pdf` service: `cargo run --release -p ant-pdf` from the mounted source in the app's image, on 8090, with `PDF_URL=http://pdf:8090` on the app. The first start compiles Typst (a few minutes). `dx` doesn't rebuild it: after changing `crates/pdf`, `./start.sh -r pdf`. |
| Host | `PDF_ADDR=127.0.0.1:8090 cargo run -p ant-pdf`, and the app with `PDF_URL=http://127.0.0.1:8090`. |
| Prod | The image carries `/app/ant-pdf`; run it as its own container (command `/app/ant-pdf`, healthcheck `curl -fsS http://127.0.0.1:8090/health`) on the private network, and give the apps `PDF_URL`. See [CI and deploying](ci-and-deploy.md). |

Without `PDF_URL` the app logs a warning at startup and the button answers
"PDF export isn't set up on this server".

To see a page's PDF without the app, post a request to the service:

```sh
curl -X POST -H 'content-type: application/json' -o page.pdf \
  --data '{"title":"Hi","byline":"","body":"# Hi\n\n$x^2$","wiki_links":null,"site":"http://localhost"}' \
  http://127.0.0.1:8090/pdf
```

## Changing it

- **Markdown on screen changed** (`ui::components::markdown`, a new
  option in `models::wiki::MARKDOWN`, a new kind of block): make the same
  change in `markup`, so the PDF shows what the page does. The safety rules
  (`safe_link`, raw HTML as text, card pictures) are mirrored there too.
  Two things on screen are the browser's and don't reach the PDF that
  way: code highlighting (Typst highlights `raw` blocks by their `lang`
  itself) and Mermaid diagrams (`crates/ui/js/src/markdown/mermaid.js`),
  which a PDF shows as their code.
- **How PDFs look**: `PREAMBLE` in `markup.rs` (page size, fonts, heading
  sizes, code blocks, tables). Fonts must be in `typst-assets`, or bundled
  and added to `render::FONTS`.
- **Tests**: `cargo test -p ant-pdf` converts and compiles a page with
  everything in it, and checks equations, links, pictures and addresses.
  Look at a real one with the `curl` above and any PDF viewer.
