// Builds what's committed in crates/ui/assets/: latex/ (editor.js, pdf.js
// and pdf.worker.js), voice/engine.js (LiveKit's client, for calls) and
// markdown/ (editor.js, reader.js and the chunks
// they load when they need them: each code language, the diagram drawer,
// KaTeX, whose fonts go in markdown/katex/).
// Run with `npm ci && npm run build` from this folder.
import { build } from "esbuild";
import { copyFileSync, mkdirSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "../assets/latex");
const md = join(here, "../assets/markdown");
mkdirSync(out, { recursive: true });
// Chunks are named by their content: last build's go. Not `core/`, the
// editor's wasm, which crates/editor-core/build.sh writes.
mkdirSync(md, { recursive: true });
for (const entry of readdirSync(md)) {
  if (entry !== "core") rmSync(join(md, entry), { recursive: true, force: true });
}

const common = {
  bundle: true,
  format: "esm",
  platform: "browser",
  target: ["es2022", "chrome120", "firefox121", "safari17"],
  minify: true,
  legalComments: "eof",
  logLevel: "warning",
};

await build({ ...common, entryPoints: [join(here, "src/latex/editor.js")], outfile: join(out, "editor.js") });
await build({ ...common, entryPoints: [join(here, "src/latex/pdf.js")], outfile: join(out, "pdf.js") });
await build({ ...common, entryPoints: [join(here, "src/voice/engine.js")], outfile: join(here, "../assets/voice/engine.js") });
// Split, so a page only fetches the languages (and the diagram drawer) it
// has; the two entries share CodeMirror's packages and code.js.
const markdown = await build({
  ...common,
  entryPoints: [join(here, "src/markdown/editor.js"), join(here, "src/markdown/reader.js")],
  outdir: md,
  splitting: true,
  chunkNames: "chunks/[name]-[hash]",
  // KaTeX's CSS, which math.js puts in the page itself.
  loader: { ".css": "text" },
  // Its paths, below, relative to this folder wherever it's run from.
  metafile: true,
  absWorkingDir: here,
});
// What a page that shows the editor has the browser fetch from the start
// (markdown/preload.txt, one path a line; `ui::components::markdown`): the
// editor, what it imports, and what it needs before it draws (KaTeX's
// chunk, its Rust). Not Mermaid or the code languages, which only some
// pages have.
{
  const outputs = markdown.metafile.outputs;
  const rel = (path) => relative(md, join(here, path)).split(sep).join("/");
  const wanted = new Set();
  const add = (out) => {
    if (wanted.has(out)) return;
    wanted.add(out);
    for (const dep of outputs[out].imports) if (dep.kind === "import-statement") add(dep.path);
  };
  const byEntry = (entry) => Object.keys(outputs).find((out) => outputs[out].entryPoint === entry);
  add(byEntry("src/markdown/editor.js"));
  add(byEntry("src/markdown/reader.js"));
  add(byEntry("src/markdown/math.js"));
  const lines = [...wanted].map(rel).sort();
  lines.push("core/ant_editor_core.js", "core/ant_editor_core_bg.wasm");
  writeFileSync(join(md, "preload.txt"), lines.join("\n") + "\n");
}
// KaTeX's fonts, where math.js points its CSS: the woff2s only.
const katex = join(here, "node_modules/katex");
mkdirSync(join(md, "katex"));
for (const f of readdirSync(join(katex, "dist/fonts")).filter((f) => f.endsWith(".woff2"))) {
  copyFileSync(join(katex, "dist/fonts", f), join(md, "katex", f));
}
copyFileSync(join(katex, "LICENSE"), join(md, "katex", "LICENSE"));
// pdf.js's worker is already a minified ES module; it's loaded as-is from the
// URL the app passes to mountPdf.
copyFileSync(join(here, "node_modules/pdfjs-dist/build/pdf.worker.min.mjs"), join(out, "pdf.worker.js"));

const chunks = readdirSync(join(md, "chunks")).map((f) => `markdown/chunks/${f}`);
for (const f of ["latex/editor.js", "latex/pdf.js", "latex/pdf.worker.js", "voice/engine.js", "markdown/editor.js", "markdown/reader.js"]) {
  const kb = (statSync(join(here, "../assets", f)).size / 1024).toFixed(0);
  console.log(`${f.padEnd(22)} ${kb} KiB`);
}
const total = chunks.reduce((sum, f) => sum + statSync(join(here, "../assets", f)).size, 0);
const biggest = chunks.map((f) => [f, statSync(join(here, "../assets", f)).size]).sort((a, b) => b[1] - a[1])[0];
console.log(`markdown/chunks/       ${chunks.length} files, ${(total / 1024).toFixed(0)} KiB (biggest ${biggest[0].slice(16)}, ${(biggest[1] / 1024).toFixed(0)} KiB)`);
