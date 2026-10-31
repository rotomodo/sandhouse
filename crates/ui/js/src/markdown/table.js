// Tables in the Markdown editor: a grid in place of their Markdown, edited
// like a sheet. Typing in a cell changes just that cell's text in the
// Markdown; Tab, Enter and the arrows move between cells; each column's ▾
// (or right-clicking a cell) has the rest, done by the app on the table's
// Markdown (`store.tableOp`) the way the old editor did (`table.rs`):
// sorting, rows and columns added, moved or deleted, a checkbox column.
// A row's handle drags it elsewhere; the +s add a column or a row.
//
// A cell's text is its inline Markdown, shown rendered (by the app) until
// it's clicked into. A cell that's just `[ ]` or `[x]` is a checkbox.

import { WidgetType } from "@codemirror/view";
import { undo, redo } from "@codemirror/commands";
import { cellTarget } from "./menu.js";

// --------------------------------------------------------------- reading

// A row's cells, as the app reads them (`table.rs`'s `cells`): after the
// leading `|`, split at each `|` but `\|`; the last cell may go without
// its `|`. Each with where its text sits (between its pipes) and the text,
// trimmed and with `\|` as `|`. `null` if the line doesn't start with `|`.
function rowCells(text, base) {
  const lead = text.length - text.trimStart().length;
  if (text[lead] !== "|") return null;
  const cells = [];
  let start = lead + 1;
  for (let i = start; i < text.length; i++) {
    if (text[i] === "\\" && text[i + 1] === "|") {
      i++;
      continue;
    }
    if (text[i] === "|") {
      cells.push(cell(text, base, start, i));
      start = i + 1;
    }
  }
  if (text.slice(start).trim()) cells.push(cell(text, base, start, text.length));
  return cells;
}

function cell(text, base, from, to) {
  return { from: base + from, to: base + to, text: text.slice(from, to).trim().replace(/\\\|/g, "|") };
}

function alignOf(cell) {
  const t = cell.trim();
  const dashes = t.replace(/^:/, "").replace(/:$/, "");
  if (!dashes || !/^-+$/.test(dashes)) return null;
  if (t.startsWith(":") && t.endsWith(":")) return "center";
  if (t.startsWith(":")) return "left";
  if (t.endsWith(":")) return "right";
  return "";
}

// The table between `from` and `to` (whole lines), as a grid: its rows of
// cells (the header first; short rows padded with cells that aren't in
// the Markdown yet, `from` null) and each column's alignment. `null` if
// it isn't one the grid can show, which stays as text.
export function readTable(doc, from, to) {
  const rows = [];
  let align = null;
  for (let pos = from; pos <= to; ) {
    const line = doc.lineAt(pos);
    const cells = rowCells(line.text, line.from);
    if (!cells) return null;
    if (align === null && rows.length === 1) {
      align = cells.map((c) => alignOf(doc.sliceString(c.from, c.to)));
      if (align.some((a) => a === null)) return null;
    } else {
      rows.push({ from: line.from, to: line.to, cells });
    }
    pos = line.to + 1;
  }
  if (!align || !rows.length || rows[0].cells.length !== align.length) return null;
  const width = align.length;
  for (const row of rows) {
    row.cells = row.cells.slice(0, width);
    while (row.cells.length < width) row.cells.push({ from: null, to: null, text: "" });
  }
  return { from, to, src: doc.sliceString(from, to), rows, align };
}

const isCheck = (text) => /^\[[ xX]\]$/.test(text.trim());
const escapeCell = (text) => text.replace(/[\r\n]+/g, " ").replace(/\|/g, "\\|");

// The table written out whole, as the app writes it (`Table::to_markdown`).
function toMarkdown(table) {
  const marks = { "": "---", left: ":---", center: ":---:", right: "---:" };
  const line = (cells) => `| ${cells.join(" | ")} |`;
  const lines = [];
  table.rows.forEach((row, i) => {
    lines.push(line(row.cells.map((c) => escapeCell(c.text))));
    if (i === 0) lines.push(line(table.align.map((a) => marks[a] ?? "---")));
  });
  return lines.join("\n");
}

