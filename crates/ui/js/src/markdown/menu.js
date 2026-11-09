// The Markdown editor's pop-up menus, in the text and in a table's cells:
//   `/`   at a line's start or after a space: commands (headings, lists,
//         a table, an equation, a picture…)
//   `:`   and two letters (`:ta`): emoji; a whole shortcode closed with
//         `:` (`:tada:`) becomes its emoji straight away
//   `@`   put in by /link or /embed: things on the board to link to; by
//         /template: templates, whose text goes in
//   right-click on selected text: formatting
// What each lists and what choosing does come from the app (`store.ask`,
// answered by components/editor/code/menus.rs, from the lists in
// components/editor/); this draws them, follows the typing, and makes
// the edits.
//
// A menu works on a target: the page's text (`docTarget`) or a cell
// (`cellTarget`), each saying where things are and making edits its way.

import { syntaxTree } from "@codemirror/language";

const TRIGGER = { slash: "/", emoji: ":", link: "@", embed: "@", template: "@" };
const TITLE = { slash: "Commands", emoji: "Emoji", link: "Link to", embed: "Embed", template: "Templates", format: "Format" };
// Where `/` and `:` aren't commands: code, equations, addresses.
const LITERAL = new Set(["InlineCode", "FencedCode", "CodeBlock", "CodeText", "InlineMath", "DisplayMath", "URL", "Autolink"]);
const EMOJI_QUERY = /^[a-z0-9_+-]*$/i;

