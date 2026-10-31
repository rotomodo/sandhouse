// Builds what's committed in crates/ui/assets/: latex/ (editor.js, pdf.js
// and pdf.worker.js) and markdown/editor.js. Run with
// `npm ci && npm run build` from this folder.
import { build } from "esbuild";
import { copyFileSync, mkdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "../assets/latex");
const md = join(here, "../assets/markdown");
mkdirSync(out, { recursive: true });
mkdirSync(md, { recursive: true });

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
await build({ ...common, entryPoints: [join(here, "src/markdown/editor.js")], outfile: join(md, "editor.js") });
// pdf.js's worker is already a minified ES module; it's loaded as-is from the
// URL the app passes to mountPdf.
copyFileSync(join(here, "node_modules/pdfjs-dist/build/pdf.worker.min.mjs"), join(out, "pdf.worker.js"));

for (const f of ["latex/editor.js", "latex/pdf.js", "latex/pdf.worker.js", "markdown/editor.js"]) {
  const kb = (statSync(join(here, "../assets", f)).size / 1024).toFixed(0);
  console.log(`${f.padEnd(22)} ${kb} KiB`);
}
