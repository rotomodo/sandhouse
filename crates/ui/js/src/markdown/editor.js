// The Markdown editor for pages: CodeMirror 6 with live preview, Obsidian
// style. The text stays Markdown (what's saved and shared with co-editors);
// it's shown styled as it's typed, and the marks that make it (`## `, `**`,
// `[`…`](url)`, `> `) are hidden everywhere but where the cursor is. Typing
// `## ` makes the line a heading there and then.
//
// Equations (`$…$`, `$$…$$`), pictures and links to other things on the
// board (`[](item:…)`) show rendered while the cursor's elsewhere, drawn
// with their line: equations by KaTeX (math.js), the rest by the app's own
// Markdown renderer in Rust, as wasm here (`crates/editor-core`, loaded
// with KaTeX by `preload`), called directly. A task's `[ ]` is a checkbox
// to tick, and in a wiki `[[Page title]]` is a link.
//
// Bundled to crates/ui/assets/markdown/editor.js; the Dioxus UI loads it
// through components/editor/cm_bridge.js and drives it through the handle
// `mountMarkdown` returns.

import {
  Annotation,
  EditorState,
  Compartment,
  Prec,
  StateEffect,
  StateField,
  Transaction,
} from "@codemirror/state";
import {
  Decoration,
  EditorView,
  ViewPlugin,
  WidgetType,
  drawSelection,
  keymap,
  placeholder,
  showTooltip,
} from "@codemirror/view";
import { Language, ParseContext, ensureSyntaxTree, syntaxHighlighting, syntaxTree } from "@codemirror/language";
import { parseCode } from "@lezer/markdown";
import { classHighlighter } from "@lezer/highlight";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { openSearchPanel, search, searchKeymap } from "@codemirror/search";
import { SEARCH_THEME } from "../shared/search.js";
import { markdownKeymap, markdownLanguage } from "@codemirror/lang-markdown";
import { Typing, diffChanges, normalizeNewlines, toChanges } from "../shared/text.js";
import { othersCarets, selectionOf, showCarets, watchSelection } from "../shared/carets.js";
import { TableWidget, applyTableOp, focusCell, readTable } from "./table.js";
import { createMenus, docTarget, isLiteralAt } from "./menu.js";
import { codeLanguages, findLanguage } from "./code.js";
import { FOLLOWS, coarse, follows, followRendered, keepClicks } from "./links.js";
import { typesetWithin } from "./typeset.js";
import { nextNumber, renumber } from "./lists.js";

// ---------------------------------------------------------------- language

const DOLLAR = 36;
const BACKSLASH = 92;
const NEWLINE = 10;
const BRACKET_OPEN = 91;
const BRACKET_CLOSE = 93;
const isSpace = (c) => c === 32 || c === 9 || c === 10 || c === 13 || c === -1;
const isDigit = (c) => c >= 48 && c <= 57;

// Equations, as the app's renderer (pulldown-cmark) reads them: `$$…$$`
// anywhere in a paragraph, lines and all; `$…$` on one line, not opening
// onto a space nor closing after one or before a digit (so "$5 and $10" is
// money).
const MathSyntax = {
  defineNodes: [{ name: "InlineMath" }, { name: "DisplayMath" }, { name: "MathMark" }],
  parseInline: [
    {
      name: "Math",
      parse(cx, next, pos) {
        if (next !== DOLLAR) return -1;
        const display = cx.char(pos + 1) === DOLLAR;
        const open = display ? 2 : 1;
        if (!display && isSpace(cx.char(pos + 1))) return -1;
        for (let i = pos + open; i < cx.end; i++) {
          const c = cx.char(i);
          if (c === BACKSLASH) {
            i++;
            continue;
          }
          if (!display && c === NEWLINE) return -1;
          if (c !== DOLLAR) continue;
          if (display) {
            if (cx.char(i + 1) !== DOLLAR) continue;
            if (i === pos + 2) return -1;
            return cx.addElement(
              cx.elt("DisplayMath", pos, i + 2, [cx.elt("MathMark", pos, pos + 2), cx.elt("MathMark", i, i + 2)]),
            );
          }
          if (i === pos + 1 || isSpace(cx.char(i - 1)) || isDigit(cx.char(i + 1))) return -1;
          return cx.addElement(
            cx.elt("InlineMath", pos, i + 1, [cx.elt("MathMark", pos, pos + 1), cx.elt("MathMark", i, i + 1)]),
          );
        }
        return -1;
      },
    },
  ],
};

// `[[Page title]]` and `[[Page title|other words]]`, on one line.
const WikiSyntax = {
  defineNodes: [{ name: "WikiLink" }, { name: "WikiMark" }],
  parseInline: [
    {
      name: "WikiLink",
      before: "Link",
      parse(cx, next, pos) {
        if (next !== BRACKET_OPEN || cx.char(pos + 1) !== BRACKET_OPEN) return -1;
        for (let i = pos + 2; i < cx.end; i++) {
          const c = cx.char(i);
          if (c === NEWLINE || (c === BRACKET_OPEN && cx.char(i + 1) === BRACKET_OPEN)) return -1;
          if (c === BRACKET_CLOSE && cx.char(i + 1) === BRACKET_CLOSE) {
            if (!cx.slice(pos + 2, i).split("|")[0].trim()) return -1;
            return cx.addElement(
              cx.elt("WikiLink", pos, i + 2, [cx.elt("WikiMark", pos, pos + 2), cx.elt("WikiMark", i, i + 2)]),
            );
          }
        }
        return -1;
      },
    },
  ],
};

// A code block's language, from its fence (```python): parsed inside it,
// for highlighting. All of them are loaded as the app starts (`preload`);
// one needed sooner is fetched then, the block parsed again once it's
// come, as `@codemirror/lang-markdown` does, and the editor counts as
// still drawing meanwhile (`languagesLoading`).
const languagesLoading = new Set();
function codeParser(info) {
  const desc = findLanguage(info);
  if (!desc) return null;
  if (desc.support) return desc.support.language.parser;
  const loading = desc.load();
  languagesLoading.add(loading);
  loading.catch(() => {}).finally(() => languagesLoading.delete(loading));
  return ParseContext.getSkippingParser(loading);
}

// GFM (tables, strikethrough, task lists) and the above, without
// `markdown()`'s HTML, CSS and JavaScript for embedded HTML, which pages
// don't need. Its language data stays markdownLanguage's, so the Markdown
// commands (Enter carrying a list on) know it.
const language = new Language(
  markdownLanguage.data,
  markdownLanguage.parser.configure([MathSyntax, WikiSyntax, parseCode({ codeParser })]),
  [],
  "markdown",
);

// ------------------------------------------------------------------ widgets

class BulletWidget extends WidgetType {
  eq() {
    return true;
  }
  toDOM() {
    const span = document.createElement("span");
    span.className = "cm-md-bullet";
    span.textContent = "•";
    return span;
  }
}

class RuleWidget extends WidgetType {
  eq() {
    return true;
  }
  toDOM() {
    const span = document.createElement("span");
    span.className = "cm-md-rule";
    return span;
  }
}

// A task's checkbox, in place of `- [ ]`; ticking it writes the `x`.
class CheckWidget extends WidgetType {
  constructor(checked) {
    super();
    this.checked = checked;
  }
  eq(other) {
    return other.checked === this.checked;
  }
  toDOM(view) {
    const box = document.createElement("input");
    box.type = "checkbox";
    box.className = "cm-md-check";
    box.checked = this.checked;
    box.setAttribute("aria-label", this.checked ? "Done" : "To do");
    box.addEventListener("mousedown", (event) => event.preventDefault());
    box.addEventListener("click", (event) => {
      event.preventDefault();
      if (view.state.readOnly) return;
      // Where its `[ ]` is now: just after the widget's start.
      const at = view.posAtDOM(box);
      const marker = view.state.doc.sliceString(at, at + 40).indexOf("[");
      if (marker < 0) return;
      const pos = at + marker + 1;
      view.dispatch({ changes: { from: pos, to: pos + 1, insert: this.checked ? " " : "x" }, userEvent: "input" });
    });
    return box;
  }
  ignoreEvent() {
    return true;
  }
}