export function createMenus(store) {
  // The open menu: { kind, target, from (the trigger, or the selection's
  // start), to (the selection's end, for formatting), query, token, items,
  // selected, el }.
  let menu = null;
  let token = 0;

  function close() {
    if (!menu) return;
    menu.el?.remove();
    menu = null;
    removeEventListener("resize", turned);
  }

  // The phone turned: what the menu was placed beside has moved, so it
  // goes. Only the width: the keyboard coming up changes the height.
  let width = 0;
  function turned() {
    if (innerWidth !== width) close();
  }

  // Opens `kind` on `target`, its trigger at `from`; for formatting, on
  // `from..to`, at the pointer (`at`).
  function open(kind, target, from, to, at) {
    close();
    menu = { kind, target, from, to: to ?? null, at: at ?? null, query: null, items: [], selected: 0, el: null };
    width = innerWidth;
    addEventListener("resize", turned);
    draw({ title: TITLE[kind], items: [], empty: null });
    if (kind === "format") ask();
    else sync();
  }

  // What's typed after the trigger, or `null` if the menu's done: the
  // cursor's gone back past it, onto another line, or the trigger's gone;
  // for commands, a space typed after it.
  function query() {
    const { kind, target, from } = menu;
    const caret = target.caret();
    if (caret == null || caret <= from || target.slice(from, from + 1) !== TRIGGER[kind]) return null;
    const typed = target.slice(from + 1, caret);
    if (typed.includes("\n")) return null;
    if (kind === "slash" && /\s/.test(typed)) return null;
    if (kind === "emoji" && !EMOJI_QUERY.test(typed.replace(/:$/, ""))) return null;
    return typed;
  }

  // After typing or the cursor moving: the menu follows what's typed.
  function sync() {
    if (!menu || menu.kind === "format") return;
    const typed = query();
    if (typed == null) return close();
    if (typed === menu.query) return;
    menu.query = typed;
    // `:tada:`: straight to its emoji, if it's one.
    if (menu.kind === "emoji" && typed.length > 1 && typed.endsWith(":")) return choose(0);
    ask();
  }

  function place() {
    const { kind, target, from } = menu;
    return kind === "format" ? target.place(from, menu.to) : target.place(from, target.caret());
  }

  function ask() {
    const mine = ++token;
    const { kind } = menu;
    store.ask({ t: "menu", kind, place: place().place }).then((answer) => {
      if (!menu || mine !== token || !answer) return;
      // Nothing it finds: closed, unless it says so (the link picker).
      if (!answer.items.length && !answer.empty) return close();
      menu.items = answer.items;
      menu.selected = 0;
      draw(answer);
    });
  }

  function choose(index) {
    if (!menu) return;
    const { kind, target } = menu;
    const at = place();
    close();
    store.ask({ t: "pick", kind, index, place: at.place }).then((edit) => {
      if (edit) made(target, at, edit);
    });
  }

  // An edit the app worked out, made, and what it opens next.
  function made(target, at, edit) {
    if (!target.apply(at, edit)) return;
    const then = edit.then;
    if (!then) return;
    const pos = at.base + (then.at ?? 0);
    if (["emoji", "link", "embed", "template"].includes(then.kind)) open(then.kind, target, pos);
    else if (then.kind === "picture") store.pickPicture(target.caret());
    else if (then.kind === "grid") store.openGrid(pos);
  }

  // A formatting shortcut on the selection (`letter`: b, i, k or e).
  function shortcut(target, letter) {
    const from = target.selectionFrom();
    const to = target.caret();
    const at = target.place(Math.min(from, to), Math.max(from, to));
    store.ask({ t: "shortcut", letter, place: at.place }).then((edit) => {
      if (edit) target.apply(at, edit);
    });
  }

  // ------------------------------------------------------------- drawing

  function draw(answer) {
    const el = menu.el || document.createElement("div");
    el.className = "le-menu cm-md-menu";
    el.setAttribute("role", "listbox");
    el.setAttribute("aria-label", answer.title);
    el.replaceChildren();
    // Keeps the text focused while choosing.
    el.onmousedown = (e) => e.preventDefault();
    const title = document.createElement("p");
    title.className = "le-menu-title";
    title.textContent = answer.title;
    el.appendChild(title);
    if (answer.empty && !menu.items.length) {
      const empty = document.createElement("p");
      empty.className = "le-menu-empty";
      empty.textContent = answer.empty;
      el.appendChild(empty);
    }
    menu.items.forEach((item, i) => {
      const b = document.createElement("button");
      b.type = "button";
      b.tabIndex = -1;
      b.setAttribute("role", "option");
      b.className = "le-menu-item";
      const label = document.createElement("span");
      label.className = "le-menu-label";
      if (item.emoji) {
        label.classList.add("le-emoji-label");
        const glyph = document.createElement("span");
        glyph.className = "le-emoji";
        glyph.setAttribute("aria-hidden", "true");
        glyph.textContent = item.emoji;
        const name = document.createElement("span");
        name.className = "le-emoji-name";
        name.textContent = item.label;
        label.append(glyph, name);
      } else {
        label.textContent = item.label;
      }
      b.appendChild(label);
      if (item.hint) {
        const hint = document.createElement("span");
        hint.className = "le-menu-hint";
        hint.textContent = item.hint;
        b.appendChild(hint);
      }
      b.addEventListener("click", () => choose(i));
      el.appendChild(b);
    });
    if (!menu.el) {
      menu.el = el;
      document.body.appendChild(el);
    }
    mark();
    // Under the trigger, or at the pointer; kept on screen.
    const spot = menu.at || menu.target.coords(menu.from) || { left: 0, bottom: 0 };
    const box = el.getBoundingClientRect();
    const left = Math.max(8, Math.min(spot.left ?? spot.x, window.innerWidth - box.width - 8));
    let top = (spot.bottom ?? spot.y) + 4;
    if (top + box.height > window.innerHeight - 8) top = Math.max(8, (spot.top ?? spot.y) - box.height - 4);
    el.style.left = `${left}px`;
    el.style.top = `${top}px`;
  }

  function mark() {
    const buttons = menu.el.querySelectorAll(".le-menu-item");
    buttons.forEach((b, i) => {
      b.classList.toggle("le-menu-item-on", i === menu.selected);
      b.setAttribute("aria-selected", String(i === menu.selected));
    });
    buttons[menu.selected]?.scrollIntoView({ block: "nearest" });
  }

  // A key while a menu's open on `target`: the arrows move through it,
  // Enter and Tab choose, Escape closes it. True if it was the menu's.
  function key(target, name) {
    if (!menu || menu.target.id !== target.id) return false;
    const n = menu.items.length;
    if (name === "Escape") close();
    else if (!n) return name === "Enter" || name === "Tab" ? (close(), false) : false;
    else if (name === "ArrowDown") menu.selected = (menu.selected + 1) % n;
    else if (name === "ArrowUp") menu.selected = (menu.selected + n - 1) % n;
    else if (name === "Enter" || name === "Tab") {
      choose(menu.selected);
      return true;
    } else return false;
    if (menu) mark();
    return true;
  }

  // ------------------------------------------------------------ triggers

  // Just typed at the cursor in `target`: a `/` or `:` that opens a menu?
  function typed(target, isLiteral) {
    if (menu) {
      if (menu.target.id === target.id) sync();
      return;
    }
    const caret = target.caret();
    if (caret == null || caret < 1) return;
    const before = target.slice(Math.max(0, caret - 40), caret);
    if (before.endsWith("/")) {
      const prev = before.length > 1 ? before[before.length - 2] : target.lineStart(caret - 1) ? "\n" : "";
      if ((prev === "" || /\s/.test(prev)) && !isLiteral(caret - 1)) open("slash", target, caret - 1);
      return;
    }
    const emoji = /(^|\s)(:[a-z0-9_+-]{2,})$/i.exec(before);
    if (emoji && (emoji[1] || target.lineStart(caret - emoji[2].length)) && !isLiteral(caret - 1)) {
      open("emoji", target, caret - emoji[2].length);
    }
  }

  // The text changed under the menu: its trigger moved with it.
  function map(target, mapPos) {
    if (!menu || menu.target.id !== target.id) return;
    menu.from = mapPos(menu.from);
    if (menu.to != null) menu.to = mapPos(menu.to);
    // Formatting is for the selection it opened on.
    if (menu.kind === "format") close();
  }

  return {
    open,
    close,
    map,
    sync,
    key,
    typed,
    shortcut,
    isOpenOn: (target) => !!menu && menu.target.id === target.id,
  };
}

