// Tables in the Markdown editor: a grid in place of their Markdown, edited
// like a sheet. Typing in a cell changes just that cell's text in the
// Markdown; Tab, Enter and the arrows move between cells (an arrow only
// from the cell's edge: its first or last line, its start or end); each column's ▾
// (or right-clicking a cell) has the rest, done by the app on the table's
// Markdown (`store.tableOp`) the way the old editor did (`table.rs`):
// sorting, rows and columns added, moved or deleted, a checkbox column.
// A row's handle drags it elsewhere; the +s add a column or a row; a
// column's edge in the header drags it wider or narrower (a double click
// there gives every column back its own width).
//
// A cell's text is its inline Markdown, shown rendered (by the app) until
// it's clicked into; a link in it follows on a click, as anywhere in the
// editor (links.js). A cell that's just `[ ]` or `[x]` is a checkbox.
// Shift+Enter breaks the line in a cell: `<br>` in the Markdown, a real
// break in the box being typed in (`toBox`, `fromBox`).
//
// Column widths are the dashes under the header, in ch, when they aren't
// all the same; the rule is `table.rs`'s (its top comment), kept the same
// here by `areWidths` and `fitWidths`.

import { WidgetType } from "@codemirror/view";
import { undo, redo } from "@codemirror/commands";
import { cellTarget, toBox, fromBox } from "./menu.js";
import { FOLLOWS, followRendered } from "./links.js";
import { typesetWithin } from "./typeset.js";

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
  let widths = null;
  let delimiter = null;
  for (let pos = from; pos <= to; ) {
    const line = doc.lineAt(pos);
    const cells = rowCells(line.text, line.from);
    if (!cells) return null;
    if (align === null && rows.length === 1) {
      const marks = cells.map((c) => doc.sliceString(c.from, c.to).trim());
      align = marks.map(alignOf);
      if (align.some((a) => a === null)) return null;
      const dashes = marks.map((m) => m.replace(/^:/, "").replace(/:$/, "").length);
      if (areWidths(dashes)) widths = dashes;
      delimiter = { from: line.from, to: line.to };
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
  return { from, to, src: doc.sliceString(from, to), rows, align, widths, delimiter };
}

// The narrowest a column with a width gets, in ch (`table.rs`'s MIN_WIDTH).
const MIN_WIDTH = 4;

// Whether a delimiter row's dash counts are widths: not all the same, or
// for one column, not the plain `---`.
function areWidths(dashes) {
  if (dashes.length === 1) return dashes[0] !== 3;
  return dashes.some((n) => n !== dashes[0]);
}

// Widths as dash counts that read back as widths.
function fitWidths(widths) {
  const out = widths.map((w) => Math.max(MIN_WIDTH, Math.round(w)));
  if (out.length && !areWidths(out)) out[out.length - 1]++;
  return out;
}

// The `---` row, with `widths` as its dashes (or `---` each, with none).
function delimiterLine(align, widths) {
  const dashes = widths ? fitWidths(widths) : align.map(() => 3);
  const mark = (a, i) => {
    const d = "-".repeat(dashes[i]);
    return a === "center" ? `:${d}:` : a === "left" ? `:${d}` : a === "right" ? `${d}:` : d;
  };
  return `| ${align.map(mark).join(" | ")} |`;
}

const isCheck = (text) => /^\[[ xX]\]$/.test(text.trim());
const escapeCell = (text) => text.replace(/[\r\n]+/g, " ").replace(/\|/g, "\\|");

// The table written out whole, as the app writes it (`Table::to_markdown`).
function toMarkdown(table) {
  const line = (cells) => `| ${cells.join(" | ")} |`;
  const lines = [];
  table.rows.forEach((row, i) => {
    lines.push(line(row.cells.map((c) => escapeCell(c.text))));
    if (i === 0) lines.push(delimiterLine(table.align, table.widths));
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
      old.align.every((a, i) => a === this.table.align[i]) &&
      String(old.widths) === String(this.table.widths);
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
  grid.classList.toggle("cm-md-grid-sized", !!table.widths);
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
        if (table.widths) setWidth(el, `${table.widths[col]}ch`);
        const edge = document.createElement("div");
        edge.className = "cm-md-grid-resize";
        edge.title = "Drag to resize the column";
        edge.setAttribute("aria-hidden", "true");
        edge.addEventListener("pointerdown", (e) => resizeColumn(wrap, col, e));
        edge.addEventListener("dblclick", (e) => {
          e.preventDefault();
          writeWidths(wrap, null);
        });
        el.appendChild(edge);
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

function setWidth(th, width) {
  th.style.width = width;
  th.style.minWidth = width;
  th.style.maxWidth = width;
}

// Dragging column `col`'s edge: it's as wide as the pointer says as it
// moves, and letting go writes every column's width as it shows then
// into the `---` row, in one change.
function resizeColumn(wrap, col, e) {
  if (e.button !== 0 || wrap._grid.view.state.readOnly) return;
  e.preventDefault();
  e.stopPropagation();
  const edge = e.currentTarget;
  edge.setPointerCapture(e.pointerId);
  const heads = () => [...wrap._grid.grid.rows[0].cells].slice(1);
  const th = heads()[col];
  const start = th.clientWidth;
  const x0 = e.clientX;
  const unit = chWidth(th);
  let moved = false;
  wrap.classList.add("cm-md-grid-resizing");
  const move = (ev) => {
    const dx = ev.clientX - x0;
    if (!moved && Math.abs(dx) < 2) return;
    moved = true;
    // Every other column holds its width while this one changes.
    if (!wrap._grid.grid.classList.contains("cm-md-grid-sized")) {
      heads().forEach((h) => setWidth(h, `${h.clientWidth}px`));
      wrap._grid.grid.classList.add("cm-md-grid-sized");
    }
    setWidth(th, `${Math.max(MIN_WIDTH * unit, start + dx)}px`);
  };
  const end = (ev) => {
    edge.removeEventListener("pointermove", move);
    edge.removeEventListener("pointerup", end);
    edge.removeEventListener("pointercancel", end);
    wrap.classList.remove("cm-md-grid-resizing");
    if (!moved) return;
    if (ev.type !== "pointerup") {
      build(wrap);
      return;
    }
    writeWidths(wrap, heads().map((h) => h.clientWidth / unit));
  };
  edge.addEventListener("pointermove", move);
  edge.addEventListener("pointerup", end);
  edge.addEventListener("pointercancel", end);
}

// How wide a `0` is in `el`'s font: what a ch is there.
function chWidth(el) {
  const probe = document.createElement("span");
  probe.textContent = "0".repeat(10);
  probe.style.cssText = "position:absolute;visibility:hidden;white-space:pre;padding:0;border:0";
  el.appendChild(probe);
  const width = probe.getBoundingClientRect().width / 10;
  probe.remove();
  return width || 8;
}

// The table's `---` row rewritten with `widths` (in ch; `null` for none).
function writeWidths(wrap, widths) {
  const { view, table } = wrap._grid;
  if (view.state.readOnly || !table.delimiter) return;
  const { from, to } = table.delimiter;
  const insert = delimiterLine(table.align, widths);
  if (view.state.doc.sliceString(from, to) === insert) {
    build(wrap);
    return;
  }
  view.dispatch({ changes: { from, to, insert }, userEvent: "input" });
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
    box.className = `cm-md-grid-text ${FOLLOWS}`;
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
    const shown = toBox(text);
    setBox(box, shown);
    if (caret != null) {
      let head = 0;
      while (head < was.length && head < shown.length && was[head] === shown[head]) head++;
      let tail = 0;
      while (tail < was.length - head && tail < shown.length - head && was[was.length - 1 - tail] === shown[shown.length - 1 - tail])
        tail++;
      const at = caret <= head ? caret : caret >= was.length - tail ? shown.length - (was.length - caret) : shown.length - tail;
      selectIn(box, at, at);
    }
    return;
  }
  // Only what has Markdown in it goes to the app to render.
  const html = /[*_`$\[\]!~<&\\]/.test(text) ? wrap._grid.store.rendered(text) : null;
  if (html != null) {
    box.innerHTML = html;
    typesetWithin(box, () => wrap._grid.view.requestMeasure());
  } else box.textContent = text;
}

// A box's text while it's typed in. A break at the very end needs an
// element after it to show as a line of its own.
function setBox(box, text) {
  box.textContent = text;
  if (text.endsWith("\n")) box.appendChild(document.createElement("br"));
}

function wireCell(wrap, el) {
  el.addEventListener("mousedown", (e) => {
    if (e.target.closest("button, input, .cm-md-grid-resize")) return;
    const box = el._box;
    // A link in a cell showing rendered follows as one in the text does
    // (links.js); being typed in, the cell shows Markdown, with none.
    if (box && document.activeElement !== box && followRendered(e, wrap._grid.store)) return;
    if (box && document.activeElement !== box) {
      e.preventDefault();
      focusBox(el, e.clientX, e.clientY);
    }
  });
  el.addEventListener("focusin", (e) => {
    if (e.target !== el._box) return;
    // Its Markdown, to type in.
    el.classList.add("cm-md-grid-editing");
    if (el._box.textContent !== toBox(el._text)) setBox(el._box, toBox(el._text));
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
    const text = fromBox(el._box.textContent);
    el._text = text;
    setCell(wrap, Number(el.dataset.row), Number(el.dataset.col), text);
    // `/` and `:` open menus here too.
    if (e.inputType?.startsWith("insert")) wrap._grid.store.menus.typed(targetOf(wrap, el), () => false);
    else wrap._grid.store.menus.sync();
  });
  el.addEventListener("keydown", (e) => keys(wrap, el, e));
}

// Puts the cursor in a cell's text: where it was clicked, or at the end.
// `line` ("first" or "last", with `x`): on that line of the text, as near
// `x` as it goes, for arriving by the up and down arrows.
function focusBox(el, x, y, line) {
  const box = el._box;
  if (!box) return;
  box.hidden = false;
  el.querySelector(":scope > .cm-md-grid-check")?.setAttribute("hidden", "");
  box.focus();
  // Focusing it swaps in its Markdown, so the line is measured after.
  if (line && x != null) y = lineMiddle(box, line);
  const sel = window.getSelection();
  let range = null;
  if (x != null && y != null) {
    range = rangeAt(x, y);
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

// A collapsed range at a point on screen: Chrome and Safari's way, or
// Firefox's.
function rangeAt(x, y) {
  if (document.caretRangeFromPoint) return document.caretRangeFromPoint(x, y);
  const at = document.caretPositionFromPoint?.(x, y);
  if (!at) return null;
  const range = document.createRange();
  range.setStart(at.offsetNode, at.offset);
  return range;
}

function focusedCell(wrap) {
  const el = document.activeElement?.closest?.(".cm-md-grid-cell");
  if (!el || !wrap.contains(el)) return null;
  return { row: Number(el.dataset.row), col: Number(el.dataset.col) };
}

// The cursor into a cell: at the end of its text, at the start (`where`
// "start"), or on its first or last line under `x` (`where` { x, line }).
export function focusCell(wrap, row, col, where) {
  const { table, grid } = wrap._grid;
  const r = Math.max(0, Math.min(row, table.rows.length - 1));
  const c = Math.max(0, Math.min(col, table.align.length - 1));
  const el = grid.rows[r]?.cells[c + 1];
  if (!el) return;
  focusBox(el, where?.x, null, where?.line);
  if (where === "start") {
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
    el._text = fromBox(text);
    setBox(el._box, text);
    selectIn(el._box, from, to);
    setCell(wrap, Number(el.dataset.row), Number(el.dataset.col), el._text);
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
  } else if (e.key === "Enter" && e.shiftKey && !mod) {
    if (!view.state.readOnly && e.target === el._box) lineBreak(wrap, el);
  } else if (e.key === "ArrowUp" && caret.top && !e.shiftKey) {
    // Off the cell's first line only; within it, the browser moves the
    // cursor up a line.
    if (row > 0) focusCell(wrap, row - 1, col, { x: caret.x, line: "last" });
    else leave(wrap, false);
  } else if (e.key === "ArrowDown" && caret.bottom && !e.shiftKey) {
    if (row < rows - 1) focusCell(wrap, row + 1, col, { x: caret.x, line: "first" });
    else leave(wrap, true);
  } else if (e.key === "ArrowLeft" && caret.atStart && !e.shiftKey && (col > 0 || row > 0)) {
    if (col > 0) focusCell(wrap, row, col - 1);
    else focusCell(wrap, row - 1, cols - 1);
  } else if (e.key === "ArrowRight" && caret.atEnd && !e.shiftKey && (col < cols - 1 || row < rows - 1)) {
    if (col < cols - 1) focusCell(wrap, row, col + 1, "start");
    else focusCell(wrap, row + 1, 0, "start");
  } else if (e.key === "Escape") leave(wrap, true);
  else handled = false;
  if (handled) {
    e.preventDefault();
    e.stopPropagation();
  }
}

// Breaks the line in a cell's text where the cursor is (over what's
// selected).
function lineBreak(wrap, el) {
  const box = el._box;
  const sel = window.getSelection();
  if (!sel.rangeCount || !box.contains(sel.anchorNode)) return;
  const range = sel.getRangeAt(0);
  const before = document.createRange();
  before.selectNodeContents(box);
  before.setEnd(range.startContainer, range.startOffset);
  const from = before.toString().length;
  const to = from + range.toString().length;
  const now = box.textContent;
  const next = `${now.slice(0, from)}\n${now.slice(to)}`;
  setBox(box, next);
  selectIn(box, from + 1, from + 1);
  el._text = fromBox(next);
  setCell(wrap, Number(el.dataset.row), Number(el.dataset.col), el._text);
}

// Where the cursor is in a cell's text: at its very start or end (for left
// and right), on its first or last line (for up and down; lines the cell's
// width wraps count, as well as Shift+Enter's), and how far across (`x`,
// to keep in the next cell). A selection is at none of them: the arrows
// first put it away.
function caretIn(box) {
  const sel = window.getSelection();
  if (!sel.rangeCount || !box.contains(sel.anchorNode)) return { atStart: true, atEnd: true, top: true, bottom: true, x: null };
  const range = sel.getRangeAt(0);
  const before = document.createRange();
  before.selectNodeContents(box);
  before.setEnd(range.startContainer, range.startOffset);
  const text = box.textContent;
  const at = before.toString().length;
  if (!range.collapsed) return { atStart: false, atEnd: false, top: false, bottom: false, x: null };
  const here = caretRect(box, range, text, at);
  return {
    atStart: at === 0,
    atEnd: at >= text.length,
    top: onEdgeLine(box, here, text, at, true),
    bottom: onEdgeLine(box, here, text, at, false),
    x: here ? here.left : null,
  };
}

// Whether the cursor, `at` in `text` and drawn at `here`, is on the text's
// first (`first`) or last line.
function onEdgeLine(box, here, text, at, first) {
  if (first ? at === 0 : at >= text.length) return true;
  // A line break between it and that end.
  if (first ? text.lastIndexOf("\n", at - 1) !== -1 : text.indexOf("\n", at) !== -1) return false;
  // On the same line of the Markdown: the same line on screen too, unless
  // the cell's width wraps it.
  const edge = charRect(box, first ? 0 : text.length - 1);
  if (!edge || !here) return true;
  return Math.abs(here.top - edge.top) < edge.height / 2;
}

// Where the cursor's drawn. A collapsed range in a text node has a place;
// one in the box itself (put there by `selectNodeContents`) mostly hasn't,
// so the character beside it stands in.
function caretRect(box, range, text, at) {
  const rect = range.getBoundingClientRect();
  if (rect.height) return rect;
  const near = at > 0 && text[at - 1] !== "\n" ? charRect(box, at - 1) : charRect(box, at);
  if (!near) return null;
  const right = at > 0 && text[at - 1] !== "\n";
  return { left: right ? near.right : near.left, top: near.top, height: near.height };
}

// Where the `i`th character of a cell's text is drawn, if it has a place.
function charRect(box, i) {
  if (i < 0) return null;
  const walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
  for (let node = walk.nextNode(); node; node = walk.nextNode()) {
    if (i < node.length) {
      const range = document.createRange();
      range.setStart(node, i);
      range.setEnd(node, i + 1);
      const rect = range.getBoundingClientRect();
      return rect.height ? rect : null;
    }
    i -= node.length;
  }
  return null;
}

// The middle of a cell text's first or last line on screen, to put the
// cursor on it.
function lineMiddle(box, line) {
  const text = box.textContent;
  const rect = text && text !== "\n" ? charRect(box, line === "first" ? 0 : text.length - 1) : null;
  if (rect && !(line === "last" && text.endsWith("\n"))) return rect.top + rect.height / 2;
  // Empty, or ending in a break (an empty last line): the box's own edge.
  const r = box.getBoundingClientRect();
  const style = getComputedStyle(box);
  return line === "first" ? r.top + parseFloat(style.paddingTop) + 4 : r.bottom - parseFloat(style.paddingBottom) - 4;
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
  removeEventListener("resize", turned);
}

// The phone turned: the cell has moved, so the menu goes. Only the width:
// the keyboard coming up changes the height.
let menuWidth = 0;
function turned() {
  if (innerWidth !== menuWidth) closeMenu();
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
  menuWidth = innerWidth;
  addEventListener("resize", turned);
}

function cellAt(target) {
  const el = target.closest?.(".cm-md-grid-cell");
  return el ? { row: Number(el.dataset.row), col: Number(el.dataset.col) } : null;
}