// Pictures' sizes in pixels, for those whose Markdown doesn't give them
// (`![name|800x600](…)`, as uploads now do): noted on this device the first
// time each loads, so it keeps its place from then on rather than moving
// the text when it comes. Kept for the newest `MAX_SIZES`.
const SIZES_KEY = "sh-picture-sizes";
const MAX_SIZES = 500;
let sizes = null;
function pictureSizes() {
  if (!sizes) {
    sizes = new Map();
    try {
      for (const [src, w, h] of JSON.parse(localStorage.getItem(SIZES_KEY) || "[]")) sizes.set(src, [w, h]);
    } catch {}
  }
  return sizes;
}
function notePictureSize(src, w, h) {
  const known = pictureSizes();
  known.delete(src);
  known.set(src, [w, h]);
  while (known.size > MAX_SIZES) known.delete(known.keys().next().value);
  try {
    localStorage.setItem(SIZES_KEY, JSON.stringify([...known].map(([s, [kw, kh]]) => [s, kw, kh])));
  } catch {}
}
// Each picture in `el` without a size: given the one noted, or noted once
// it loads.
function sizePictures(el) {
  for (const img of el.querySelectorAll("img:not([width])")) {
    const src = img.getAttribute("src");
    if (!src) continue;
    const known = pictureSizes().get(src);
    if (known) {
      img.width = known[0];
      img.height = known[1];
    } else {
      img.addEventListener("load", () => notePictureSize(src, img.naturalWidth, img.naturalHeight), { once: true });
    }
  }
}

// A piece of Markdown as the app's renderer has it: a picture, a
// link to something on the board. A link in it follows as any link showing
// as one does (links.js); any other click puts the cursor in it, which
// shows its Markdown to change.
class RenderedWidget extends WidgetType {
  constructor(html, block, store) {
    super();
    this.html = html;
    this.block = block;
    this.store = store;
  }
  eq(other) {
    return other.html === this.html && other.block === this.block;
  }
  toDOM(view) {
    const el = document.createElement(this.block ? "div" : "span");
    el.className = `${this.block ? "cm-md-render cm-md-render-block" : "cm-md-render"} ${FOLLOWS}`;
    // Made safe by the app's renderer, as on a page being read.
    el.innerHTML = this.html;
    sizePictures(el);
    // An equation, set by KaTeX as on a page being read; its height may
    // change.
    typesetWithin(el, () => view.requestMeasure());
    el.addEventListener("mousedown", (event) => {
      event.preventDefault();
      if (followRendered(event, this.store)) return;
      const at = view.posAtDOM(el);
      view.dispatch({ selection: { anchor: Math.min(at + 1, view.state.doc.length) } });
      view.focus();
    });
    return el;
  }
  ignoreEvent() {
    return true;
  }
}

// WebKit (the desktop apps' web views, Safari) moves an inline equation
// along when something's typed before it on its line, but doesn't draw it
// there: what's typed shows under it until the line is drawn again.
// KaTeX's positioned insides are the ones left behind, so on each change
// the equations on the lines it touched are laid out afresh (taken out and
// put straight back, within one frame: nothing flickers). CodeMirror
// ignores changes inside a widget.
const webkit = /AppleWebKit/.test(navigator.userAgent) && !/Chrom(e|ium)\/|Edg\//.test(navigator.userAgent);
const redrawMath = ViewPlugin.fromClass(
  class {
    update(update) {
      if (!update.docChanged) return;
      const lines = new Set();
      update.changes.iterChangedRanges((_fromA, _toA, from, to) => {
        const doc = update.state.doc;
        for (let pos = from; pos <= to; ) {
          const line = doc.lineAt(pos);
          lines.add(line.from);
          pos = line.to + 1;
        }
      });
      update.view.requestMeasure({
        read: () => null,
        write: (_, view) => {
          for (const from of lines) {
            if (from > view.state.doc.length) continue;
            const { node } = view.domAtPos(from);
            const line = (node instanceof Element ? node : node.parentElement)?.closest(".cm-line");
            for (const math of line?.querySelectorAll(".cm-md-render .katex") ?? []) {
              math.style.display = "none";
              void math.offsetWidth;
              math.style.display = "";
            }
          }
        },
      });
    }
  },
);

// KaTeX (math.js), with its fonts: loaded before the editor draws any
// equation, so each one is drawn set, at once, never in another font
// first. `preload` has it loaded before any editor opens; an editor that
// opens sooner shows its equations' LaTeX until it's in.
let math = null;
let mathLoading = null;
function loadMath() {
  return (mathLoading ||= import("./math.js").then(async (mod) => {
    await mod.ready();
    math = mod;
  }));
}

// Equations set, by their source (`$…$` or `$$…$$`): the same one on
// another line or page isn't set again. Null for one KaTeX can't read.
const mathSet = new Map();
function setMath(src, display) {
  if (!mathSet.has(src)) {
    const tex = display ? src.slice(2, -2) : src.slice(1, -1);
    mathSet.set(src, math.renderTex(tex, display));
    if (mathSet.size > MAX_RENDERED) mathSet.delete(mathSet.keys().next().value);
  }
  return mathSet.get(src);
}

// The editor's Rust (`crates/editor-core`, wasm beside this file in
// core/): its pictures, links to other things and table changes, answered
// in the same call. Loaded once, as KaTeX is.
let core = null;
let coreLoading = null;
function loadCore() {
  return (coreLoading ||= (async () => {
    const dir = new URL("./core/", import.meta.url);
    const mod = await import(new URL("ant_editor_core.js", dir).href);
    await mod.default({ module_or_path: new URL("ant_editor_core_bg.wasm", dir) });
    core = mod;
  })());
}

// Has everything the editor draws with loaded and kept, so every editor
// opened is drawn whole at once, whatever's in it: its Rust and KaTeX with
// all its fonts first (most pages need them), then the diagram drawer and
// every code language. The app calls it soon after it starts.
export function preload() {
  const first = Promise.all([loadMath().catch(() => {}), loadCore().catch(() => {})]);
  return first.then(() =>
    Promise.all([loadMermaid().catch(() => {}), ...codeLanguages.map((desc) => desc.load().catch(() => {}))]),
  );
}

// Whether something an editor's drawing needs is still loading (only before
// `preload`'s done): it shows once it isn't, so never drawn one way and then
// another.
const stillLoading = () =>
  (coreLoading && !core) || (mathLoading && !math) || (mermaidLoading && !mermaid) || languagesLoading.size > 0;

// A Mermaid diagram, drawn (mermaid.js) in place of its code block; or, if
// it can't be, its code and why. Clicking it puts the cursor in it, which
// shows the code to change. Each one's drawn once (mermaid.js keeps them).
let mermaid = null;
let mermaidLoading = null;
function loadMermaid() {
  return (mermaidLoading ||= import("./mermaid.js").then((mod) => {
    mermaid = mod;
  }));
}

class MermaidWidget extends WidgetType {
  constructor(src) {
    super();
    this.src = src;
  }
  eq(other) {
    return other.src === this.src;
  }
  toDOM(view) {
    const el = document.createElement("div");
    el.className = "cm-md-render cm-md-render-block md-mermaid";
    const { svg, error } = mermaid.drawMermaid(this.src);
    if (svg) {
      // Cleaned by mermaid.js: nothing in it runs or loads anything.
      el.innerHTML = svg;
    } else {
      const pre = document.createElement("pre");
      pre.className = "cm-md-mermaid-source";
      pre.textContent = this.src;
      const why = document.createElement("div");
      why.className = "md-mermaid-failed";
      why.textContent = error;
      el.append(pre, why);
    }
    el.addEventListener("mousedown", (event) => {
      event.preventDefault();
      const at = view.posAtDOM(el);
      view.dispatch({ selection: { anchor: Math.min(at, view.state.doc.length) } });
      view.focus();
    });
    return el;
  }
  ignoreEvent() {
    return true;
  }
}

// ---------------------------------------------------------------- preview

// Whether the editor has focus: without it, everything shows rendered.
const setFocus = StateEffect.define();
// Something the decorations depend on changed: rendered HTML came in, or
// the wiki's pages.
const refresh = StateEffect.define();