// ---------------------------------------------------------------- targets

// The paragraphs (lines up to blank ones) around `from..to`, as what a
// choice works on.
function paragraphs(doc, from, to) {
  let a = doc.lineAt(from).number;
  while (a > 1 && doc.line(a - 1).text.trim() && doc.line(a).text.trim()) a--;
  let b = doc.lineAt(to).number;
  while (b < doc.lines && doc.line(b + 1).text.trim() && doc.line(b).text.trim()) b++;
  return { base: doc.line(a).from, end: doc.line(b).to };
}

// The smallest change turning `now` into `next`, as [start, end, insert]
// in `now`: so undo and co-editors see only what changed.
function trim(now, next) {
  let head = 0;
  while (head < now.length && head < next.length && now[head] === next[head]) head++;
  let tail = 0;
  while (tail < now.length - head && tail < next.length - head && now[now.length - 1 - tail] === next[next.length - 1 - tail])
    tail++;
  return [head, now.length - tail, next.slice(head, next.length - tail)];
}

// The page's text.
export function docTarget(view) {
  return {
    id: "doc",
    caret: () => view.state.selection.main.head,
    selectionFrom: () => view.state.selection.main.anchor,
    slice: (a, b) => view.state.doc.sliceString(Math.max(0, a), Math.min(b, view.state.doc.length)),
    lineStart: (pos) => view.state.doc.lineAt(pos).from === pos,
    coords: (pos) => view.coordsAtPos(pos),
    place(from, to) {
      const doc = view.state.doc;
      const { base, end } = paragraphs(doc, from, to);
      return { doc, base, end, place: { text: doc.sliceString(base, end), from: from - base, to: to - base, cell: false } };
    },
    // `edit` (in what `at` sent), made if the text hasn't changed since.
    apply(at, edit) {
      if (view.state.doc !== at.doc) return false;
      const now = at.place.text;
      const next = now.slice(0, edit.start) + edit.insert + now.slice(edit.end);
      const [start, end, insert] = trim(now, next);
      view.dispatch({
        changes: { from: at.base + start, to: at.base + end, insert },
        selection: { anchor: at.base + edit.select[0], head: at.base + edit.select[1] },
        userEvent: "input",
        scrollIntoView: true,
      });
      view.focus();
      return true;
    },
  };
}

export function isLiteralAt(state, pos) {
  for (let node = syntaxTree(state).resolveInner(pos, -1); node; node = node.parent) {
    if (LITERAL.has(node.name)) return true;
  }
  return false;
}

// A cell's Markdown as its text box shows it while it's typed in, and
// back: a line break is `<br>` in the Markdown (a row is one line) and a
// real one in the box.
export const toBox = (markdown) => markdown.replace(/<br\s*\/?>/gi, "\n");
export const fromBox = (text) => text.replace(/\r\n?/g, "\n").replace(/\n/g, "<br>");

// A table's cell in the grid (table.js): its text box, typed in as text.
// Offsets are in the box's text (`toBox`). `retype(text, from, to)` puts
// new box text in and selects `from..to`.
export function cellTarget(el, retype) {
  const box = el._box;
  const text = () => (el._text !== undefined ? toBox(el._text) : box.textContent);
  const node = () => box.firstChild;
  const offset = (end) => {
    const sel = window.getSelection();
    if (!sel.rangeCount || !box.contains(sel.anchorNode)) return null;
    const range = document.createRange();
    range.selectNodeContents(box);
    const point = end ? [sel.focusNode, sel.focusOffset] : [sel.anchorNode, sel.anchorOffset];
    range.setEnd(point[0], point[1]);
    return range.toString().length;
  };
  return {
    id: el,
    caret: () => offset(true),
    selectionFrom: () => offset(false),
    slice: (a, b) => text().slice(Math.max(0, a), b),
    lineStart: (pos) => pos === 0,
    coords(pos) {
      const n = node();
      if (!n || n.nodeType !== 3) return box.getBoundingClientRect();
      const range = document.createRange();
      const at = Math.min(pos, n.length);
      range.setStart(n, at);
      range.setEnd(n, at);
      return range.getBoundingClientRect();
    },
    place(from, to) {
      const now = text();
      return { cell: now, base: 0, place: { text: now, from, to, cell: true } };
    },
    apply(at, edit) {
      if (text() !== at.cell) return false;
      const now = at.cell;
      retype(now.slice(0, edit.start) + edit.insert + now.slice(edit.end), edit.select[0], edit.select[1]);
      return true;
    },
  };
}
