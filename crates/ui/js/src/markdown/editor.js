// The Markdown editor for pages: CodeMirror 6 with live preview, Obsidian
// style. The text stays Markdown (what's saved and shared with co-editors);
// it's shown styled as it's typed, and the marks that make it (`## `, `**`,
// `[`…`](url)`, `> `) are hidden everywhere but where the cursor is. Typing
// `## ` makes the line a heading there and then.
// Bundled to crates/ui/assets/markdown/editor.js; the Dioxus UI loads it
// through components/editor/cm_bridge.js and drives it through the handle
// `mountMarkdown` returns.

import { Annotation, EditorSelection, EditorState, Compartment, Prec, Transaction } from "@codemirror/state";
import { Decoration, EditorView, ViewPlugin, WidgetType, drawSelection, keymap, placeholder } from "@codemirror/view";
import { LanguageSupport, syntaxTree } from "@codemirror/language";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { markdownKeymap, markdownLanguage } from "@codemirror/lang-markdown";
import { diffChanges, normalizeNewlines } from "../shared/text.js";

// ------------------------------------------------------------ live preview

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
const URL_TEXT = mark("cm-md-url");
const DIM = mark("cm-md-mark");

// What the cursor is in, so its marks show: any selection touching the
// range, or the lines it's on, while the editor has focus.
function cursorAt(view) {
  if (!view.hasFocus) return { touches: () => false, onLines: () => false };
  const ranges = view.state.selection.ranges;
  const doc = view.state.doc;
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

function decorate(view) {
  const { state } = view;
  const doc = state.doc;
  const at = cursorAt(view);
  const ranges = [];
  // Replacing ranges may not overlap (each starts past the last one's
  // end), nor, from a plugin, take in a line break.
  let replacedTo = -1;
  const replace = (from, to, deco) => {
    if (from >= to || from < replacedTo || doc.sliceString(from, to).includes("\n")) return;
    ranges.push(deco.range(from, to));
    replacedTo = to;
  };
  const eachLine = (from, to, deco) => {
    for (let pos = from; pos <= to; ) {
      const l = doc.lineAt(pos);
      ranges.push(deco.range(l.from));
      pos = l.to + 1;
    }
  };

  for (const { from, to } of view.visibleRanges) {
    syntaxTree(state).iterate({
      from,
      to,
      enter(node) {
        const name = node.name;
        const heading = /^(ATX|Setext)Heading(\d)$/.exec(name);
        if (heading) {
          eachLine(node.from, node.to, line(`cm-md-h cm-md-h${heading[2]}`));
          return;
        }
        if (name === "HeaderMark") {
          const parent = node.node.parent;
          if (parent && /^ATXHeading/.test(parent.name)) {
            // `## ` (the space too), unless the cursor's on the line. A
            // closing `##` goes the same way.
            if (!at.onLines(node.from, node.to)) {
              const after = doc.sliceString(node.to, node.to + 1) === " " ? 1 : 0;
              replace(node.from, node.to + after, hide);
            } else {
              ranges.push(DIM.range(node.from, node.to));
            }
          } else {
            // A setext heading's underline.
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
          if (parent && parent.name === "FencedCode") {
            ranges.push(DIM.range(node.from, node.to));
            return;
          }
          if (parent && at.touches(parent.from, parent.to)) ranges.push(DIM.range(node.from, node.to));
          else replace(node.from, node.to, hide);
          return;
        }
        if (name === "Link") {
          linkPreview(node.node, doc, at, ranges, replace);
          return false;
        }
        if (name === "URL" || name === "Autolink") {
          ranges.push(LINK.range(node.from, node.to));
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
          const list = node.node.parent?.parent;
          const bulleted = list && list.name === "BulletList";
          if (bulleted && !at.touches(node.from, node.to)) replace(node.from, node.to, bullet);
          else ranges.push(mark("cm-md-listmark").range(node.from, node.to));
          return;
        }
        if (name === "FencedCode" || name === "CodeBlock") {
          eachLine(node.from, node.to, line("cm-md-codeblock"));
          return;
        }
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
          eachLine(node.from, node.to, line("cm-md-table"));
          return false;
        }
      },
    });
  }
  return Decoration.set(ranges, true);
}

// `[text](url "title")`: the text styled as a link, and the rest hidden
// unless the cursor's in it.
function linkPreview(link, doc, at, ranges, replace) {
  const marks = [];
  let url = null;
  for (let child = link.firstChild; child; child = child.nextSibling) {
    if (child.name === "LinkMark") marks.push(child);
    if (child.name === "URL") url = child;
  }
  // A reference link, or one being typed: leave it be.
  if (marks.length < 2) return;
  const open = marks[0];
  const close = marks[1];
  if (close.from > open.to) ranges.push(LINK.range(open.to, close.from));
  if (at.touches(link.from, link.to)) {
    ranges.push(DIM.range(open.from, open.to));
    ranges.push(DIM.range(close.from, link.to));
    if (url) ranges.push(URL_TEXT.range(url.from, url.to));
  } else {
    replace(open.from, open.to, hide);
    replace(close.from, link.to, hide);
  }
}

const livePreview = ViewPlugin.fromClass(
  class {
    constructor(view) {
      this.decorations = decorate(view);
    }
    update(update) {
      if (update.docChanged || update.viewportChanged || update.selectionSet || update.focusChanged ||
        syntaxTree(update.startState) !== syntaxTree(update.state)) {
        this.decorations = decorate(update.view);
      }
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

// Ctrl+click (Cmd on a Mac) on a link opens it, in a new tab.
const openLinks = EditorView.domEventHandlers({
  mousedown(event, view) {
    if (!(event.ctrlKey || event.metaKey) || event.button !== 0) return false;
    const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
    if (pos == null) return false;
    for (let node = syntaxTree(view.state).resolveInner(pos, 1); node; node = node.parent) {
      let href = null;
      if (node.name === "Link") href = node.getChild("URL");
      else if (node.name === "URL" || node.name === "Autolink") href = node;
      if (href) {
        const text = view.state.doc.sliceString(href.from, href.to).replace(/^<|>$/g, "");
        window.open(text, "_blank", "noopener");
        event.preventDefault();
        return true;
      }
    }
    return false;
  },
});

// ---------------------------------------------------------------- commands

// Puts `mark` around the selection, or takes it off if it's there already;
// with nothing selected, puts a pair in to type between.
function toggleMark(mark) {
  return (view) => {
    const { state } = view;
    const n = mark.length;
    view.dispatch(
      state.changeByRange((range) => {
        const before = state.sliceDoc(range.from - n, range.from);
        const after = state.sliceDoc(range.to, range.to + n);
        if (before === mark && after === mark) {
          return {
            changes: [
              { from: range.from - n, to: range.from },
              { from: range.to, to: range.to + n },
            ],
            range: EditorSelection.range(range.from - n, range.to - n),
          };
        }
        return {
          changes: [
            { from: range.from, insert: mark },
            { from: range.to, insert: mark },
          ],
          range: EditorSelection.range(range.from + n, range.to + n),
        };
      }),
      { userEvent: "input" },
    );
    return true;
  };
}

// ------------------------------------------------------------------- theme

const theme = EditorView.theme({
  "&": { color: "var(--text)", backgroundColor: "transparent", fontSize: "15px" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "inherit", lineHeight: "1.6", overflow: "visible" },
  ".cm-content": { padding: "0", caretColor: "var(--text)", minHeight: "160px" },
  ".cm-line": { padding: "0" },
  ".cm-cursor": { borderLeftColor: "var(--text)" },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": {
    backgroundColor: "color-mix(in srgb, var(--accent) 22%, transparent)",
  },
  ".cm-placeholder": { color: "var(--placeholder)" },
});

// ------------------------------------------------------------------- mount

const external = Annotation.define();

// Mounts the editor in `parent`. Options:
//   text         the Markdown to start with
//   readOnly     whether it can be changed
//   placeholder  what an empty page says
//   onChange(text)  the whole text, a moment after typing pauses (and on
//                   blur): what the user typed, never what setText put in
//   onBlur()        focus left the editor
// Returns { getText, setText, setReadOnly, focusStart, focus, destroy }.
export function mountMarkdown(parent, options = {}) {
  let onChange = options.onChange || null;
  let onBlur = options.onBlur || null;
  let timer = null;
  let pending = false;
  let destroyed = false;

  const flush = () => {
    if (timer) clearTimeout(timer);
    timer = null;
    if (!pending) return;
    pending = false;
    if (onChange) onChange(view.state.doc.toString());
  };
  const schedule = () => {
    pending = true;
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
      // GFM (tables, strikethrough, task lists), without `markdown()`'s
      // HTML, CSS and JavaScript for embedded HTML, which pages don't need.
      new LanguageSupport(markdownLanguage),
      livePreview,
      openLinks,
      placeholder(options.placeholder || ""),
      readOnly.of([EditorState.readOnly.of(!!options.readOnly), EditorView.editable.of(!options.readOnly)]),
      Prec.high(
        keymap.of([
          { key: "Mod-b", run: toggleMark("**") },
          { key: "Mod-i", run: toggleMark("*") },
          { key: "Mod-e", run: toggleMark("`") },
          {
            key: "Escape",
            run: (view) => {
              view.contentDOM.blur();
              return true;
            },
          },
          ...markdownKeymap,
        ]),
      ),
      keymap.of([...defaultKeymap, ...historyKeymap, indentWithTab]),
      theme,
      EditorView.updateListener.of((update) => {
        if (!update.docChanged) return;
        if (update.transactions.some((tr) => tr.docChanged && !tr.annotation(external))) schedule();
      }),
      EditorView.domEventHandlers({
        blur: () => {
          flush();
          if (onBlur) onBlur();
          return false;
        },
      }),
    ],
  });

  const view = new EditorView({ state, parent });

  return {
    getText() {
      return view.state.doc.toString();
    },
    // Shows `text` as the smallest change from what's there, so the cursor
    // keeps its place. Typing still waiting to go out goes first.
    setText(text) {
      if (destroyed) return;
      flush();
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
    },
    focusStart() {
      if (destroyed) return;
      view.dispatch({ selection: { anchor: 0 }, scrollIntoView: true });
      view.focus();
    },
    focus() {
      if (!destroyed) view.focus();
    },
    destroy() {
      if (destroyed) return;
      flush();
      destroyed = true;
      onChange = onBlur = null;
      view.destroy();
    },
  };
}