const focused = StateField.define({
  create: () => false,
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(setFocus)) value = effect.value;
    return value;
  },
});

const hide = Decoration.replace({});
const bullet = Decoration.replace({ widget: new BulletWidget() });
const rule = Decoration.replace({ widget: new RuleWidget() });
const mark = (cls) => Decoration.mark({ class: cls });
const line = (cls) => Decoration.line({ class: cls });
const INLINE = {
  Emphasis: mark("cm-md-em"),
  StrongEmphasis: mark("cm-md-strong"),
  Strikethrough: mark("cm-md-strike"),
  InlineCode: mark("cm-md-code"),
};
const MARKS = new Set(["EmphasisMark", "StrikethroughMark", "CodeMark"]);
const LINK = mark("cm-md-link");
// A link showing as one (the cursor not in it): a click follows it.
const LIVE_LINK = mark("cm-md-link cm-md-live");
const MISSING = mark("cm-md-missing");
const URL_TEXT = mark("cm-md-url");
const DIM = mark("cm-md-mark");
const MATH_SOURCE = mark("cm-md-math");
const DONE = mark("cm-md-done");

// The wiki key for a page title, as `models::wiki::title_key` has it.
const titleKey = (title) => title.trim().toLowerCase();

// What the cursor is in, so its marks show: any selection touching the
// range, or the lines it's on, while the editor has focus.
function cursorAt(state) {
  if (!state.field(focused)) return { touches: () => false, onLines: () => false };
  const ranges = state.selection.ranges;
  const doc = state.doc;
  const lines = ranges.map((r) => [doc.lineAt(r.from).number, doc.lineAt(r.to).number]);
  return {
    touches: (from, to) => ranges.some((r) => r.from <= to && r.to >= from),
    onLines: (from, to) => {
      const a = doc.lineAt(from).number;
      const b = doc.lineAt(to).number;
      return lines.some(([x, y]) => x <= b && y >= a);
    },
  };
}

function decorate(state, store) {
  const doc = state.doc;
  const at = cursorAt(state);
  const ranges = [];
  // Replacing ranges may not overlap: each starts past the last one's end.
  let replacedTo = -1;
  const replace = (from, to, deco) => {
    if (from >= to || from < replacedTo) return false;
    ranges.push(deco.range(from, to));
    replacedTo = to;
    return true;
  };
  const eachLine = (from, to, deco) => {
    for (let pos = from; pos <= to; ) {
      const l = doc.lineAt(pos);
      ranges.push(deco.range(l.from));
      pos = l.to + 1;
    }
  };
  // `from..to` shown as `html`: on a line of its own (`block`), as a
  // block.
  const shown = (from, to, html, block) => {
    const whole = block && from === doc.lineAt(from).from && to === doc.lineAt(to).to;
    const deco = Decoration.replace({ widget: new RenderedWidget(html, whole, store), block: whole });
    return replace(from, to, deco);
  };
  // `from..to` shown as the app's renderer has `src` (its Rust, here); as
  // itself until that's loaded, or with the cursor in it.
  const rendered = (from, to, src, block) => {
    const html = store.rendered(src);
    return html != null && shown(from, to, html, block);
  };
  // An equation, set by KaTeX here and now, once it's loaded.
  const equation = (from, to, src, display) => {
    if (!math) {
      loadMath().then(() => store.redraw?.()).catch(() => {});
      return false;
    }
    const html = setMath(src, display);
    return html != null && shown(from, to, html, display);
  };

  syntaxTree(state).iterate({
    enter(node) {
      const name = node.name;
      const heading = /^(ATX|Setext)Heading(\d)$/.exec(name);
      if (heading) {
        eachLine(node.from, node.to, line(`cm-md-h cm-md-h${heading[2]}`));
        return;
      }
      if (name === "HeaderMark") {
        const parent = node.node.parent;
        if (parent && /^ATXHeading/.test(parent.name) && !at.onLines(node.from, node.to)) {
          // `## ` (the space too), and a closing `##` the same way.
          const after = doc.sliceString(node.to, node.to + 1) === " " ? 1 : 0;
          replace(node.from, node.to + after, hide);
        } else {
          ranges.push(DIM.range(node.from, node.to));
        }
        return;
      }
      if (INLINE[name]) {
        if (node.to > node.from) ranges.push(INLINE[name].range(node.from, node.to));
        return;
      }
      if (MARKS.has(name)) {
        const parent = node.node.parent;
        // A code block's fences are lines of their own: dimmed, not hidden.
        if (parent && parent.name === "FencedCode") ranges.push(DIM.range(node.from, node.to));
        else if (parent && at.touches(parent.from, parent.to)) ranges.push(DIM.range(node.from, node.to));
        else replace(node.from, node.to, hide);
        return;
      }
      if (name === "InlineMath" || name === "DisplayMath") {
        const display = name === "DisplayMath";
        const touched = display ? at.onLines(node.from, node.to) : at.touches(node.from, node.to);
        if (touched || !equation(node.from, node.to, doc.sliceString(node.from, node.to), display)) {
          ranges.push(MATH_SOURCE.range(node.from, node.to));
        }
        return false;
      }
      if (name === "Image") {
        if (!at.touches(node.from, node.to)) rendered(node.from, node.to, doc.sliceString(node.from, node.to), false);
        return false;
      }
      if (name === "Link") {
        const url = node.node.getChild("URL");
        // A link to something on the board: its title, as the app has it.
        if (url && doc.sliceString(url.from, url.to).startsWith("item:")) {
          if (!at.touches(node.from, node.to) && rendered(node.from, node.to, doc.sliceString(node.from, node.to), false)) {
            return false;
          }
        }
        linkPreview(node.node, at, ranges, replace);
        return false;
      }
      if (name === "WikiLink") {
        wikiPreview(node.node, doc, at, ranges, replace, store);
        return false;
      }
      if (name === "URL" || name === "Autolink") {
        ranges.push((at.touches(node.from, node.to) ? LINK : LIVE_LINK).range(node.from, node.to));
        return false;
      }
      if (name === "Blockquote") {
        eachLine(node.from, node.to, line("cm-md-quote"));
        return;
      }
      if (name === "QuoteMark") {
        if (at.onLines(node.from, node.to)) ranges.push(DIM.range(node.from, node.to));
        else {
          const after = doc.sliceString(node.to, node.to + 1) === " " ? 1 : 0;
          replace(node.from, node.to + after, hide);
        }
        return;
      }
      if (name === "ListMark") {
        const item = node.node.parent;
        const task = node.node.nextSibling;
        const marker = task && task.name === "Task" ? task.getChild("TaskMarker") : null;
        // `- [ ] ` as a checkbox, unless the cursor's in that part.
        if (marker) {
          const checked = /x/i.test(doc.sliceString(marker.from, marker.to));
          if (checked) ranges.push(DONE.range(marker.to, task.to));
          if (!at.touches(node.from, marker.to)) {
            const after = doc.sliceString(marker.to, marker.to + 1) === " " ? 1 : 0;
            replace(node.from, marker.to + after, Decoration.replace({ widget: new CheckWidget(checked) }));
            return;
          }
        }
        const bulleted = item?.parent?.name === "BulletList";
        if (bulleted && !at.touches(node.from, node.to)) replace(node.from, node.to, bullet);
        else ranges.push(mark("cm-md-listmark").range(node.from, node.to));
        return;
      }
      if (name === "FencedCode" && mermaidBlock(node.node, doc, at, replace, store)) return false;
      if (name === "FencedCode" || name === "CodeBlock") {
        eachLine(node.from, node.to, line("cm-md-codeblock"));
        return;
      }
      // The code itself: its own language's tree, highlighted as it is.
      if (name === "CodeText") return false;
      if (name === "CodeInfo") {
        ranges.push(DIM.range(node.from, node.to));
        return;
      }
      if (name === "HorizontalRule") {
        if (at.onLines(node.from, node.to)) ranges.push(DIM.range(node.from, node.to));
        else replace(node.from, node.to, rule);
        return;
      }
      if (name === "Table") {
        // A grid, unless the cursor's in its Markdown (typed by hand, or
        // "Edit as Markdown"), or it isn't one the grid can show.
        const first = doc.lineAt(node.from);
        const last = doc.lineAt(node.to);
        const table = !at.onLines(node.from, node.to) && !lazyTable(state, first) && readTable(doc, first.from, last.to);
        if (!table || !replace(first.from, last.to, Decoration.replace({ widget: new TableWidget(table, store), block: true }))) {
          eachLine(node.from, node.to, line("cm-md-table"));
        }
        return false;
      }
    },
  });
  return Decoration.set(ranges, true);
}

