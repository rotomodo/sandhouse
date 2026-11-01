// Mermaid diagrams (```mermaid code blocks), drawn as SVG by
// beautiful-mermaid (MIT, Craft): flowcharts, state, sequence, class, ER
// and XY charts, laid out in the browser with nothing fetched. It's a chunk
// of its own (most of it the ELK layout engine), only loaded once a page
// has a diagram. Diagrams it can't draw (another kind, or a mistake) stay
// as their code, with why.
//
// Whoever wrote the page isn't trusted (wikis can be public), so its SVG is
// cleaned before it goes in the page: nothing that runs script or loads
// anything, and its <style> made to apply to that one diagram only. Its
// colours come from the app's theme (markdown.css: `.md-mermaid`).

import { renderMermaidSVG } from "beautiful-mermaid";

// The diagram kinds it draws, by their first word.
const KINDS = /^(graph|flowchart|statediagram(-v2)?|sequencediagram|classdiagram|erdiagram|xychart(-beta)?)\b/i;

// Drawn diagrams, by source, so redrawing one is free: { svg } or
// { error }. Kept small.
const drawn = new Map();
const MAX_DRAWN = 64;
let seq = 0;

// Whether `info` (a fence's info string) is a diagram's.
export const isMermaid = (info) => /^\s*mermaid\b/i.test(info || "");

// `src`'s diagram as clean SVG markup, or why there isn't one:
// { svg } or { error }.
export function drawMermaid(src) {
  const text = String(src ?? "");
  if (drawn.has(text)) return drawn.get(text);
  let result;
  const first = text.replace(/^\s*(%%.*\n\s*)*/, "").split(/\s/, 1)[0] || "";
  if (!first) result = { error: "This diagram is empty." };
  else if (!KINDS.test(first)) {
    result = {
      error: `"${first}" diagrams can't be drawn here yet: flowcharts, sequence, state, class, ER and XY charts can.`,
    };
  } else {
    try {
      // Colours left to the page (`clean` drops these), so the theme
      // shows through; see markdown.css.
      result = { svg: clean(renderMermaidSVG(text, { bg: "#fff", fg: "#000", transparent: true, padding: 12 })) };
    } catch (err) {
      result = { error: `Couldn't draw this diagram: ${String((err && err.message) || err)}` };
    }
  }
  if (drawn.size >= MAX_DRAWN) drawn.delete(drawn.keys().next().value);
  drawn.set(text, result);
  return result;
}

// What may stay of the SVG: shapes, text, gradients, markers, styles.
const ALLOWED = new Set([
  "svg", "g", "defs", "style", "title", "desc", "path", "rect", "circle", "ellipse", "line", "polyline",
  "polygon", "text", "tspan", "marker", "lineargradient", "radialgradient", "stop", "clippath", "mask", "pattern",
]);

function clean(markup) {
  const parsed = new DOMParser().parseFromString(markup, "image/svg+xml");
  const svg = parsed.documentElement;
  if (!svg || svg.nodeName.toLowerCase() !== "svg" || parsed.querySelector("parsererror")) {
    throw new Error("the drawing came out wrong");
  }
  const scope = `md-mermaid-${++seq}`;
  // Ids made unique to this diagram, and what points at them to match.
  const ids = new Map();
  for (const el of svg.querySelectorAll("[id]")) {
    const id = el.getAttribute("id");
    ids.set(id, `${scope}-${id}`);
    el.setAttribute("id", `${scope}-${id}`);
  }
  const relink = (text) => text.replace(/url\(\s*['"]?#([^'")\s]+)['"]?\s*\)/g, (whole, id) => (ids.has(id) ? `url(#${ids.get(id)})` : "none"));
  const walk = (el) => {
    for (const child of [...el.children]) {
      if (!ALLOWED.has(child.nodeName.toLowerCase())) {
        child.remove();
        continue;
      }
      walk(child);
    }
    for (const attr of [...el.attributes]) {
      const name = attr.name.toLowerCase();
      const value = attr.value;
      if (name.startsWith("on") || name === "href" || name.endsWith(":href") || /javascript:|data:|@import|expression\(/i.test(value)) {
        el.removeAttribute(attr.name);
      } else if (/url\(/i.test(value)) {
        el.setAttribute(attr.name, relink(value));
      }
    }
    if (el.nodeName.toLowerCase() === "style") el.textContent = scopeCss(relink(el.textContent || ""), scope);
  };
  walk(svg);
  // Its own colours and size go; the page's take over.
  svg.removeAttribute("style");
  svg.setAttribute("class", scope);
  svg.setAttribute("role", "img");
  svg.removeAttribute("width");
  svg.removeAttribute("height");
  const box = (svg.getAttribute("viewBox") || "").split(/\s+/).map(Number);
  if (box.length === 4 && box[2] > 0) svg.setAttribute("style", `width: ${Math.ceil(box[2])}px`);
  return new XMLSerializer().serializeToString(svg);
}

// The diagram's CSS, applying only to it: `svg` is the diagram itself,
// anything else is inside it. At-rules (its font imports) go.
function scopeCss(css, scope) {
  const out = [];
  const flat = css
    .replace(/\/\*[\s\S]*?\*\//g, "")
    // `@import url('…;…')`: the address may have semicolons of its own.
    .replace(/@import\s+(url\([^)]*\)|"[^"]*"|'[^']*')[^;{]*;/gi, "")
    .replace(/@[^{;]*;/g, "");
  const rule = /([^{}]+)\{([^{}]*)\}/g;
  for (const [, selectors, body] of flat.matchAll(rule)) {
    if (/^\s*@/.test(selectors) || /[<>]\s*\/?\s*style/i.test(body)) continue;
    const scoped = selectors
      .split(",")
      .map((sel) => sel.trim())
      .filter(Boolean)
      .map((sel) => (/^svg\b/i.test(sel) ? `svg.${scope}${sel.slice(3)}` : `.${scope} ${sel}`))
      .join(", ");
    if (scoped) out.push(`${scoped} {${body}}`);
  }
  return out.join("\n");
}