// ---------------------------------------------------------------- widget

export class TableWidget extends WidgetType {
  constructor(table, store) {
    super();
    this.table = table;
    this.store = store;
    // Rendered cells change as the app's renders come in.
    this.version = store.version;
  }

  eq(other) {
    return other.table.src === this.table.src && other.table.from === this.table.from && other.version === this.version;
  }

  get estimatedHeight() {
    return this.table.rows.length * 34 + 16;
  }

  toDOM(view) {
    const wrap = document.createElement("div");
    wrap.className = "cm-md-grid-wrap";
    // The table scrolls sideways on its own; the +s stay beside it.
    const scroll = document.createElement("div");
    scroll.className = "cm-md-grid-scroll";
    const grid = document.createElement("table");
    grid.className = "cm-md-grid";
    scroll.appendChild(grid);
    wrap.appendChild(scroll);
    const addCol = button("cm-md-grid-add cm-md-grid-add-col", "+", "Add a column");
    const addRow = button("cm-md-grid-add cm-md-grid-add-row", "+", "Add a row");
    wrap.append(addCol, addRow);
    wrap._grid = { view, table: this.table, store: this.store, grid };
    addCol.addEventListener("mousedown", (e) => e.preventDefault());
    addRow.addEventListener("mousedown", (e) => e.preventDefault());
    addCol.addEventListener("click", () => op(wrap, "column_right", 0, wrap._grid.table.align.length - 1));
    addRow.addEventListener("click", () => op(wrap, "row_below", wrap._grid.table.rows.length - 1, 0));
    // A press anywhere else in it (a border, the gaps) stays the grid's,
    // rather than put the editor's cursor on the table.
    wrap.addEventListener("mousedown", (event) => {
      if (!event.target.closest?.(".cm-md-grid-text, input, button")) event.preventDefault();
    });
    wrap.addEventListener("contextmenu", (event) => {
      const at = cellAt(event.target);
      if (!at) return;
      event.preventDefault();
      // Text selected in the cell being typed in: formatting for it.
      // Otherwise, the table menu.
      const el = event.target.closest(".cm-md-grid-cell");
      const sel = window.getSelection();
      if (el?._box && document.activeElement === el._box && !sel.isCollapsed && el._box.contains(sel.anchorNode)) {
        const target = targetOf(wrap, el);
        const from = Math.min(target.selectionFrom(), target.caret());
        const to = Math.max(target.selectionFrom(), target.caret());
        wrap._grid.store.menus.open("format", target, from, to, { x: event.clientX, y: event.clientY });
        return;
      }
      openMenu(wrap, at.row, at.col, event.clientX, event.clientY);
    });
    wrap.classList.toggle("cm-md-grid-readonly", view.state.readOnly);
    build(wrap);
    this.store.tables.set(this.table.from, wrap);
    return wrap;
  }

  updateDOM(dom, view) {
    if (!dom._grid) return false;
    const old = dom._grid.table;
    this.store.tables.delete(old.from);
    dom._grid.table = this.table;
    dom._grid.view = view;
    dom.classList.toggle("cm-md-grid-readonly", view.state.readOnly);
    this.store.tables.set(this.table.from, dom);
    // Same shape: just the cells that changed (the one being typed in
    // already reads right, and keeps its cursor). Otherwise, anew.
    const same =
      old.rows.length === this.table.rows.length &&
      old.align.length === this.table.align.length &&
      old.align.every((a, i) => a === this.table.align[i]);
    if (!same) {
      const focused = focusedCell(dom);
      build(dom);
      if (focused) focusCell(dom, focused.row, focused.col);
      return true;
    }
    this.table.rows.forEach((row, r) =>
      row.cells.forEach((c, col) => {
        const el = dom._grid.grid.rows[r]?.cells[col + 1];
        if (el) fillCell(dom, el, c.text);
      }),
    );
    return true;
  }