// A ```mermaid block, not nested in anything and the cursor not in it:
// drawn, once mermaid.js is here (`preload`; sent for if it isn't yet).
function mermaidBlock(block, doc, at, replace, store) {
  const info = block.getChild("CodeInfo");
  if (!info || !/^mermaid$/i.test(doc.sliceString(info.from, info.to))) return false;
  const first = doc.lineAt(block.from);
  const last = doc.lineAt(block.to);
  if (block.from !== first.from || block.to !== last.to || at.onLines(block.from, block.to)) return false;
  if (!mermaid) {
    loadMermaid().then(() => store.redraw?.()).catch(() => {});
    return false;
  }
  const code = block.getChild("CodeText");
  const src = code ? doc.sliceString(code.from, code.to) : "";
  return replace(first.from, last.to, Decoration.replace({ widget: new MermaidWidget(src), block: true }));
}

// A table right under a list item or a quote, no blank line between: the
// app's renderer (pulldown-cmark) reads it as more of that item's text,
// not a table, so it isn't shown as a grid.
function lazyTable(state, first) {
  if (first.number === 1) return false;
  const prev = state.doc.line(first.number - 1);
  if (!prev.text.trim()) return false;
  for (let node = syntaxTree(state).resolveInner(prev.to, -1); node; node = node.parent) {
    if (node.name === "ListItem" || node.name === "Blockquote") return true;
  }
  return false;
}

// `[text](url "title")`: the text styled as a link, and the rest hidden
// unless the cursor's in it.
function linkPreview(link, at, ranges, replace) {
  const marks = [];
  let url = null;
  for (let child = link.firstChild; child; child = child.nextSibling) {
    if (child.name === "LinkMark") marks.push(child);
    if (child.name === "URL") url = child;
  }
  // Only `[text](url)`: a reference link (`[text][ref]`, `[text]`) is just
  // text to the app's renderer, and so is one still being typed.
  if (marks.length < 2 || !url) return;
  const open = marks[0];
  const close = marks[1];
  const touched = at.touches(link.from, link.to);
  if (close.from > open.to) ranges.push((touched ? LINK : LIVE_LINK).range(open.to, close.from));
  if (touched) {
    ranges.push(DIM.range(open.from, open.to));
    ranges.push(DIM.range(close.from, link.to));
    if (url) ranges.push(URL_TEXT.range(url.from, url.to));
  } else {
    replace(open.from, open.to, hide);
    replace(close.from, link.to, hide);
  }
}

// `[[Page title|words]]` in a wiki: the words (or the title) as a link, or
// marked missing if no page has that title; the brackets and title hidden
// unless the cursor's in it. Outside wikis it's just text.
function wikiPreview(link, doc, at, ranges, replace, store) {
  const pages = store.wiki;
  if (!pages) return;
  const inner = doc.sliceString(link.from + 2, link.to - 2);
  const pipe = inner.indexOf("|");
  const target = pipe < 0 ? inner : inner.slice(0, pipe);
  const labelFrom = pipe < 0 ? link.from + 2 : link.from + 2 + pipe + 1;
  const found = pages.has(titleKey(target));
  const touched = at.touches(link.from, link.to);
  const look = !found ? MISSING : touched ? LINK : LIVE_LINK;
  if (link.to - 2 > labelFrom) ranges.push(look.range(labelFrom, link.to - 2));
  if (touched) {
    ranges.push(DIM.range(link.from, labelFrom));
    ranges.push(DIM.range(link.to - 2, link.to));
  } else {
    replace(link.from, labelFrom, hide);
    replace(link.to - 2, link.to, hide);
  }
}

function previewField(store) {
  return StateField.define({
    create: (state) => decorate(state, store),
    update(decorations, tr) {
      const changed =
        tr.docChanged ||
        tr.selection ||
        tr.effects.some((e) => e.is(setFocus) || e.is(refresh)) ||
        syntaxTree(tr.startState) !== syntaxTree(tr.state);
      return changed ? decorate(tr.state, store) : decorations;
    },
    provide: (field) => EditorView.decorations.from(field),
  });
}

// A touch screen (the iOS app, a phone's browser): there a tap on a link
// puts the cursor in it, and a card offers to open it (`linkCard`).
// The link at `pos`, if there's one that goes somewhere: its range, where
// it goes, and what to call it. `[text](url)`, a bare or `<…>` address, a
// wiki's `[[Page]]` (not one to a page nobody's written), and a link to
// something on the board (`[](item:…)`), which goes where the app's
// rendering of it does.
export function linkAt(state, pos, store) {
  const doc = state.doc;
  for (const side of [1, -1]) {
    for (let node = syntaxTree(state).resolveInner(pos, side); node; node = node.parent) {
      const name = node.name;
      if (name === "Image") break;
      if (name === "Link") return markdownLink(node, doc, store);
      if (name === "WikiLink") {
        if (!store.wiki) break;
        const inner = doc.sliceString(node.from + 2, node.to - 2);
        const pipe = inner.indexOf("|");
        const title = (pipe < 0 ? inner : inner.slice(0, pipe)).trim();
        const href = store.wiki.get(titleKey(title));
        if (!href) break;
        const label = (pipe < 0 ? "" : inner.slice(pipe + 1).trim()) || title;
        return { from: node.from, to: node.to, href, label, web: false };
      }
      if (name === "Autolink" || (name === "URL" && node.parent?.name !== "Link" && node.parent?.name !== "Image")) {
        const url = name === "URL" ? node : node.getChild("URL");
        if (!url) break;
        const text = doc.sliceString(url.from, url.to);
        const href = /^www\./i.test(text) ? `https://${text}` : text;
        return { from: node.from, to: node.to, href, label: text, web: true };
      }
    }
  }
  return null;
}

function markdownLink(link, doc, store) {
  const marks = [];
  let url = null;
  for (let child = link.firstChild; child; child = child.nextSibling) {
    if (child.name === "LinkMark") marks.push(child);
    if (child.name === "URL") url = child;
  }
  // As `linkPreview`: only a whole `[text](url)` is a link.
  if (marks.length < 2 || !url) return null;
  let href = doc.sliceString(url.from, url.to).replace(/^<|>$/g, "");
  let label = doc.sliceString(marks[0].to, marks[1].from).trim();
  let web = true;
  if (href.startsWith("item:")) {
    const html = store.rendered(doc.sliceString(link.from, link.to));
    if (html == null) return null;
    const box = document.createElement("template");
    box.innerHTML = html;
    const a = box.content.querySelector("a");
    href = a?.getAttribute("href") || "";
    label = label || a?.textContent.trim() || "";
    web = false;
  }
  return href ? { from: link.from, to: link.to, href, label: label || href, web } : null;
}

// A click on a link in the text follows it by the rule in links.js. A link
// shows as one where its text is drawn live (`.cm-md-live`): the link's own
// text, not the space beside it at the line's end, and not one being
// edited.
function openLinks(store) {
  return EditorView.domEventHandlers({
    mousedown(event, view) {
      if (!follows(event, !!event.target.closest?.(".cm-md-live"), view.state.readOnly)) return false;
      const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
      if (pos == null) return false;
      const link = linkAt(view.state, pos, store);
      if (!link) return false;
      event.preventDefault();
      store.open(link.href);
      return true;
    },
  });
}

