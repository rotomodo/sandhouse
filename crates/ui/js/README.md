# The app's browser bundles: CodeMirror editors and the PDF viewer

Browser ES modules bundled into `crates/ui/assets/` (committed, so building
the app needs no Node), sharing one set of CodeMirror packages:

- `src/latex/editor.js` → `latex/editor.js`: `mountEditor(parent, options)`,
  the LaTeX space's CodeMirror 6 editor (stex mode for `.tex .sty .cls .ltx
  .dtx`, a small BibTeX mode for `.bib`, plain text otherwise) with
  cite/ref/environment/command completion, citation hover cards,
  diagnostics and Ctrl/Cmd+S.
- `src/latex/pdf.js` → `latex/pdf.js`: `mountPdf(parent, { workerUrl })`, a
  pdf.js viewer (lazy canvases, text layer, links; keeps the reader's place
  on reload).
- `latex/pdf.worker.js`: pdfjs-dist's worker, copied as-is; pass its URL as
  `workerUrl`.
- `src/markdown/editor.js` → `markdown/editor.js`: `mountMarkdown(parent,
  options)`, the Markdown editor for pages, work item descriptions and
  flash cards (`components::editor::code`): CodeMirror 6 with live
  preview, Obsidian style. The text stays Markdown, shown styled, with its
  marks hidden but where the cursor is. Equations,
  pictures and links to things on the board show as the app renders them;
  tables are a grid (`src/markdown/table.js`) whose menu's changes the app
  makes (`components::editor::table`). Clicking a link follows one rule
  wherever it shows, text, rendered pieces or table cells
  (`src/markdown/links.js`). Its menus (`src/markdown/menu.js`:
  `/` commands, emoji, the link picker, formatting) ask the app what to
  list and what a choice does (`components::editor::code::menus`).
- Code blocks, in the editor and on pages being read: `src/markdown/code.js`
  names each language a fence can ask for (```` ```python ````) and loads its
  CodeMirror legacy mode, in a chunk of its own, the first time a page has
  one. The editor parses code blocks with it; `src/markdown/reader.js` →
  `markdown/reader.js` (`watchCode()`, called once by the app:
  `components::markdown::start_markdown`) highlights the
  `<pre><code class="language-…">` blocks of rendered Markdown with the
  same parsers. Both put out @lezer/highlight's `tok-*` classes, coloured
  in `assets/styles/markdown.css` from the `--code-*` tokens in `base.css`.
  To add a language: a line in `codeLanguages`.
- Mermaid diagrams (```` ```mermaid ````): `src/markdown/mermaid.js`, drawn
  by beautiful-mermaid (MIT) in the editor (once the cursor leaves the block)
  and on pages being read. It's the biggest chunk (~1.5 MB, mostly the ELK
  layout engine), fetched only when a page has a diagram. Its SVG is
  cleaned before it goes in the page (no script, links or outside fetches;
  ids and CSS scoped to the one diagram), since wikis can be public. It
  draws flowcharts, sequence, state, class and ER diagrams and XY charts;
  anything else stays code, with a note why. The official `mermaid`
  package draws every kind but is ~5 MB over 100 chunks; it could replace
  `drawMermaid` if those kinds are wanted.
- Equations: the app renders each as MathML in a `span.md-math` carrying
  its LaTeX (`components::markdown::math`); `src/markdown/typeset.js`
  has KaTeX (MIT, `src/markdown/math.js`) set them again from the LaTeX,
  on pages being read (reader.js), in the editor's previews and in table
  cells, as Notion does. KaTeX is a chunk of its own (~290 KB, ~80 KB
  compressed), fetched once a page has an equation; its CSS goes in the
  page from math.js, and `build.mjs` copies its woff2 fonts (and licence)
  to `markdown/katex/`. Untrusted input: `trust` is off, so no links,
  pictures or HTML attributes. One KaTeX can't read keeps its MathML.
- `src/shared/`: what the editors share: find's look (`search.js`), and
  turning a whole new text into
  the smallest changes (co-editing).

The API is documented at the top of each function in `src/`. The LaTeX
modules inject their own CSS; the Markdown editor's classes (`cm-md-*`) are
styled by the app (`assets/styles/editor.css`). All theme themselves with
the app's CSS variables (`--text`, `--bg`, `--layer`, `--accent`, `--down`,
...).

Rebuild after changing `src/` or bumping a package:

    npm ci && npm run build

The Markdown editor's Rust (`crates/editor-core`: pictures, links to other
things, table changes, which `src/markdown/editor.js` calls directly) is
wasm in `markdown/core/`, built by `crates/editor-core/build.sh`, which
`npm run build` leaves alone. The app loads it with KaTeX soon after it
starts (`editor.js` `preload`). The build also writes
`markdown/preload.txt`: what the editor needs before it draws, which pages
that show it (a board, a public wiki) have the browser fetch from the start
(`ui::components::PreloadEditor`).

`dx serve` copies `assets/` when it builds the app, not when a bundle in
it changes, so a running dev server picks the new one up at its next
rebuild (any change to Rust code, or a restart).

dx copies every `.js` in an asset folder through esbuild `--bundle`, which
folds `markdown/`'s chunks back into `editor.js` and `reader.js` (2.4 MB
each). Release builds put the folder back as built afterwards
(`build/includes/split-markdown.sh`: CI's web build, `build/ios/release.sh`,
`build/macos/release.sh`); `dx serve` and the Linux and Windows apps keep
dx's copy, which works, only bigger. dx serves these folders without
hashes in their names, so the server has browsers and Cloudflare ask
about each entry script again every time (`backend::asset_caching`): an
old `editor.js` would import chunks a deploy has removed.

Only CodeMirror and Lezer (MIT), beautiful-mermaid and its ELK layout
engine (MIT and EPL-2.0) and pdfjs-dist (Apache-2.0) are bundled; no
Overleaf code. The Markdown editor uses `@codemirror/lang-markdown`'s
language without `markdown()`, which would bring in HTML, CSS and
JavaScript support for embedded HTML. The Markdown bundle is split (esbuild
`splitting`): `markdown/chunks/` is rebuilt from scratch each time, its
files named by content. pdf.js runs without cmaps, standard
font data or its wasm decoders (LaTeX output embeds its fonts); add those
to `build.mjs` if a PDF ever needs them.
