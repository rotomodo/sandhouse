# LaTeX compiling

LaTeX spaces are where people write research papers together: each
document is a small project of files (`main.tex`, chapters, a `.bib`,
figures, a journal's `.cls`), edited beside its compiled PDF. This guide
covers the part that turns those files into a PDF: the LaTeX service,
`crates/latex` (`ant-latex`). The space itself (editor, PDF pane,
citations) isn't built yet; see "What's next" below.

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
  make SyncTeX data or stop at the first error. The app will check who may
  read the document and send it all; the service keeps nothing between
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
| Dev | The compose file's `latex` service: the app's image, `fetch-tex.sh` into the `tex` volume on first start (2.9 GB, once), then `cargo run --release -p ant-latex` on 8091. After changing `crates/latex`, `./start.sh -r latex`. |
| Host | Linux only. With Tectonic and an unpacked bundle somewhere: `TEX_DIR=~/tex build/dev/fetch-tex.sh`, then `LATEX_TECTONIC=~/tex/bin/tectonic LATEX_BUNDLE=~/tex/bundle LATEX_CACHE=~/tex/cache LATEX_ADDR=127.0.0.1:8091 cargo run -p ant-latex`. |
| Prod | Its own image, `build/prod/Dockerfile.latex` (the service, Tectonic and the bundle), so the 2.8 GB stays out of the app's. Not built by CI yet. |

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

In the order the plan has them (the System Design space on the SandHouse
board, diagrams 1–4), building on co-editing and item links:

1. **The app's side**: `backend::latex` calling `LATEX_URL`, a route that
   checks access and compiles a document's current files, and a new
   space kind with its tables (documents, files) — see
   [Board spaces and roles](spaces-and-roles.md) and
   [Model changes](model-changes.md).
2. **The editor**: CodeMirror 6 with LaTeX highlighting, the file tree,
   the PDF pane (pdf.js), diagnostics in the gutter, SyncTeX jumps.
3. **Citations**: a reference library per board or space, adding papers
   by DOI, arXiv or search (OpenAlex, Semantic Scholar, Crossref), `\cite{`
   completion and hover cards, and the `.bib` written into each compile's
   files. hayagriva / biblatex (already in `Cargo.lock` through Typst)
   can share it with `[@key]` in pages and the PDF export.
4. **Co-editing** of the files through the yrs engine.

Things the service doesn't do yet: biblatex with `biber` (BibTeX styles
and `biblatex` with `backend=bibtex` work), `.blg` warnings in the
diagnostics, caching between compiles of the same document, and a CI job
for the image.