// On a touch screen, the cursor in a link (a tap on it): a card under it
// with where it goes and an Open button, as Google Docs has. Typing, or
// the cursor leaving the link, puts it away.
function linkCard(store) {
  return StateField.define({
    create: () => null,
    update(card, tr) {
      if (tr.docChanged) return null;
      if (!tr.selection && !tr.effects.some((e) => e.is(setFocus))) return card;
      const { state } = tr;
      const range = state.selection.main;
      if (!range.empty || !state.field(focused) || !coarse()) return null;
      const link = linkAt(state, range.head, store);
      if (!link) return null;
      return { pos: link.from, end: link.to, above: false, create: () => cardDom(link, store) };
    },
    provide: (field) => showTooltip.from(field),
  });
}

function cardDom(link, store) {
  const dom = document.createElement("div");
  dom.className = "cm-md-card";
  const text = document.createElement("span");
  text.className = "cm-md-card-text";
  // Where a web link goes; a page's or a board item's name.
  text.textContent = link.web ? link.href : link.label;
  const open = document.createElement("button");
  open.type = "button";
  open.className = "cm-md-card-open";
  open.textContent = "Open";
  // Opened as the finger lifts, before the tap's mousedown would take focus
  // from the text (and so put the card away first). `click` is for
  // VoiceOver and keyboards.
  let opened = false;
  const go = () => {
    if (opened) return;
    // Once per tap: pointerup and click both come.
    opened = true;
    setTimeout(() => (opened = false), 500);
    store.open(link.href);
  };
  open.addEventListener("pointerup", go);
  open.addEventListener("click", go);
  open.addEventListener("mousedown", (event) => event.preventDefault());
  dom.append(text, open);
  return { dom };
}

// ------------------------------------------------------------------- lists

// A list item's start: its indent, its marker (`-`, `*`, `+`, `1.`, `1)`),
// and a task's box.
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])( +\[[ xX]\])?( +|$)/;

// Enter at the end of a list item: the next item, its marker the same
// (the next number, `renumberLists` counting on the ones after it; a
// fresh box for a task). On an item with nothing in it, a nested one
// steps out a level, and an outer one ends the list, a blank line after
// it so what's typed next isn't part of its last item. Elsewhere, the
// Markdown keymap's.
function listEnter(view) {
  const { state } = view;
  const range = state.selection.main;
  if (!range.empty || state.readOnly) return false;
  const line = state.doc.lineAt(range.head);
  if (range.head !== line.to) return false;
  const found = ITEM.exec(line.text);
  if (!found || isLiteralAt(state, line.from)) return false;
  const [whole, indent, marker, box] = found;
  if (!line.text.slice(whole.length).trim()) {
    const outer = indent && outerItem(state, line, indent.length);
    if (outer) {
      const insert = `${outer[1]}${outer[2]}${box ? " [ ]" : ""} `;
      view.dispatch({
        changes: { from: line.from, to: line.to, insert },
        selection: { anchor: line.from + insert.length },
        userEvent: "input",
      });
    } else {
      view.dispatch({
        changes: { from: line.from, to: line.to, insert: "\n" },
        selection: { anchor: line.from + 1 },
        scrollIntoView: true,
        userEvent: "input",
      });
    }
    return true;
  }
  const number = /^\d+/.exec(marker);
  const next = number ? `${nextNumber(state.doc, line.number)}${marker.slice(number[0].length)}` : marker;
  const insert = `\n${indent}${next}${box ? " [ ]" : ""} `;
  view.dispatch({
    changes: { from: range.head, insert },
    selection: { anchor: range.head + insert.length },
    scrollIntoView: true,
    userEvent: "input",
  });
  return true;
}

// Typing, deleting or pasting that adds or takes out lines renumbers the
// numbered lists it touched (lists.js), in the same step, so one Undo
// takes both back. Not others' changes, which come renumbered.
const renumberLists = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || tr.annotation(external)) return tr;
  if (!["input", "delete", "move"].some((event) => tr.isUserEvent(event))) return tr;
  const edits = renumber(tr.startState.doc, tr.newDoc, tr.changes, (pos) => isLiteralAt(tr.state, pos));
  return edits.length ? [tr, { changes: edits, sequential: true }] : tr;
});

// ------------------------------------------------------------------ tables

// Typing on the empty line right under a table: in Markdown, any line
// there is one more row of it, so it would leave the grid as Markdown, a
// row on the page too. A blank line goes in first, in the same step, so
// what's typed starts a paragraph under the table. A line typed starting
// with `|` is a row, and stays one.
const tableGap = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || tr.annotation(external) || !tr.isUserEvent("input")) return tr;
  const { doc } = tr.startState;
  const gaps = [];
  tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
    const text = inserted.toString();
    if (fromA !== toA || !text.trim() || /^\s*\|/.test(text)) return;
    const line = doc.lineAt(fromA);
    if (line.text.trim() || !endsTable(tr.startState, line.number - 1)) return;
    gaps.push(tr.changes.mapPos(line.from, -1));
  });
  return gaps.length ? [tr, { changes: gaps.map((from) => ({ from, insert: "\n" })), sequential: true }] : tr;
});

// Whether line `n` is a table's last.
function endsTable(state, n) {
  if (n < 1) return false;
  const line = state.doc.line(n);
  if (!line.text.trim()) return false;
  for (let node = syntaxTree(state).resolveInner(line.to, -1); node; node = node.parent) {
    if (node.name === "Table") return state.doc.lineAt(node.to).number === n;
  }
  return false;
}

// The item above `line` that it's nested in: the nearest indented less
// than `width`, as `ITEM` found it; none past a blank line.
function outerItem(state, line, width) {
  for (let n = line.number - 1; n >= 1; n--) {
    const text = state.doc.line(n).text;
    if (!text.trim()) return null;
    const found = ITEM.exec(text);
    if (found && found[1].length < width) return found;
  }
  return null;
}

// ------------------------------------------------------------------ quotes

// A line's quote mark, one level of it (`> `, or `>` alone).
const QUOTE_MARK = /^ {0,3}> ?/;

// Backspace just after a line's quote mark, under more of the quote: the
// line steps out of it, after a blank line. Just taking the mark off
// leaves it a lazy continuation (Markdown's rule that a plain line right
// under a quote is more of it), so it would stay quoted, here and on the
// page, and Enter would put the mark back. Elsewhere, the Markdown
// keymap's (taking one level of marks off).
export function quoteBackspace(view) {
  const { state } = view;
  const range = state.selection.main;
  if (!range.empty || state.readOnly) return false;
  const line = state.doc.lineAt(range.head);
  const found = QUOTE_MARK.exec(line.text);
  if (!found || range.head !== line.from + found[0].length || line.number === 1) return false;
  // Nested (`> > `): taking one level off leaves it quoted anyway.
  if (line.text.slice(found[0].length).startsWith(">")) return false;
  const prev = state.doc.line(line.number - 1);
  if (!prev.text.trim() || !inQuote(state, prev.to) || isLiteralAt(state, line.from)) return false;
  view.dispatch({
    changes: { from: line.from, to: range.head, insert: "\n" },
    selection: { anchor: line.from + 1 },
    scrollIntoView: true,
    userEvent: "delete.backward",
  });
  return true;
}

function inQuote(state, pos) {
  for (let node = syntaxTree(state).resolveInner(pos, -1); node; node = node.parent) {
    if (node.name === "Blockquote") return true;
  }
  return false;
}

// ------------------------------------------------------------- code blocks

// A fence line: its indent, its fence (``` or ~~~, three or more), and the
// rest (a language, say).
const FENCE = /^( {0,3})(`{3,}|~{3,})(.*)$/;

// The fenced code block `pos` is in, if any.
function fencedCodeAt(state, pos, side) {
  for (let node = syntaxTree(state).resolveInner(pos, side); node; node = node.parent) {
    if (node.name === "FencedCode") return node;
  }
  return null;
}

// Whether a code block has its closing fence (its opening one is a
// CodeMark too).
const isClosed = (block) => block.getChildren("CodeMark").length > 1;

// Enter at the end of a block's opening fence (```python) with no closing
// one yet: the closing fence goes in below, the cursor on the empty line
// between. Left open, everything after it would be code.
export function fenceEnter(view) {
  const { state } = view;
  const range = state.selection.main;
  if (!range.empty || state.readOnly) return false;
  const line = state.doc.lineAt(range.head);
  if (range.head !== line.to) return false;
  const found = FENCE.exec(line.text);
  // A backtick fence's language can't have a backtick in it.
  if (!found || (found[2][0] === "`" && found[3].includes("`"))) return false;
  const block = fencedCodeAt(state, line.from, 1);
  if (!block || block.from !== line.from || isClosed(block)) return false;
  const [, indent, fence] = found;
  const inside = `\n${indent}`;
  view.dispatch({
    changes: { from: range.head, insert: `${inside}${inside}${fence}` },
    selection: { anchor: range.head + inside.length },
    scrollIntoView: true,
    userEvent: "input",
  });
  return true;
}

