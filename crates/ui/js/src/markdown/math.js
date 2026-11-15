// Equations set by KaTeX (MIT), as Notion sets them.
//
// In the editor (which every page shows through), `renderTex` sets each one
// as it's drawn, at once: the editor loads this, and the fonts, before it
// draws any (editor.js `preload`, which the app runs soon after it starts).
//
// Rendered Markdown elsewhere (chat, comments, cards) has each one as
// MathML in a `span.md-math` that carries its LaTeX (`data-tex`;
// `md-math-block` for one on its own line: ui::components::markdown::math),
// which is what shows first; `typeset` sets it again from the LaTeX. One
// KaTeX can't read keeps its MathML (or its marked LaTeX).
//
// Loaded by typeset.js the first time rendered Markdown shows an equation. Bundled into
// a chunk of crates/ui/assets/markdown/, with KaTeX's fonts beside it in
// markdown/katex/ (build.mjs).

import katex from "katex";
import css from "katex/dist/katex.min.css";

// Untrusted LaTeX (wikis can be public): no links, pictures or HTML
// attributes (`trust: false`), sizes and macro expansion bounded. Each
// equation starts with no macros of its own, so a `\newcommand` holds for
// the equation it's in, as it does in a LaTeX `$…$`.
const OPTIONS = {
  output: "htmlAndMathml",
  throwOnError: true,
  trust: false,
  strict: "ignore",
  maxSize: 50,
  maxExpand: 1000,
  errorColor: "var(--down)",
};

// KaTeX's CSS, once, with its fonts where build.mjs puts them (markdown/katex/);
// only the woff2s, which every browser the app supports reads. This runs
// from a chunk in markdown/chunks/, or from markdown/editor.js or reader.js
// when dx has bundled the chunks back into them (as `dx serve` does).
const FONTS = new URL(new URL(import.meta.url).pathname.includes("/chunks/") ? "../katex/" : "./katex/", import.meta.url).href;
function addStyles() {
  if (document.getElementById("md-katex-css")) return;
  const style = document.createElement("style");
  style.id = "md-katex-css";
  style.textContent = css
    .replace(/,url\(fonts\/[^)]+\.(?:woff|ttf)\) format\("(?:woff|truetype)"\)/g, "")
    .replaceAll("url(fonts/", `url(${FONTS}`);
  document.head.append(style);
}

// Every one of KaTeX's faces (~300 KB of woff2), loaded before the first
// equation is set, so none goes blank while its font comes (they're
// `font-display: block`) or moves once it has: a `\mathcal` sets as it
// stays, the same as an `x`. Loaded once, as the app starts (editor.js
// `preload`).
let fontsReady = null;
export function ready() {
  if (!fontsReady) {
    addStyles();
    const faces = [...document.fonts].filter((face) => face.family.replace(/["']/g, "").startsWith("KaTeX_"));
    fontsReady = Promise.all(faces.map((face) => face.load().catch(() => {}))).then(() => {});
  }
  return fontsReady;
}

// `tex` set by KaTeX, inline or on its own (`display`), in the span rendered
// Markdown has it in (marked as set, so `typeset` leaves it); null if KaTeX
// can't read it. Its HTML is KaTeX's own: see `typeset`.
export function renderTex(tex, display) {
  let html;
  try {
    html = katex.renderToString(tex, { ...OPTIONS, displayMode: display, macros: {} });
  } catch {
    return null;
  }
  return `<span class="${display ? "md-math md-math-block" : "md-math"}" data-md-math="set">${html}</span>`;
}

// Sets every span in `spans` (`span.md-math`) with KaTeX.
export async function typeset(spans) {
  await ready();
  for (const span of spans) {
    if (!span.isConnected) continue;
    let html;
    try {
      html = katex.renderToString(span.dataset.tex ?? "", {
        ...OPTIONS,
        displayMode: span.classList.contains("md-math-block"),
        macros: {},
      });
    } catch {
      continue;
    }
    // KaTeX's own markup: it escapes the LaTeX's text, and with `trust`
    // off writes no links, pictures or handlers.
    span.innerHTML = html;
  }
}
