# LaTeX spaces

LaTeX spaces are where people write research papers together: each
document is a small project of files (`main.tex`, chapters, a `.bib`,
figures, a journal's `.cls`), edited beside its compiled PDF. This guide
covers the space in the app (documents, files, the editor, the library of
references) and the part that turns the files into a PDF: the LaTeX
service, `crates/latex` (`ant-latex`).

## The space in the app

| Piece | Where |
|---|---|
| Tables | One space document per LaTeX document (`space_docs`, kind `latex`; `migrations/20261209000001_page_latex_documents.sql`): its title, main file and text files. `latex_uploads` (its uploaded files by path: an `object_key` and `data_size`, kept in R2: see [Uploaded files](file-storage.md)), `latex_builds` (each document's last compile: the PDF's `pdf_key` and `BuildResult`), `latex_refs` (each space's library); those two are from `migrations/20261111000002_latex.sql`. Documents are in the `items` view as `latex`. |
| Wire types | `models::latex`: `LATEX` (the document's kind, a `.stex` file: `LatexProject`, `{title, main, files: [{id, path, body}]}`), `LatexDoc`, `LatexFile`, `Build`, `LatexRef`, `FoundRef`, the limits (`MAX_FILES`, `MAX_UPLOAD`, `MAX_TEXT_FILE`, `MAX_PROJECT_BYTES`, `MAX_REFS`), `check_path` (shared with the service), `STARTER` (a new document's `main.tex`) and `excerpt` (what an embed shows). |
| Queries | `db::latex` (documents, files, uploads, builds, the library, the trash), on `db::space_docs`. |
| Rules | `actions::latex`: who may do what (seeing the space reads; `Edit` writes files, compiles and changes the library; `Delete` trashes), the path and size checks, the rate limits on compiles and lookups, and compiling. |
| Compiling | `backend::latex::LatexClient` posts to `LATEX_URL`; `actions::latex::compile` sends every file, plus the space's library as `references.bib` unless the document has its own, and keeps the outcome as the document's last build. Exporting a page to PDF uses it too, to set the page's equations (`backend::equations`; see [PDF export](pdf.md#equations)). |
| References | `backend::citations`: DOIs from Crossref, arXiv ids from arXiv's API, anything else searched on OpenAlex, all made into BibTeX; pasted BibTeX is read with the `biblatex` crate. Keys come from author, year and title (`vaswani2017attention`). |
| App | `api::latex` (server functions), `backend::routes::latex` (the PDF and raw files), MCP's `tools/latex.rs`. |
| UI | `crates/ui/src/pages/board/latex/`: `mod.rs` (the space's documents), `doc.rs` (a document: files, editor, PDF, problems), `refs.rs` (the library), `bridge.js` (between Rust and the JavaScript). |
| Editor and PDF viewer | CodeMirror 6 and pdf.js, bundled from `crates/ui/js/src/latex/` into `crates/ui/assets/latex/` (committed, so building the app needs no Node). `npm ci && npm run build` in `crates/ui/js/` after changing them; see its README. The pages' Markdown editor shares the package and its CodeMirror. |

Text files are live text in the document, in a list kept by id (so a
file renamed or moved keeps the typing done meanwhile), edited live by
everyone with the document open, the way pages are; see
[Editing together](co-editing.md#shared-documents). Pictures, fonts and
other binary files are uploaded and replaced whole, beside the document
(`latex_uploads`); a path is a text file or an upload, never both. A
copy of a document (MCP's `duplicate_file`) gets copies of its uploads,
each an object of its own (`actions::latex::copy_uploads`). A
document's main file is the one compiled; it can't be deleted, and
renaming it keeps it the main file.

LaTeX spaces are never public, and their documents have no public page.

## How it fits together

```
app ──POST {LATEX_URL}/compile (CompileRequest: files)──▶ ant-latex
    ◀── CompileResult: PDF, diagnostics, log ───────────     │ per compile:
                                                             ▼
                          ant-latex sandbox … ──exec──▶ tectonic -X compile
                          (Landlock, rlimits)             --untrusted, offline bundle
```

- **The request**: `models::latex::CompileRequest`: the main file and
  every file of the document (text, or base64 for figures), and whether to
  make SyncTeX data or stop at the first error. The app checks who may
  compile the document and sends it all; the service keeps nothing between
  compiles.
- **The answer**: `models::latex::CompileResult`: a status (`success`,
  `failed`, `too_big`, `invalid`), the PDF (base64; often there is one
  even with errors), SyncTeX data, `diagnostics` (errors, warnings and
  bad boxes, each with the project file and line where the log says), and
  the log and Tectonic's output, cut at 1 MB. A document that doesn't
  compile is still a 200; only faults of the service are 500s.
- **The service**: `crates/latex`.
  - `project`: checks the paths (relative, no `..`, no hidden parts, a
    short list of characters), decodes the files, writes them out.
  - `compile`: one job: a fresh folder (`src/` with the files, `out/` for
    what Tectonic writes), Tectonic run through the sandbox with a
    wall-clock timeout, then the PDF, log and diagnostics read back. The
    folder is deleted afterwards.
  - `sandbox`: the helper, `ant-latex sandbox …`, that restricts itself
    and then becomes Tectonic.
  - `log`: TeX's log into `Diagnostic`s.
- **Tectonic** is not a Rust dependency. The container carries its
  prebuilt static binary (`build/dev/fetch-tex.sh`), so the workspace, CI
  and the host need none of its C libraries (ICU, HarfBuzz, fontconfig…),
  and swapping in TeX Live later means changing the command in `compile`.
  Tectonic is XeTeX-based; it runs BibTeX and the reruns that
  cross-references need by itself, and keeps `.aux` and the like in
  memory.

## What keeps it safe

People write the TeX, and TeX is a programming language, so the service
assumes a document may try anything:

- **No shell escape**: Tectonic runs `--untrusted` (with
  `TECTONIC_UNTRUSTED_MODE` set too), which turns `\write18` off whatever
  the document asks. `PATH` leads nowhere, so there's nothing to run anyway.
- **Files**: Landlock limits each compile to reading the bundle, the
  format cache and the document's own `src/`, and writing only `out/`. It's
  required: the helper fails if the kernel can't enforce it, and the
  service checks at startup (`ant-latex sandbox --check`) and won't start
  without it. `\input{/etc/passwd}` finds nothing.
- **Network**: the bundle is unpacked locally, so compiles need none.
  Where the kernel has Landlock's network rules (Linux 6.7+), TCP is off
  for the compile; in production the container also sits on a network
  with no way out (`internal: true`), which covers the rest (UDP).
- **Resources**: per compile, `LATEX_TIMEOUT` seconds of wall clock (60;
  the service kills its process group) and as much CPU time; an address
  space of `LATEX_MEMORY_MB` (2048); no file over `LATEX_FILE_MB` (128);
  256 open files; no core dumps. Output read back is capped. Compiles run
  `LATEX_JOBS` at a time (2); the rest queue.
- **Paths** in a request are checked before anything is written, and the
  files go into a new, empty folder.
- The helper also sets `no_new_privs` and dies with the service.

The tests in `crates/latex/tests/sandbox.rs` run the real helper with the
shell standing in for Tectonic and check that it can't read or write
outside what it's given, can't connect over TCP, and stops at its CPU
limit.

## The TeX bundle

Tectonic reads every class, package and font from a "bundle". Its default
is TeX Live 2022 (`tlextras-2022.0r0`), served as one 2.9 GB tar that
Tectonic usually downloads from piece by piece. Here it's downloaded once
and unpacked into a folder (`fetch-tex.sh`: 135,000 files, about 2.8 GB),
which Tectonic reads as a local bundle, so compiles never touch the
network. The script pins Tectonic 0.17.0 and the bundle by sha256.

The first compile makes the LaTeX "format" (the engine's preloaded
state) and caches it in `LATEX_CACHE`. The service does that at startup
with a small document (the only compile allowed to write the cache), so
a missing bundle or broken sandbox fails there and not on someone's
paper.

The bundle has the usual journal and arXiv classes (`revtex4-2`,
`acmart`, `elsarticle`, `IEEEtran`, `llncs`, AASTeX…); a document can
also bring its own `.cls`/`.sty` as project files. Tectonic is XeTeX, so
a template that insists on pdfLaTeX may not work; that's the case for
adding a TeX Live engine behind the same request.

## Running it

| Where | How |
|---|---|
| Dev | The compose file's `latex` service: the app's image, `fetch-tex.sh` into the `tex` volume on first start (2.9 GB, once), then `cargo run --release -p ant-latex` on 8091. Until it's up (the download, then a release build), compiling says the service didn't answer. After changing `crates/latex`, `./start.sh -r latex`; after changing `fetch-tex.sh`, restart the container too, as it's mounted as a single file and a running container keeps the copy it started with. |
| Host | Linux only. With Tectonic and an unpacked bundle somewhere: `TEX_DIR=~/tex build/dev/fetch-tex.sh`, then `LATEX_TECTONIC=~/tex/bin/tectonic LATEX_BUNDLE=~/tex/bundle LATEX_CACHE=~/tex/cache LATEX_ADDR=127.0.0.1:8091 cargo run -p ant-latex`. |
| Prod | The app's image carries `/app/ant-latex` and `fetch-tex.sh`, not the bundle, so deploys don't download 2.8 GB again. The `containers` repo's compose file runs `fetch-tex.sh` as a one-off service (`sandhouse-tex`) into a volume, before the service starts and on every deploy: it downloads the first time, and later only checks. `sandhouse-latex` mounts that volume read only, on an internal network that only the apps share, and the apps get `LATEX_URL`. The smoke test checks the binary runs and the image can fill the volume, but not a compile (no bundle in CI). See [CI and deploying](ci-and-deploy.md). |

To compile one request without the server, put a `CompileRequest` in a
file and run `ant-latex compile request.json` (same environment); it
prints the `CompileResult`. For example:

```json
{"main": "main.tex", "files": [
  {"path": "main.tex", "contents": {"text": "\\documentclass{article}\n\\begin{document}\nHi $x^2$\n\\end{document}\n"}}
]}
```

## Tests

- `cargo test -p ant-latex`: paths, the log reader, and the sandbox (the
  latter skip themselves on a kernel without Landlock).
- With `LATEX_TECTONIC` and `LATEX_BUNDLE` set (as in the dev container),
  the same command also compiles real documents: chapters, a
  bibliography, an error with its file and line, and a document trying
  shell escape and reading `/etc/passwd`.

## What's next

- **SyncTeX**: clicking in the PDF to go to the source, and the other way.
  The service can already make the data (`synctex: true`).
- **Where others are**: their cursors and selections in the editor.
- **`[@key]` in pages**: citing a LaTeX space's library from Markdown, with
  hayagriva formatting the references (and in the PDF export).
- **A whole-project download** (a zip), and copying a document in the
  app.
- The service itself doesn't do biblatex with `biber` yet (BibTeX styles
  and `biblatex` with `backend=bibtex` work), `.blg` warnings in the
  diagnostics, caching between compiles of the same document, or a CI
  check that compiles (it would need the bundle in CI).