// Down on a code block's last row with nothing after it (the end of the
// text): a new line below the block, the cursor on it, closing the block
// first if it's still open. Otherwise there'd be no way out of it but
// typing past its fence.
export function codeExit(view) {
  const { state } = view;
  const range = state.selection.main;
  if (!range.empty) return false;
  const line = state.doc.lineAt(range.head);
  if (line.number !== state.doc.lines) return false;
  const block = fencedCodeAt(state, range.head, -1) || fencedCodeAt(state, line.from, 1);
  if (!block) return false;
  // A long line wraps: down goes to its next row first.
  const here = view.coordsAtPos(range.head);
  const end = view.coordsAtPos(line.to);
  if (here && end && end.top >= here.bottom) return false;
  if (state.readOnly) return false;
  let insert = "\n";
  if (!isClosed(block)) {
    const found = FENCE.exec(state.doc.lineAt(block.from).text);
    const fence = found ? `${found[1]}${found[2]}` : "```";
    insert = `${line.text.trim() ? "\n" : ""}${fence}\n`;
  }
  view.dispatch({
    changes: { from: line.to, insert },
    selection: { anchor: line.to + insert.length },
    scrollIntoView: true,
    userEvent: "input",
  });
  return true;
}

// --------------------------------------------------------- hanging indents

// A list item that wraps carries on under its text, not under its marker,
// as on the page being read. Each list line gets a hanging indent as wide as
// what's before its text (indent, marker, checkbox), measured on screen: the
// font isn't monospaced, and the bullet and checkbox are widgets. The
// indent leaves the line's first row where it was, so measuring again finds
// the same widths.
const LIST_LEAD = /^[ \t]*(?:(?:[-*+]|\d{1,9}[.)])(?:[ \t]+\[[ xX]\])?(?:[ \t]+|$))?/;

const setHangs = StateEffect.define();

// The visible lines in a list, each with where its text starts.
function listLines(view) {
  const { state } = view;
  const tree = syntaxTree(state);
  const lines = [];
  for (const { from, to } of view.visibleRanges) {
    for (let pos = from; pos <= to; ) {
      const line = state.doc.lineAt(pos);
      pos = line.to + 1;
      const lead = LIST_LEAD.exec(line.text)[0].length;
      if (lead > 0 && lead < line.length && inListText(tree, line.from + lead)) {
        lines.push({ from: line.from, text: line.from + lead });
      }
    }
  }
  return lines;
}

function inListText(tree, pos) {
  for (let node = tree.resolveInner(pos, 1); node; node = node.parent) {
    if (node.name === "ListItem") return true;
    if (node.name === "FencedCode" || node.name === "CodeBlock" || node.name === "Table") return false;
  }
  return false;
}

