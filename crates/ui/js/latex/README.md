# LaTeX space: editor and PDF preview

Two browser ES modules for the LaTeX space, bundled into
`crates/ui/assets/latex/` (committed, so building the app needs no Node):

- `src/editor.js` → `editor.js`: `mountEditor(parent, options)`, a CodeMirror 6
  editor (stex mode for `.tex .sty .cls .ltx .dtx`, a small BibTeX mode for
  `.bib`, plain text otherwise) with cite/ref/environment/command completion,
  citation hover cards, diagnostics and Ctrl/Cmd+S.
- `src/pdf.js` → `pdf.js`: `mountPdf(parent, { workerUrl })`, a pdf.js viewer
  (lazy canvases, text layer, links; keeps the reader's place on reload).
- `pdf.worker.js`: pdfjs-dist's worker, copied as-is; pass its URL as `workerUrl`.

The API is documented at the top of each function in `src/`. Both modules
inject their own CSS and theme themselves with the app's CSS variables
(`--text`, `--bg`, `--layer`, `--accent`, `--down`, ...).

Rebuild after changing `src/` or bumping a package:

    npm ci && npm run build

Only CodeMirror (MIT) and pdfjs-dist (Apache-2.0) are bundled; no Overleaf code.
pdf.js runs without cmaps, standard font data or its wasm decoders (LaTeX
output embeds its fonts); add those to `build.mjs` if a PDF ever needs them.
