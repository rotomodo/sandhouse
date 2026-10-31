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
  makes (`components::editor::table`). Its menus (`src/markdown/menu.js`:
  `/` commands, emoji, the link picker, formatting) ask the app what to
  list and what a choice does (`components::editor::code::menus`).
- `src/shared/`: what the editors share, like turning a whole new text into
  the smallest changes (co-editing).

The API is documented at the top of each function in `src/`. The LaTeX
modules inject their own CSS; the Markdown editor's classes (`cm-md-*`) are
styled by the app (`assets/styles/editor.css`). All theme themselves with
the app's CSS variables (`--text`, `--bg`, `--layer`, `--accent`, `--down`,
...).

Rebuild after changing `src/` or bumping a package:

    npm ci && npm run build

`dx serve` copies `assets/` when it builds the app, not when a bundle in
it changes, so a running dev server picks the new one up at its next
rebuild (any change to Rust code, or a restart).

Only CodeMirror and Lezer (MIT) and pdfjs-dist (Apache-2.0) are bundled; no
Overleaf code. The Markdown editor uses `@codemirror/lang-markdown`'s
language without `markdown()`, which would bring in HTML, CSS and
JavaScript support for embedded HTML. pdf.js runs without cmaps, standard
font data or its wasm decoders (LaTeX output embeds its fonts); add those
to `build.mjs` if a PDF ever needs them.