  destroy(dom) {
    if (this.store.tables.get(this.table.from) === dom) this.store.tables.delete(this.table.from);
    closeMenu();
  }

  // The grid handles its own keys and clicks.
  ignoreEvent() {
    return true;
  }
}

function button(cls, text, label) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = cls;
  b.textContent = text;
  b.title = label;
  b.setAttribute("aria-label", label);
  return b;
}

// The grid's rows and cells, from its table. Each row starts with a cell
// for its handle (the header's is empty).
function build(wrap) {
  const { table, grid } = wrap._grid;
  grid.replaceChildren();
  const head = grid.createTHead();
  const body = grid.createTBody();
  table.rows.forEach((row, r) => {
    const tr = (r === 0 ? head : body).insertRow();
    const handle = document.createElement(r === 0 ? "th" : "td");
    handle.className = "cm-md-grid-handle";
    if (r > 0) {
      handle.title = "Drag to move the row";
      handle.textContent = "⋮⋮";
      handle.addEventListener("pointerdown", (e) => dragRow(wrap, r, e));
    }
    tr.appendChild(handle);
    row.cells.forEach((c, col) => {
      const el = document.createElement(r === 0 ? "th" : "td");
      el.className = "cm-md-grid-cell";
      el.dataset.row = r;
      el.dataset.col = col;
      const align = table.align[col];
      if (align) el.style.textAlign = align;
      wireCell(wrap, el);
      fillCell(wrap, el, c.text);
      if (r === 0) {
        const menu = button("cm-md-grid-menu-button", "▾", "Column menu");
        menu.addEventListener("mousedown", (e) => e.preventDefault());
        menu.addEventListener("click", (e) => {
          const box = menu.getBoundingClientRect();
          openMenu(wrap, 0, Number(el.dataset.col), box.left, box.bottom + 2);
          e.stopPropagation();
        });
        el.appendChild(menu);
      }
      tr.appendChild(el);
    });
  });
}

// Dragging row `from` by its handle: the row the pointer's over is marked
// as where it goes, and letting go moves it there. Pointer events, not
// the browser's drag and drop, so the editor's cursor stays put (a press
// that's the browser's would put it on the table, showing its Markdown)
// and it works by touch.
function dragRow(wrap, from, e) {
  if (e.button !== 0 || wrap._grid.view.state.readOnly) return;
  e.preventDefault();
  const handle = e.currentTarget;
  handle.setPointerCapture(e.pointerId);
  wrap.classList.add("cm-md-grid-dragging");
  let to = from;
  const move = (ev) => {
    const tr = document.elementFromPoint(ev.clientX, ev.clientY)?.closest?.("tr");
    if (tr && wrap._grid.grid.contains(tr) && tr.rowIndex > 0) to = tr.rowIndex;
    markDrop(wrap, to === from ? null : to, to > from);
  };
  const end = (ev) => {
    handle.removeEventListener("pointermove", move);
    handle.removeEventListener("pointerup", end);
    handle.removeEventListener("pointercancel", end);
    wrap.classList.remove("cm-md-grid-dragging");
    markDrop(wrap, null);
    if (ev.type === "pointerup" && to !== from) op(wrap, "move_row", from, 0, to);
  };
  handle.addEventListener("pointermove", move);
  handle.addEventListener("pointerup", end);
  handle.addEventListener("pointercancel", end);
}

// The line where the row will land: above row `row`, or below it when the
// row's moving down.
function markDrop(wrap, row, below) {
  for (const tr of wrap._grid.grid.rows) {
    tr.classList.toggle("cm-md-grid-drop-above", tr.rowIndex === row && !below);
    tr.classList.toggle("cm-md-grid-drop-below", tr.rowIndex === row && !!below);
  }
}

