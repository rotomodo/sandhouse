// Code blocks on pages being read (rendered Markdown, `.markdown`, from
// components::markdown): highlighted like the editor highlights them
// (code.js), and Mermaid diagrams drawn (mermaid.js). The app calls
// `watchCode()` once (lib.rs); from then on code blocks are done as they
// appear, wherever rendered Markdown shows. Each language, and the diagram
// drawer, is only fetched once a page has one.
//
// Bundled to crates/ui/assets/markdown/reader.js.

// pulldown-cmark writes a fenced block as <pre><code class="language-x">.
const BLOCKS = ".markdown pre > code[class*='language-']:not([data-md-code])";

// Fetched only once there's a code block, or a diagram: this file is all
// that loads with the app.
let codeModule = null;
let mermaid = null;
const loadCode = () => (codeModule ||= import("./code.js"));
const loadMermaid = () => (mermaid ||= import("./mermaid.js"));

function languageOf(code) {
  for (const cls of code.classList) if (cls.startsWith("language-")) return cls.slice("language-".length);
  return "";
}

async function drawDiagram(code) {
  const pre = code.parentElement;
  const src = code.textContent;
  const { drawMermaid } = await loadMermaid();
  if (!pre.isConnected || code.textContent !== src) return;
  const { svg, error } = drawMermaid(src);
  const figure = document.createElement("div");
  figure.className = "md-mermaid";
  if (svg) {
    // Cleaned by mermaid.js: nothing in it runs or loads anything.
    figure.innerHTML = svg;
    figure.setAttribute("aria-label", "Diagram");
    pre.replaceWith(figure);
  } else {
    figure.classList.add("md-mermaid-failed");
    figure.textContent = error;
    pre.after(figure);
  }
}

function doBlocks(root) {
  for (const code of root.querySelectorAll(BLOCKS)) {
    code.setAttribute("data-md-code", "");
    const lang = languageOf(code);
    const job =
      lang.toLowerCase() === "mermaid"
        ? drawDiagram(code)
        : loadCode().then((mod) => mod.highlightElement(code, lang));
    job.catch(() => {});
  }
}

let watching = false;

// Does every code block there is, and every one that shows up later.
export function watchCode() {
  if (watching) return;
  watching = true;
  let queued = false;
  const run = () => {
    queued = false;
    doBlocks(document);
  };
  new MutationObserver((records) => {
    if (queued) return;
    // The editors' own changes are theirs (they highlight their own code).
    const outside = records.some((r) => r.addedNodes.length && !r.target.closest?.(".cm-editor"));
    if (!outside) return;
    queued = true;
    requestAnimationFrame(run);
  }).observe(document.body, { childList: true, subtree: true });
  run();
}