const hangingIndents = ViewPlugin.fromClass(
  class {
    constructor(view) {
      this.decorations = Decoration.none;
      this.shown = "";
      this.gone = false;
      this.measure(view);
    }
    update(update) {
      for (const tr of update.transactions) {
        for (const effect of tr.effects) if (effect.is(setHangs)) this.decorations = effect.value;
      }
      if (update.docChanged) this.decorations = this.decorations.map(update.changes);
      // The cursor shows or hides markers, which changes their widths.
      if (update.docChanged || update.viewportChanged || update.selectionSet || update.geometryChanged) {
        this.measure(update.view);
      }
    }
    measure(view) {
      view.requestMeasure({
        key: this,
        read: (v) => {
          const hangs = [];
          for (const { from, text } of listLines(v)) {
            const start = v.coordsAtPos(from, 1);
            const end = v.coordsAtPos(text, 1);
            const px = start && end ? Math.round(end.left - start.left) : 0;
            if (px > 0) hangs.push({ from, px });
          }
          return hangs;
        },
        // Decorations can't change while the view's being measured: they
        // go in with a transaction of their own, once it's done.
        write: (hangs, v) => {
          const shown = hangs.map(({ from, px }) => `${from}:${px}`).join(",");
          if (shown === this.shown) return;
          this.shown = shown;
          const set = Decoration.set(
            hangs.map(({ from, px }) =>
              Decoration.line({ class: "cm-md-hang", attributes: { style: `--hang: ${px}px` } }).range(from),
            ),
          );
          queueMicrotask(() => {
            if (!this.gone) v.dispatch({ effects: setHangs.of(set) });
          });
        },
      });
    }
    destroy() {
      this.gone = true;
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

// ------------------------------------------------------------------- theme

// Ctrl+F (Cmd+F on a Mac) finds in the text, all of it, read only or not:
// the browser's own find only sees what CodeMirror has drawn, the lines on
// screen and near it. Caught for the whole page, as a read-only editor never
// has focus: it goes to the editor that has it, or else the first one
// showing, unless you're typing somewhere else. Shift+Ctrl+F is left alone.
const openViews = new Set();
let findInstalled = false;
function installFind() {
  if (findInstalled) return;
  findInstalled = true;
  addEventListener(
    "keydown",
    (event) => {
      if (!(event.ctrlKey || event.metaKey) || event.shiftKey || event.altKey || event.key.toLowerCase() !== "f") return;
      const active = document.activeElement;
      const inField = active && active.matches?.("input, textarea, select, [contenteditable='true']");
      let view = [...openViews].find((v) => v.hasFocus || v.dom.contains(active));
      if (!view && inField) return;
      view ||= [...openViews].find((v) => v.dom.isConnected && v.dom.getClientRects().length);
      if (!view) return;
      event.preventDefault();
      openSearchPanel(view);
    },
    true,
  );
}

const theme = EditorView.theme({
  ...SEARCH_THEME,
  // Its size is the app's (editor.css).
  "&": { color: "var(--text)", backgroundColor: "transparent" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "inherit", lineHeight: "1.6", overflow: "visible" },
  ".cm-content": { padding: "0", caretColor: "var(--text)", minHeight: "160px" },
  ".cm-line": { padding: "0" },
  ".cm-cursor": { borderLeftColor: "var(--text)" },
  // See-through: it's drawn over the text (editor.css). CodeMirror's own,
  // opaque, picks light or dark and is more specific than this, hence
  // `!important`.
  ".cm-selectionLayer .cm-selectionBackground": {
    background: "color-mix(in srgb, var(--accent) 28%, transparent) !important",
  },
  // In widgets (tables, rendered pieces), which have the browser's.
  "::selection": { backgroundColor: "color-mix(in srgb, var(--accent) 22%, transparent)" },
  ".cm-placeholder": { color: "var(--placeholder)" },
});

// ------------------------------------------------------------------- mount

const external = Annotation.define();

// Pieces of Markdown rendered (pictures; equations are in `mathSet`), by
// source: kept for every editor this page opens, so going back to a page,
// or to one with the same pieces, doesn't render them again. Links to
// other things depend on who's reading (their titles), so each editor
// keeps those itself (`mountMarkdown`'s `own`). The oldest go past
// `MAX_RENDERED`.
const MAX_RENDERED = 2000;
const rendered = new Map();
function keep(key, html) {
  rendered.delete(key);
  rendered.set(key, html);
  if (rendered.size > MAX_RENDERED) rendered.delete(rendered.keys().next().value);
}

// Mounts the editor in `parent`. Options:
//   text         the Markdown to start with
//   readOnly     whether it can be changed
//   placeholder  what an empty page says
//   wiki         [[titleKey, href], …] for a wiki's `[[links]]`; null
//                outside wikis
//   onChanges(changes)  what was typed since the last, a moment after
//                   typing pauses (and on blur), as [from, to, insert]
//                   each (shared/text.js `Typing`): never what the app put
//                   in (applyChanges, setText)
//   onBlur()        focus left the editor
//   onSelection()   the selection moved, or focus came or went (at most
//                   every 100 ms): `selection()` says where it is
//   items        its links to other things, as the app has them looked
//                up (`markdown::ItemLinks`); null, as their words. Later
//                ones with setItems
//   onOpen(href)    a link to follow (Ctrl/Cmd+click); not `#anchor`s,
//                   which go to their heading here
//   anchors      the headings' anchors, in order (`models::wiki::headings`):
//                what `#anchor` links and `goto` go to
//   ops          [[slug, label], …]: the table menu
//   onAsk(msg)      a question for the app about a menu (menu.js), with a
//                   `seq` to answer with answer(seq, value)
//   onPicture()     `/image` chose: open the file box; the picture comes
//                   with insertPicture
// Returns { isSettled, settled, getText, hasTyping, flush, applyChanges, setText, setReadOnly, setItems,
// setWiki, setAnchors, goto, answer, insertPicture, focusStart, focus, selection, setCarets, destroy }.
// `parent.shGoto(anchor)` is `goto`, for the reader's "On this page".
export function mountMarkdown(parent, options = {}) {
  let onChanges = options.onChanges || null;
  let onBlur = options.onBlur || null;
  let onOpen = options.onOpen || null;
  let onAsk = options.onAsk || null;
  let onPicture = options.onPicture || null;
  const selection = watchSelection(() => options.onSelection?.());
  // Questions for the app, by seq, until it answers.
  const answers = new Map();
  let nextSeq = 0;
  // Where `/image`'s picture goes, kept in place as the text changes.
  let pictureAt = null;
  let timer = null;
  const typing = new Typing(external);
  let destroyed = false;
  let view = null;

  // Its pieces' renderer, with its links to other things; and those links,
  // rendered (pictures go in `rendered`, shared).
  const own = new Map();
  let pieces = null;
  let items = options.items ?? null;
  const renderer = () => {
    if (!pieces && core) {
      pieces = new core.Pieces();
      pieces.setItems(items == null ? null : JSON.stringify(items));
    }
    return pieces;
  };
  const store = {
    wiki: toWiki(options.wiki),
    // Bumped on each redraw (links' titles or the wiki changed), for the
    // grids' cells to render again.
    version: 0,
    // The grids on screen, by where their table starts.
    tables: new Map(),
    ops: Array.isArray(options.ops) ? options.ops : [],
    // A change to a table (table.js), made at once: its new Markdown and
    // the cell to go to.
    tableOp(request) {
      if (!core || destroyed) return;
      const { src, op, row, col, to } = request;
      const done = core.tableOp(src, op, row, col, to ?? undefined);
      if (done == null) return;
      const [markdown, toRow, toCol] = JSON.parse(done);
      applyTableOp(view, store, request, markdown, toRow, toCol);
    },
    // A table as its Markdown: the cursor into it, which shows it so.
    asMarkdown(from) {
      view.dispatch({ selection: { anchor: from } });
      view.focus();
    },
    // `src` as HTML, now; null only until the editor's Rust has loaded
    // (an editor opened before `preload` was done), drawn again then.
    rendered(src) {
      const linked = src.includes("item:");
      const kept = linked ? own.get(src) : rendered.get(src);
      if (kept != null) return kept;
      const by = renderer();
      if (!by) {
        loadCore().then(() => store.redraw?.()).catch(() => {});
        return null;
      }
      const html = by.render(src);
      if (linked) own.set(src, html);
      else keep(src, html);
      return html;
    },
    ask(msg) {
      return new Promise((resolve) => {
        if (!onAsk) return resolve(null);
        const seq = ++nextSeq;
        answers.set(seq, resolve);
        onAsk({ ...msg, seq });
      });
    },
    pickPicture(at) {
      pictureAt = at;
      if (onPicture) onPicture();
    },
    // A table a command just made: opened at its first cell, the cursor
    // put past it (on a line made for it, if there's none) so it shows as
    // a grid.
    openGrid(from) {
      const doc = view.state.doc;
      let line = doc.lineAt(from);
      while (line.number < doc.lines && doc.line(line.number + 1).text.trimStart().startsWith("|")) {
        line = doc.line(line.number + 1);
      }
      if (line.number === doc.lines) {
        view.dispatch({ changes: { from: line.to, insert: "\n" }, selection: { anchor: line.to + 1 } });
      } else {
        view.dispatch({ selection: { anchor: line.to + 1 } });
      }
      requestAnimationFrame(() => {
        const wrap = store.tables.get(from);
        if (wrap) focusCell(wrap, 0, 0);
      });
    },
    readOnly() {
      return !!view && view.state.readOnly;
    },
    anchors: Array.isArray(options.anchors) ? options.anchors : [],
    open(href) {
      if (!href) return;
      if (href.startsWith("#")) {
        goto(decodeURIComponent(href.slice(1)));
        return;
      }
      if (/^[a-z][a-z0-9+.-]*:/i.test(href) && !href.startsWith(location.origin)) {
        window.open(href, "_blank", "noopener");
      } else if (onOpen) {
        onOpen(href);
      }
    },
  };
  // Scrolls the heading with `anchor` (one of `store.anchors`) to the top,
  // clear of what's sticky up there (the CSS `--wr-sticky` in a reader):
  // the nth heading in the text, as Rust counted them. Off screen it isn't
  // in the page, so this rather than its element's own scrolling.
  function goto(anchor) {
    if (destroyed || !view) return false;
    const n = store.anchors.indexOf(anchor);
    if (n < 0) return false;
    const tree = ensureSyntaxTree(view.state, view.state.doc.length, 200) || syntaxTree(view.state);
    let seen = 0;
    let at = -1;
    tree.iterate({
      enter(node) {
        if (at >= 0) return false;
        if (/^(ATXHeading|SetextHeading)\d$/.test(node.name)) {
          if (seen++ === n) at = node.from;
          return false;
        }
      },
    });
    if (at < 0) return false;
    const probe = document.createElement("div");
    probe.style.cssText = "position:absolute;visibility:hidden;height:var(--wr-sticky, 16px)";
    parent.appendChild(probe);
    const sticky = probe.offsetHeight;
    probe.remove();
    view.dispatch({ effects: EditorView.scrollIntoView(at, { y: "start", yMargin: sticky }) });
    return true;
  }
  parent.shGoto = goto;
  const menus = createMenus(store);
  store.menus = menus;
  let docT = null;
  const doc = () => (docT ||= docTarget(view));
  const menuKey = (name) => () => menus.key(doc(), name);
  const shortcut = (letter) => (v) => {
    if (v.state.readOnly) return false;
    menus.shortcut(doc(), letter);
    return true;
  };
  const redraw = () => {
    if (destroyed) return;
    store.version++;
    if (view) view.dispatch({ effects: refresh.of(null) });
  };
  store.redraw = redraw;
  // From the line next to a grid, the arrow keys go into it.
  const intoGrid = (down) => (v) => {
    const { state } = v;
    const range = state.selection.main;
    if (!range.empty) return false;
    const line = state.doc.lineAt(range.head);
    for (const wrap of store.tables.values()) {
      const table = wrap._grid?.table;
      if (!table) continue;
      if (down && line.to + 1 === table.from) {
        focusCell(wrap, 0, 0);
        return true;
      }
      if (!down && line.from - 1 === table.to) {
        focusCell(wrap, table.rows.length - 1, 0);
        return true;
      }
    }
    return false;
  };

  const flush = () => {
    if (timer) clearTimeout(timer);
    timer = null;
    if (!typing.waiting) return;
    const changes = typing.take();
    if (onChanges) onChanges(changes);
  };
  const schedule = () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(flush, 120);
  };

  const readOnly = new Compartment();
  const state = EditorState.create({
    doc: normalizeNewlines(options.text || ""),
    extensions: [
      history(),
      drawSelection(),
      EditorView.lineWrapping,
      language,
      // Code blocks' highlighting: tok-* classes, coloured by the app
      // (markdown.css) as on a page being read.
      syntaxHighlighting(classHighlighter),
      focused,
      EditorView.focusChangeEffect.of((_, focusing) => setFocus.of(focusing)),
      previewField(store),
      openLinks(store),
      linkCard(store),
      placeholder(options.placeholder || ""),
      readOnly.of([EditorState.readOnly.of(!!options.readOnly), EditorView.editable.of(!options.readOnly)]),
      // An open menu has the keys it needs first.
      Prec.highest(
        keymap.of(["ArrowDown", "ArrowUp", "Enter", "Tab", "Escape"].map((key) => ({ key, run: menuKey(key) }))),
      ),
      Prec.high(
        keymap.of([
          { key: "Mod-b", run: shortcut("b") },
          { key: "Mod-i", run: shortcut("i") },
          { key: "Mod-k", run: shortcut("k") },
          { key: "Mod-e", run: shortcut("e") },
          { key: "Enter", run: listEnter },
          { key: "Enter", run: fenceEnter },
          { key: "Backspace", run: quoteBackspace },
          // Left to what's around it (a flash card's Ctrl+Enter saves),
          // with what's just been typed sent first.
          { key: "Mod-Enter", run: () => (flush(), true) },
          { key: "ArrowDown", run: intoGrid(true) },
          { key: "ArrowDown", run: codeExit },
          { key: "ArrowUp", run: intoGrid(false) },
          {
            key: "Escape",
            run: (v) => {
              v.contentDOM.blur();
              return true;
            },
          },
          ...markdownKeymap,
        ]),
      ),
      search({ top: true }),
      keymap.of([...defaultKeymap, ...historyKeymap, ...searchKeymap, indentWithTab]),
      renumberLists,
      hangingIndents,
      webkit ? redrawMath : [],
      othersCarets,
      selection.extension,
      tableGap,
      theme,
      EditorView.updateListener.of((update) => {
        if (update.docChanged && pictureAt != null) pictureAt = update.changes.mapPos(pictureAt, 1);
        // Menus follow the typing; `/` and `:` open them.
        if (update.docChanged || update.selectionSet) {
          if (update.docChanged) menus.map(doc(), (pos) => update.changes.mapPos(pos, 1));
          if (update.transactions.some((tr) => tr.isUserEvent("input.type"))) {
            menus.typed(doc(), (pos) => isLiteralAt(update.state, pos));
          } else if (menus.isOpenOn(doc())) {
            menus.sync();
          }
        }
        if (!update.docChanged) return;
        typing.note(update);
        if (typing.waiting) schedule();
      }),
      EditorView.domEventHandlers({
        blur: () => {
          if (menus.isOpenOn(doc())) menus.close();
          flush();
          if (onBlur) onBlur();
          return false;
        },
        // Right-click on selected text: formatting.
        contextmenu: (event, v) => {
          const sel = v.state.selection.main;
          if (sel.empty || v.state.readOnly) return false;
          const pos = v.posAtCoords({ x: event.clientX, y: event.clientY });
          if (pos == null || pos < sel.from || pos > sel.to) return false;
          event.preventDefault();
          menus.open("format", doc(), sel.from, sel.to, { x: event.clientX, y: event.clientY });
          return true;
        },
      }),
    ],
  });

  view = new EditorView({ state, parent });
  keepClicks(view.dom);
  openViews.add(view);
  installFind();

  const handle = {
    // Whether it's drawn as it'll stay: what it draws with is in, which
    // `preload` has seen to unless it opened very soon after the app.
    // Links whose titles are still coming from the server don't count:
    // they show their own words meanwhile.
    isSettled() {
      return destroyed || !stillLoading();
    },
    // Resolves once it's settled (`isSettled`), or after `ms` at most.
    settled(ms) {
      const until = performance.now() + ms;
      return new Promise((resolve) => {
        const check = () => (handle.isSettled() || performance.now() >= until ? resolve() : setTimeout(check, 16));
        check();
      });
    },
    getText() {
      return view.state.doc.toString();
    },
    // Whether there's typing waiting to go out (`flush` sends it).
    hasTyping() {
      return typing.waiting;
    },
    flush() {
      if (!destroyed) flush();
    },
    // Takes in the app's changes (others' edits), unless there's typing
    // waiting: false then, and nothing changes.
    applyChanges(list) {
      if (destroyed || typing.waiting) return false;
      view.dispatch({
        changes: toChanges(list),
        annotations: [external.of(true), Transaction.remote.of(true), Transaction.addToHistory.of(false)],
      });
      return true;
    },
    // Starts over from `text` (shown as the smallest change from what's
    // there, so the cursor keeps its place): typing not sent is dropped.
    setText(text) {
      if (destroyed) return;
      if (timer) clearTimeout(timer);
      timer = null;
      typing.drop();
      const changes = diffChanges(view.state.doc.toString(), normalizeNewlines(String(text ?? "")));
      if (!changes.length) return;
      view.dispatch({
        changes,
        annotations: [external.of(true), Transaction.remote.of(true), Transaction.addToHistory.of(false)],
      });
    },
    setReadOnly(ro) {
      if (destroyed) return;
      view.dispatch({
        effects: readOnly.reconfigure([EditorState.readOnly.of(!!ro), EditorView.editable.of(!ro)]),
      });
      // Grids and checkboxes, made again to match.
      redraw();
    },
    setAnchors(list) {
      store.anchors = Array.isArray(list) ? list : [];
    },
    goto,
    // Its links to other things, as the app has them looked up now
    // (`markdown::ItemLinks`, or null: as their words): they're drawn again.
    setItems(list) {
      if (destroyed) return;
      items = list ?? null;
      pieces?.setItems(items == null ? null : JSON.stringify(items));
      own.clear();
      redraw();
    },
    // What the app answered to question `seq`.
    answer(seq, value) {
      const resolve = answers.get(seq);
      answers.delete(seq);
      if (resolve && !destroyed) resolve(value ?? null);
    },
    // `/image`'s picture, uploaded: in a paragraph of its own where the
    // command was (after the paragraph it was in), the cursor after it.
    insertPicture(markdown) {
      if (destroyed || !markdown) return;
      const doc = view.state.doc;
      const at = Math.min(pictureAt ?? doc.length, doc.length);
      pictureAt = null;
      let line = doc.lineAt(at);
      if (!line.text.trim()) {
        const insert = `${markdown}\n`;
        view.dispatch({ changes: { from: line.from, to: line.to, insert }, selection: { anchor: line.from + insert.length } });
      } else {
        while (line.number < doc.lines && doc.line(line.number + 1).text.trim()) line = doc.line(line.number + 1);
        const insert = `\n\n${markdown}\n`;
        view.dispatch({ changes: { from: line.to, insert }, selection: { anchor: line.to + insert.length } });
      }
      view.focus();
    },
    setWiki(wiki) {
      if (destroyed) return;
      store.wiki = toWiki(wiki);
      redraw();
    },
    focusStart() {
      if (destroyed) return;
      view.dispatch({ selection: { anchor: 0 }, scrollIntoView: true });
      view.focus();
    },
    focus() {
      if (!destroyed) view.focus();
    },
    // Where the selection is, [anchor, head] in UTF-16 units; null when
    // the editor doesn't have focus.
    selection() {
      return destroyed ? null : selectionOf(view);
    },
    // Others' carets: { anchor, head, name, color } each, in the text as
    // it reads now (shared/carets.js).
    setCarets(list) {
      if (!destroyed) showCarets(view, list);
    },
    destroy() {
      if (destroyed) return;
      flush();
      destroyed = true;
      selection.stop();
      onChanges = onBlur = onOpen = onAsk = onPicture = null;
      pieces?.free();
      pieces = null;
      if (parent.shGoto === goto) delete parent.shGoto;
      menus.close();
      answers.clear();
      openViews.delete(view);
      view.destroy();
    },
  };
  return handle;
}

function toWiki(list) {
  return Array.isArray(list) ? new Map(list.map(([key, href]) => [String(key), String(href)])) : null;
}