// A cell shows its text rendered, a checkbox, or (while it's being typed
// in) its Markdown.
function fillCell(wrap, el, text) {
  const editing = el._text !== undefined && document.activeElement === el._box;
  // What's being typed reads the same (but maybe a space at the end): left
  // alone, so the cursor stays put. Someone else's change comes in.
  if (editing && el._text.trim() === text.trim()) return;
  if (el._text === text && el._version === wrap._grid.store.version && !editing) return;
  el._text = text;
  el._version = wrap._grid.store.version;
  let box = el._box;
  if (!box) {
    box = document.createElement("div");
    box.className = "cm-md-grid-text";
    box.spellcheck = true;
    el._box = box;
    el.prepend(box);
  }
  // Typed in only if the page can be changed.
  box.contentEditable = wrap._grid.view.state.readOnly ? "false" : "plaintext-only";
  const check = el.querySelector(":scope > .cm-md-grid-check");
  if (isCheck(text) && !editing) {
    box.hidden = true;
    let input = check;
    if (!input) {
      input = document.createElement("input");
      input.type = "checkbox";
      input.className = "cm-md-grid-check";
      input.addEventListener("mousedown", (e) => e.preventDefault());
      input.addEventListener("click", (e) => {
        e.preventDefault();
        const now = el._text;
        setCell(wrap, Number(el.dataset.row), Number(el.dataset.col), /x/i.test(now) ? "[ ]" : "[x]");
      });
      el.prepend(input);
    }
    input.checked = /x/i.test(text);
    input.disabled = wrap._grid.view.state.readOnly;
    return;
  }
  check?.remove();
  box.hidden = false;
  if (editing) {
    // Changed under the cursor (undo, or someone else): the cursor keeps
    // its place in what didn't change.
    const was = box.textContent;
    const caret = caretOffset(box);
    box.textContent = text;
    if (caret != null) {
      let head = 0;
      while (head < was.length && head < text.length && was[head] === text[head]) head++;
      let tail = 0;
      while (tail < was.length - head && tail < text.length - head && was[was.length - 1 - tail] === text[text.length - 1 - tail])
        tail++;
      const at = caret <= head ? caret : caret >= was.length - tail ? text.length - (was.length - caret) : text.length - tail;
      selectIn(box, at, at);
    }
    return;
  }
  // Only what has Markdown in it goes to the app to render.
  const html = /[*_`$\[\]!~<&\\]/.test(text) ? wrap._grid.store.rendered(text) : null;
  if (html != null) box.innerHTML = html;
  else box.textContent = text;
}

function wireCell(wrap, el) {
  el.addEventListener("mousedown", (e) => {
    if (e.target.closest("button, input")) return;
    const box = el._box;
    if (box && document.activeElement !== box) {
      e.preventDefault();
      focusBox(el, e.clientX, e.clientY);
    }
  });
  el.addEventListener("focusin", (e) => {
    if (e.target !== el._box) return;
    // Its Markdown, to type in.
    el.classList.add("cm-md-grid-editing");
    if (el._box.textContent !== el._text) el._box.textContent = el._text;
  });
  el.addEventListener("focusout", (e) => {
    if (e.target !== el._box) return;
    const { menus } = wrap._grid.store;
    if (menus.isOpenOn(targetOf(wrap, el))) menus.close();
    el.classList.remove("cm-md-grid-editing");
    el._text = undefined;
    const r = Number(el.dataset.row);
    const c = Number(el.dataset.col);
    const cellNow = wrap._grid.table.rows[r]?.cells[c];
    if (cellNow) fillCell(wrap, el, cellNow.text);
  });
  el.addEventListener("input", (e) => {
    if (e.target !== el._box) return;
    const text = el._box.textContent.replace(/[\r\n]+/g, " ");
    el._text = text;
    setCell(wrap, Number(el.dataset.row), Number(el.dataset.col), text);
    // `/` and `:` open menus here too.
    if (e.inputType?.startsWith("insert")) wrap._grid.store.menus.typed(targetOf(wrap, el), () => false);
    else wrap._grid.store.menus.sync();
  });
  el.addEventListener("keydown", (e) => keys(wrap, el, e));
}

// Puts the cursor in a cell's text: where it was clicked, or at the end.
function focusBox(el, x, y) {
  const box = el._box;
  if (!box) return;
  box.hidden = false;
  el.querySelector(":scope > .cm-md-grid-check")?.setAttribute("hidden", "");
  box.focus();
  const sel = window.getSelection();
  let range = null;
  if (x != null && document.caretRangeFromPoint) {
    range = document.caretRangeFromPoint(x, y);
    if (range && !box.contains(range.startContainer)) range = null;
  }
  if (!range) {
    range = document.createRange();
    range.selectNodeContents(box);
    range.collapse(false);
  }
  sel.removeAllRanges();
  sel.addRange(range);
}

function focusedCell(wrap) {
  const el = document.activeElement?.closest?.(".cm-md-grid-cell");
  if (!el || !wrap.contains(el)) return null;
  return { row: Number(el.dataset.row), col: Number(el.dataset.col) };
}

export function focusCell(wrap, row, col, atStart) {
  const { table, grid } = wrap._grid;
  const r = Math.max(0, Math.min(row, table.rows.length - 1));
  const c = Math.max(0, Math.min(col, table.align.length - 1));
  const el = grid.rows[r]?.cells[c + 1];
  if (!el) return;
  focusBox(el);
  if (atStart) {
    const range = document.createRange();
    range.selectNodeContents(el._box);
    range.collapse(true);
    const sel = window.getSelection();
    sel.removeAllRanges();
    sel.addRange(range);
  }
}

// --------------------------------------------------------------- editing

// Sets a cell's text in the Markdown: just between its pipes if it's
// there, or the table written out whole if the row was short of it.
function setCell(wrap, row, col, text) {
  const { view, table } = wrap._grid;
  if (view.state.readOnly) return;
  const c = table.rows[row]?.cells[col];
  if (!c) return;
  if (c.from != null) {
    const last = col === table.rows[row].cells.length - 1 && c.to === table.rows[row].to;
    const insert = ` ${escapeCell(text)}${last ? "" : " "}`;
    // Just what changed, so undo takes back a run of typing at once, as
    // in the text.
    const now = view.state.doc.sliceString(c.from, c.to);
    let head = 0;
    while (head < now.length && head < insert.length && now[head] === insert[head]) head++;
    let tail = 0;
    while (
      tail < now.length - head &&
      tail < insert.length - head &&
      now[now.length - 1 - tail] === insert[insert.length - 1 - tail]
    )
      tail++;
    if (head === now.length && head === insert.length) return;
    const changes = { from: c.from + head, to: c.to - tail, insert: insert.slice(head, insert.length - tail) };
    view.dispatch({ changes, userEvent: changes.insert ? "input.type" : "delete.backward" });
    return;
  }
  const copy = { ...table, rows: table.rows.map((r) => ({ cells: r.cells.map((x) => ({ text: x.text })) })) };
  copy.rows[row].cells[col].text = text;
  view.dispatch({ changes: { from: table.from, to: table.to, insert: toMarkdown(copy) }, userEvent: "input" });
}

// A change to the grid itself, done by the app; it comes back through
// `applyTableOp`.
function op(wrap, slug, row, col, to) {
  const { table, store, view } = wrap._grid;
  closeMenu();
  if (view.state.readOnly) return;
  if (slug === "as_markdown") {
    store.asMarkdown(table.from);
    return;
  }
  store.tableOp({ from: table.from, src: table.src, op: slug, row, col, to: to ?? null });
}

// What came back from the app: the table's new Markdown, written over the
// old if it's still there as it was, and the cursor to the cell it says.
export function applyTableOp(view, store, request, src, row, col) {
  const { from } = request;
  const doc = view.state.doc;
  if (doc.sliceString(from, from + request.src.length) !== request.src) return;
  let to = from + request.src.length;
  // A table deleted takes its line with it.
  let start = from;
  if (!src) {
    if (doc.sliceString(to, to + 1) === "\n") to++;
    else if (from > 0 && doc.sliceString(from - 1, from) === "\n") start--;
  }
  view.dispatch({ changes: { from: start, to, insert: src }, userEvent: "input" });
  if (!src) {
    view.focus();
    return;
  }
  const wrap = store.tables.get(from);
  if (wrap) focusCell(wrap, row, col);
}

// ------------------------------------------------------------------ keys

// The cell as a menu's target (menu.js).
function targetOf(wrap, el) {
  return cellTarget(el, (text, from, to) => {
    el._text = text;
    el._box.textContent = text;
    selectIn(el._box, from, to);
    setCell(wrap, Number(el.dataset.row), Number(el.dataset.col), text);
  });
}

// Where the cursor is in a cell's text, if it's there.
function caretOffset(box) {
  const sel = window.getSelection();
  if (!sel.rangeCount || !box.contains(sel.focusNode)) return null;
  const range = document.createRange();
  range.selectNodeContents(box);
  range.setEnd(sel.focusNode, sel.focusOffset);
  return range.toString().length;
}

// Selects `from..to` of a cell's text.
function selectIn(box, from, to) {
  const node = box.firstChild;
  const range = document.createRange();
  if (node && node.nodeType === 3) {
    range.setStart(node, Math.min(from, node.length));
    range.setEnd(node, Math.min(to, node.length));
  } else {
    range.selectNodeContents(box);
    range.collapse(false);
  }
  const sel = window.getSelection();
  sel.removeAllRanges();
  sel.addRange(range);
}

function keys(wrap, el, e) {
  if (e.target !== el._box && !e.target.matches?.(".cm-md-grid-check")) return;
  const { view, table, store } = wrap._grid;
  // An open menu's keys first; then the formatting shortcuts.
  if (e.target === el._box && store.menus.key(targetOf(wrap, el), e.key)) {
    e.preventDefault();
    e.stopPropagation();
    return;
  }
  if (e.target === el._box && (e.ctrlKey || e.metaKey) && !e.altKey && /^[bike]$/i.test(e.key) && !view.state.readOnly) {
    e.preventDefault();
    e.stopPropagation();
    store.menus.shortcut(targetOf(wrap, el), e.key.toLowerCase());
    return;
  }
  const row = Number(el.dataset.row);
  const col = Number(el.dataset.col);
  const rows = table.rows.length;
  const cols = table.align.length;
  const mod = e.ctrlKey || e.metaKey;
  const caret = caretIn(el._box);
  let handled = true;
  if (mod && e.key.toLowerCase() === "z") (e.shiftKey ? redo : undo)(view);
  else if (mod && e.key.toLowerCase() === "y") redo(view);
  else if (e.key === "Tab" && !e.shiftKey) {
    if (col < cols - 1) focusCell(wrap, row, col + 1);
    else if (row < rows - 1) focusCell(wrap, row + 1, 0);
    else op(wrap, "row_below", row, 0);
  } else if (e.key === "Tab" && e.shiftKey) {
    if (col > 0) focusCell(wrap, row, col - 1);
    else if (row > 0) focusCell(wrap, row - 1, cols - 1);
  } else if (e.key === "Enter" && !e.shiftKey && !mod) {
    if (row < rows - 1) focusCell(wrap, row + 1, col);
    else leave(wrap, true);
  } else if ((e.key === "Enter" && e.shiftKey) || (e.key === "ArrowUp" && !e.shiftKey)) {
    if (row > 0) focusCell(wrap, row - 1, col);
    else leave(wrap, false);
  } else if (e.key === "ArrowDown" && !e.shiftKey) {
    if (row < rows - 1) focusCell(wrap, row + 1, col);
    else leave(wrap, true);
  } else if (e.key === "ArrowLeft" && caret.atStart && !e.shiftKey && (col > 0 || row > 0)) {
    if (col > 0) focusCell(wrap, row, col - 1);
    else focusCell(wrap, row - 1, cols - 1);
  } else if (e.key === "ArrowRight" && caret.atEnd && !e.shiftKey && (col < cols - 1 || row < rows - 1)) {
    if (col < cols - 1) focusCell(wrap, row, col + 1, true);
    else focusCell(wrap, row + 1, 0, true);
  } else if (e.key === "Escape") leave(wrap, true);
  else handled = false;
  if (handled) {
    e.preventDefault();
    e.stopPropagation();
  }
}

function caretIn(box) {
  const sel = window.getSelection();
  if (!sel.rangeCount || !box.contains(sel.anchorNode)) return { atStart: true, atEnd: true };
  const range = sel.getRangeAt(0);
  const before = document.createRange();
  before.selectNodeContents(box);
  before.setEnd(range.startContainer, range.startOffset);
  const len = box.textContent.length;
  const at = before.toString().length;
  return { atStart: range.collapsed && at === 0, atEnd: range.collapsed && at + range.toString().length >= len };
}

// Out of the grid into the text: the line after it (made, if there's
// none), or the end of the one before.
function leave(wrap, down) {
  const { view, table } = wrap._grid;
  const doc = view.state.doc;
  if (down) {
    if (table.to >= doc.length) {
      view.dispatch({ changes: { from: doc.length, insert: "\n" }, selection: { anchor: doc.length + 1 } });
    } else {
      view.dispatch({ selection: { anchor: table.to + 1 } });
    }
  } else {
    view.dispatch({ selection: { anchor: Math.max(0, table.from - 1) } });
  }
  view.focus();
}

// ------------------------------------------------------------------ menu

let menu = null;

function closeMenu() {
  if (!menu) return;
  menu.remove();
  menu = null;
  document.removeEventListener("mousedown", outside, true);
  document.removeEventListener("keydown", escape, true);
}

function outside(e) {
  if (menu && !menu.contains(e.target)) closeMenu();
}

function escape(e) {
  if (e.key === "Escape") {
    e.stopPropagation();
    closeMenu();
  }
}

// The table menu for the cell at `row`, `col`, at `x`, `y` on screen.
function openMenu(wrap, row, col, x, y) {
  closeMenu();
  const { store } = wrap._grid;
  menu = document.createElement("div");
  menu.className = "cm-md-grid-menu";
  menu.setAttribute("role", "menu");
  const items = [...store.ops, ["as_markdown", "Edit as Markdown"]];
  for (const [slug, label] of items) {
    if (slug === "delete_row" || slug === "as_markdown") menu.appendChild(document.createElement("hr"));
    const item = button(`cm-md-grid-menu-item${/^delete/.test(slug) ? " cm-md-grid-menu-danger" : ""}`, label, label);
    item.setAttribute("role", "menuitem");
    item.addEventListener("mousedown", (e) => e.preventDefault());
    item.addEventListener("click", () => op(wrap, slug, row, col));
    menu.appendChild(item);
  }
  document.body.appendChild(menu);
  const box = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(8, Math.min(x, window.innerWidth - box.width - 8))}px`;
  menu.style.top = `${Math.max(8, Math.min(y, window.innerHeight - box.height - 8))}px`;
  document.addEventListener("mousedown", outside, true);
  document.addEventListener("keydown", escape, true);
}

function cellAt(target) {
  const el = target.closest?.(".cm-md-grid-cell");
  return el ? { row: Number(el.dataset.row), col: Number(el.dataset.col) } : null;
}
