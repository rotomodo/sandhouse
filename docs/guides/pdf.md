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
                                               │ has LaTeX set its
                                               │ equations (if any):
                                               ├─▶ POST {LATEX_URL}/compile
                                               │   ant-latex: Tectonic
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
  on screen; see [Links between things](links.md)), the site's address,
  and the pictures uploaded to the board that the page shows
  (`/api/card-images/…`, `uploads`): the service can't fetch those, so
  the app reads them, for whoever's exporting as they'd see them on
  screen (`db::study::card_image`), up to `MAX_UPLOADS` and
  `MAX_UPLOADS_BYTES`. The app decides all of that; the service only lays
  it out.
- **The service**: `crates/pdf` (`ant-pdf`), its own binary and container
  so Typst (some 40 MB with its fonts) stays out of the app.
  - `markup`: Markdown to Typst, with the parser and options the pages use
    on screen.
  - `math`: LaTeX to Typst math, built from `pulldown-latex`'s events
    (after `models::math::prepare`, which the pages use too: the commands
    `pulldown-latex` lacks, like `\argmin`, rewritten into ones it has).
  - `pictures`: fetches `![](https://…)` pictures, and checks the
    uploaded ones the app sent (`uploaded`) the same way.
  - `render`: compiles with Typst and writes the PDF.

## Equations

A page's equations are set by LaTeX itself where it can, so a PDF reads
all the LaTeX the page shows on screen (KaTeX's), and more:
`\DeclareMathOperator`, `\newcommand`, amsmath's environments.

- **The app** (`backend::equations`, from `routes::pdf`) lists the page's
  equations (`models::math::in_markdown`) and sends them to the LaTeX
  service as one document, `equations.tex`: each in a group and a `preview`
  environment (a page of its own, cut to its size), followed by a log line
  with its number, page and size. The preamble adds what KaTeX has and
  LaTeX doesn't (`\argmin`, `\argmax`, `\R`, `\N`, `\Z`), and lets
  `\DeclareMathOperator` be used outside the preamble.
- From the log, an equation with an error on its lines isn't used. If the
  log and the pages don't add up (one equation ran into the next), or the
  service isn't set up, takes over 20 seconds, or the page has had its 20
  compiles this hour (rate limit `pdf_equations`), none are. Equations
  with unbalanced braces, or that name `preview`, `document` or
  `sandhouse`, aren't sent. The last 32 results are kept in memory, by
  document, so exporting a page again doesn't compile again.
- **The request** carries them as `PdfRequest::equations`: the PDF
  (base64, at most `MAX_EQUATIONS_PDF`) and each equation's LaTeX, page and
  size.
- **The service** (`markup::Writer::place`) puts an equation found there
  (by its LaTeX and whether it's on its own) in as its page of
  `/equations.pdf`: one in a line as a `box` lowered by its depth, one on
  its own centred, no wider than the text. Sizes are in ems of 11pt, so
  equations grow with a heading's text. Any other equation is converted by
  `math` as before; if Typst fails on a placed one, it's converted instead
  (`render`).

So LaTeX never stops a PDF: at worst the equations come out as they did
before. The LaTeX is run in the LaTeX service's sandbox, as any document
there is (see [LaTeX spaces](latex.md)).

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
  page, its fetched pictures and its equations' PDF (only if it starts
  `%PDF-`): no files, no packages, no network.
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
  (`safe_link`, raw HTML as text, card pictures) are mirrored there too;
  what both read the same way (a link's scheme and which are allowed, a
  table's `[x]` cell) is shared from `models::web` and `models::page`.
  Two things on screen are the browser's and don't reach the PDF that
  way: code highlighting (Typst highlights `raw` blocks by their `lang`
  itself) and Mermaid diagrams (`crates/ui/js/src/markdown/mermaid.js`),
  which a PDF shows as their code.
- **How PDFs look**: `PREAMBLE` in `markup.rs` (page size, fonts, heading
  sizes, code blocks, tables). Fonts must be in `typst-assets`, or bundled
  in `crates/pdf/fonts/` (with their licence) and added to `render::FONTS`,
  as Noto Emoji is: `typst-assets` has no emoji. Changing the text size or the margins:
  change `TEXT_SIZE` and `TEXT_WIDTH` beside it, and the `11pt` of
  `backend::equations::PREAMBLE`, so equations LaTeX set still match.
- **Tests**: `cargo test -p ant-pdf` converts and compiles a page with
  everything in it, and checks equations, links, pictures and addresses.
  After a change to what the editor can write (`ui::components::editor::commands`),
  add it to that page (`a_page_with_everything_compiles`).
  Look at a real one with the `curl` above and any PDF viewer.
