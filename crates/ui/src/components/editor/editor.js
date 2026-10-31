// The browser's half of the live editor (editor/mod.rs): it sees keys,
// clicks and the cursor as they happen, which Rust only hears about after,
// and says what happened. Rust owns the text and decides what it means.
//
// One of these runs per editor, on its root element. It's sent
// { id } first, then { t: "focus", ... } and { t: "menu", ... } as the
// editor goes; it sends the events below (`send`). Those from a text box
// carry its text, which may be ahead of what Rust has: the input event
// that changed it can land after.
const init = await dioxus.recv();
const root = document.getElementById(init.id);
if (!root) return;
const send = (msg) => { try { dioxus.send(msg); } catch (_) {} };
let menuOpen = false;
const grows = !(window.CSS && CSS.supports("field-sizing", "content"));

const input = (el) => el && el.classList && el.classList.contains("le-input") && root.contains(el) ? el : null;
// A box in a table's grid (TableGrid in mod.rs): a text box, or a
// checkbox (`le-check`) whose cell text is in data-text.
const cell = (el) => el && el.matches && el.matches(".le-cell, .le-check") && root.contains(el) ? el : null;
const isBox = (el) => el.type === "checkbox";
const valueOf = (el) => isBox(el) ? (el.dataset.text || "") : el.value;
const keyOf = (el) => Number(el.closest("[data-key]").dataset.key);
const cellOf = (el) => ({ key: keyOf(el), row: Number(el.dataset.row), col: Number(el.dataset.col) });

function grow(el) {
  if (!grows || !el) return;
  el.style.height = "auto";
  el.style.height = el.scrollHeight + "px";
}

// Where the cursor at `pos` sits, relative to the textarea's block (where
// menus open), from a hidden copy of the textarea laid over it. Works the
// same for a block's text box and a table's cell.
function caretXY(ta, pos) {
  const cs = getComputedStyle(ta);
  const copy = document.createElement("div");
  for (const p of ["boxSizing", "width", "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
    "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth", "fontFamily", "fontSize",
    "fontWeight", "fontStyle", "letterSpacing", "lineHeight", "textTransform", "wordSpacing", "textIndent", "tabSize"]) {
    copy.style[p] = cs[p];
  }
  const box = ta.getBoundingClientRect();
  Object.assign(copy.style, { position: "fixed", visibility: "hidden", whiteSpace: "pre-wrap", overflowWrap: "break-word", top: box.top + "px", left: box.left + "px" });
  copy.textContent = ta.value.slice(0, pos);
  const mark = document.createElement("span");
  mark.textContent = ta.value.slice(pos, pos + 1) || ".";
  copy.appendChild(mark);
  document.body.appendChild(copy);
  const line = parseFloat(cs.lineHeight) || parseFloat(cs.fontSize) * 1.5 || 22;
  const at = mark.getBoundingClientRect();
  const block = ta.closest(".le-block").getBoundingClientRect();
  copy.remove();
  return { x: at.left - block.left, y: at.top - block.top + line };
}

// After typing in a text box or cell (`fields` say which; cells' messages
// start "cell_"): `/` at a line's start or after a space opens the
// commands; with a menu open, where the cursor is now; else `:` at a
// word's start and two letters of a shortcode open the emoji (not in code
// or equations).
function typed(ta, e, fields, prefix) {
  const at = ta.selectionStart;
  const kind = ta.dataset.kind;
  if (e.inputType === "insertText" && e.data === "/" && (at === 1 || /\s/.test(ta.value[at - 2]))) {
    const { x, y } = caretXY(ta, at - 1);
    send({ t: prefix + "slash", ...fields, value: ta.value, at: at - 1, x, y });
  } else if (menuOpen) {
    send({ t: prefix + "caret", ...fields, value: ta.value, at });
  } else if (e.inputType === "insertText" && kind !== "code" && kind !== "math" && /^[\w+-]$/.test(e.data || "")
    && /(^|[\s(]):[\w+-]{2}$/.test(ta.value.slice(0, at))) {
    const { x, y } = caretXY(ta, at - 3);
    send({ t: prefix + "colon", ...fields, value: ta.value, at: at - 3, caret: at, x, y });
  }
}

root.addEventListener("keydown", (e) => {
  const c = cell(e.target);
  if (c) {
    cellKey(e, c);
    return;
  }
  const ta = input(e.target);
  if (!ta || e.isComposing) return;
  const key = keyOf(ta);
  const [start, end] = [ta.selectionStart, ta.selectionEnd];
  const collapsed = start === end;
  const plain = !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey;

  if (menuOpen && ["ArrowUp", "ArrowDown", "Enter", "Tab", "Escape"].includes(e.key)) {
    e.preventDefault();
    send({ t: "menu_key", key: e.key });
    return;
  }
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.length === 1 && "bike".includes(e.key.toLowerCase())) {
    e.preventDefault();
    send({ t: "format", key, value: ta.value, letter: e.key.toLowerCase(), start, end });
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    send({ t: "escape", key });
    return;
  }
  if (e.key === "Enter" && plain && collapsed) {
    // In code, an equation or a table, Enter is a plain line break, except
    // at the very end of a finished one, or on a table's blank last line.
    const kind = ta.dataset.kind;
    const v = ta.value;
    if (kind === "code" || kind === "math") {
      const lines = v.trimEnd().split("\n");
      const fence = kind === "code" ? /^(```|~~~)\s*$/ : /^\$\$\s*$/;
      const finished = lines.length >= 2 && fence.test(lines[lines.length - 1].trim());
      if (!(finished && start >= v.trimEnd().length)) return;
    } else if (kind === "table") {
      const lineStart = v.lastIndexOf("\n", start - 1) + 1;
      const lineEnd = v.indexOf("\n", start);
      const line = v.slice(lineStart, lineEnd === -1 ? v.length : lineEnd);
      if (line.trim() !== "" || lineStart === 0) return;
    }
    e.preventDefault();
    send({ t: "enter", key, value: ta.value, at: start });
    return;
  }
  if (e.key === "Backspace" && collapsed && start === 0 && plain) {
    e.preventDefault();
    send({ t: "merge", key, value: ta.value });
    return;
  }
  if (e.key === "ArrowUp" && collapsed && plain && ta.value.lastIndexOf("\n", start - 1) === -1) {
    e.preventDefault();
    send({ t: "up", key, value: ta.value });
    return;
  }
  if (e.key === "ArrowDown" && collapsed && plain && ta.value.indexOf("\n", start) === -1) {
    e.preventDefault();
    send({ t: "down", key, value: ta.value });
  }
}, true);

// Keys in a table's cell: round the grid like a sheet. Tab and Shift+Tab
// go along, Enter and Shift+Enter down and up, the arrows to the next
// cell at the text's ends. Rust says where that is (Dir in mod.rs).
function cellKey(e, c) {
  if (e.isComposing) return;
  const box = isBox(c);
  // A checkbox has no text to move through: the arrows always go on.
  const [start, end] = box ? [0, 0] : [c.selectionStart, c.selectionEnd];
  const length = box ? 0 : c.value.length;
  const collapsed = start === end;
  const plain = !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey;
  const mods = e.altKey || e.ctrlKey || e.metaKey;
  if (menuOpen && ["ArrowUp", "ArrowDown", "Enter", "Tab", "Escape"].includes(e.key)) {
    e.preventDefault();
    send({ t: "menu_key", key: e.key });
    return;
  }
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.length === 1 && "bike".includes(e.key.toLowerCase())) {
    e.preventDefault();
    if (!box) send({ t: "cell_format", ...cellOf(c), value: c.value, letter: e.key.toLowerCase(), start, end });
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    send({ t: "escape" });
    return;
  }
  // Space ticks a checkbox (the browser's own); Backspace or Delete makes
  // it a text cell again.
  if (box && (e.key === "Backspace" || e.key === "Delete") && !mods) {
    e.preventDefault();
    send({ t: "cell_clear", ...cellOf(c) });
    return;
  }
  let dir = null;
  if (e.key === "Tab" && !mods) dir = e.shiftKey ? "prev" : "next";
  else if (e.key === "Enter" && !mods) dir = e.shiftKey ? "up" : "enter";
  else if (e.key === "ArrowUp" && plain) dir = "up";
  else if (e.key === "ArrowDown" && plain) dir = "down";
  else if (e.key === "ArrowLeft" && plain && collapsed && start === 0) dir = "left";
  else if (e.key === "ArrowRight" && plain && collapsed && end === length) dir = "right";
  if (!dir) return;
  e.preventDefault();
  send({ t: "cell_key", ...cellOf(c), value: valueOf(c), dir });
}

root.addEventListener("input", (e) => {
  const c = cell(e.target);
  if (c) {
    if (isBox(c)) return;
    grow(c);
    typed(c, e, cellOf(c), "cell_");
    return;
  }
  const ta = input(e.target);
  if (!ta) return;
  grow(ta);
  typed(ta, e, { key: keyOf(ta) }, "");
});

// Right-click on selected text: the formatting menu, instead of the
// browser's.
root.addEventListener("contextmenu", (e) => {
  // In a table's cell: the table's menu, or with text selected, formatting.
  const c = cell(e.target);
  if (c) {
    e.preventDefault();
    const box = c.closest(".le-block").getBoundingClientRect();
    const [start, end] = isBox(c) ? [0, 0] : [c.selectionStart, c.selectionEnd];
    send({ t: "cell_context", ...cellOf(c), value: valueOf(c), start, end, x: e.clientX - box.left, y: e.clientY - box.top });
    return;
  }
  const ta = input(e.target);
  if (!ta) {
    contextRendered(e);
    return;
  }
  if (ta.selectionStart === ta.selectionEnd) return;
  e.preventDefault();
  const box = ta.parentElement.getBoundingClientRect();
  send({ t: "context", key: keyOf(ta), value: ta.value, start: ta.selectionStart, end: ta.selectionEnd, x: e.clientX - box.left, y: e.clientY - box.top });
});

// The same on text selected in a rendered block: Rust finds it in the
// Markdown, edits the block with it selected, and opens the menu.
function contextRendered(e) {
  const shown = e.target.closest && e.target.closest(".le-rendered");
  const sel = window.getSelection();
  if (!shown || !root.contains(shown)) return;
  // A rendered table's cell, nothing selected: the grid, with its menu.
  const at = renderedCell(shown, e.target);
  if (at && (!sel || sel.isCollapsed)) {
    e.preventDefault();
    const box = shown.parentElement.getBoundingClientRect();
    send({ t: "cell_menu", key: keyOf(shown), row: at[0], col: at[1], x: e.clientX - box.left, y: e.clientY - box.top });
    return;
  }
  if (!sel || sel.isCollapsed || sel.rangeCount === 0) return;
  const range = sel.getRangeAt(0);
  if (!shown.contains(range.startContainer) || !shown.contains(range.endContainer)) return;
  const selected = range.toString();
  if (!selected.trim()) return;
  e.preventDefault();
  const head = document.createRange();
  head.setStart(shown, 0);
  head.setEnd(range.startContainer, range.startOffset);
  const box = shown.parentElement.getBoundingClientRect();
  sel.removeAllRanges();
  send({ t: "context_rendered", key: keyOf(shown), before: head.toString(), selected, rendered: shown.textContent, x: e.clientX - box.left, y: e.clientY - box.top });
}

// The [row, col] of the cell `target` is in, when `shown` is a table (the
// header row is 0), or null.
function renderedCell(shown, target) {
  const td = target.closest && target.closest("td, th");
  const table = td && td.closest("table");
  if (!table || table.parentElement !== shown) return null;
  return [Array.prototype.indexOf.call(table.rows, td.parentElement), td.cellIndex];
}

// A click on rendered text: edit that block, with the cursor about where
// the click was (in a table, that cell). Not for links, boxes and buttons,
// or after selecting text to copy it.
root.addEventListener("click", (e) => {
  // A heading's ▾ in the grid: the column's menu, under the button.
  const colMenu = e.target.closest && e.target.closest(".le-col-menu");
  if (colMenu && root.contains(colMenu)) {
    const box = colMenu.closest(".le-block").getBoundingClientRect();
    const at = colMenu.getBoundingClientRect();
    send({ t: "cell_menu", key: keyOf(colMenu), row: 0, col: Number(colMenu.dataset.col), x: at.left - box.left, y: at.bottom - box.top + 4 });
    return;
  }
  // A checkbox in a rendered table: ticked where it is, without opening
  // the table.
  const check = e.target.closest && e.target.closest(".le-rendered input.md-check");
  if (check && root.contains(check)) {
    const shown = check.closest(".le-rendered");
    const at = renderedCell(shown, check);
    if (at) send({ t: "toggle", key: keyOf(shown), row: at[0], col: at[1] });
    return;
  }
  const shown = e.target.closest && e.target.closest(".le-rendered");
  if (!shown || !root.contains(shown) || e.target.closest("a, input, button, summary")) return;
  const sel = window.getSelection();
  if (sel && !sel.isCollapsed && shown.contains(sel.anchorNode)) return;
  let before = shown.textContent;
  let node = null, offset = 0;
  if (document.caretPositionFromPoint) {
    const pos = document.caretPositionFromPoint(e.clientX, e.clientY);
    if (pos) { node = pos.offsetNode; offset = pos.offset; }
  } else if (document.caretRangeFromPoint) {
    const range = document.caretRangeFromPoint(e.clientX, e.clientY);
    if (range) { node = range.startContainer; offset = range.startOffset; }
  }
  if (node && shown.contains(node)) {
    const range = document.createRange();
    range.setStart(shown, 0);
    range.setEnd(node, offset);
    before = range.toString();
  }
  send({ t: "click", key: keyOf(shown), before, rendered: shown.textContent, cell: renderedCell(shown, e.target) });
});

// Dragging a row by its handle (TableGrid): a line shows where it'll go,
// and letting go tells Rust to move it there. Pointer events rather than
// the browser's drag and drop, so the cell being typed in keeps focus and
// touch works too.
root.addEventListener("pointerdown", (e) => {
  const handle = e.target.closest && e.target.closest(".le-row-handle");
  if (!handle || !root.contains(handle) || e.button !== 0) return;
  e.preventDefault();
  const row = handle.closest("tr");
  const body = row.parentElement;
  const from = Number(row.dataset.row);
  let to = from;
  row.classList.add("le-row-dragging");
  const unmark = () => {
    for (const tr of body.rows) tr.classList.remove("le-drop-above", "le-drop-below");
  };
  const mark = () => {
    unmark();
    if (to !== from) body.querySelector(`tr[data-row="${to}"]`)?.classList.add(to < from ? "le-drop-above" : "le-drop-below");
  };
  const move = (ev) => {
    const over = document.elementFromPoint(ev.clientX, ev.clientY)?.closest("tr[data-row]");
    if (over && over.parentElement === body) {
      to = Number(over.dataset.row);
    } else if (body.rows.length) {
      // Past either end of the rows: the first or last place.
      const first = body.rows[0].getBoundingClientRect();
      const last = body.rows[body.rows.length - 1].getBoundingClientRect();
      if (ev.clientY < first.top) to = Number(body.rows[0].dataset.row);
      else if (ev.clientY > last.bottom) to = Number(body.rows[body.rows.length - 1].dataset.row);
    }
    mark();
  };
  const done = (ev) => {
    handle.releasePointerCapture?.(e.pointerId);
    handle.removeEventListener("pointermove", move);
    handle.removeEventListener("pointerup", done);
    handle.removeEventListener("pointercancel", done);
    row.classList.remove("le-row-dragging");
    // The line goes either way: the rows are reused after the move (keyed
    // by position), so one left on would stay on whichever row lands there.
    unmark();
    if (ev.type !== "pointercancel" && to !== from) send({ t: "row_move", key: keyOf(row), from, to });
  };
  handle.setPointerCapture?.(e.pointerId);
  handle.addEventListener("pointermove", move);
  handle.addEventListener("pointerup", done);
  handle.addEventListener("pointercancel", done);
});

// Focus leaving the editor altogether (menus keep it, see mousedown in
// mod.rs): editing stops.
root.addEventListener("focusout", () => {
  setTimeout(() => { if (!root.contains(document.activeElement)) send({ t: "left" }); }, 0);
});

// A press anywhere outside an open menu closes it.
document.addEventListener("mousedown", (e) => {
  if (menuOpen && !(e.target.closest && e.target.closest(".le-menu, .le-plus, .le-col-menu"))) send({ t: "dismiss" });
}, true);

// Focuses block `key`'s text box (or `cell`, [row, col], in its grid) once
// it's drawn with the text Rust has (`len` units: a box whose text was just
// changed shows the old text for a frame), then selects `start..end`.
function focusBlock({ key, cell, start, end, len }, tries) {
  const id = cell ? `${init.id}-b${key}-r${cell[0]}-c${cell[1]}` : `${init.id}-b${key}`;
  const ta = document.getElementById(id);
  if (!ta || (valueOf(ta).length !== len && tries < 30)) {
    if (tries < 30) requestAnimationFrame(() => focusBlock({ key, cell, start, end, len }, tries + 1));
    return;
  }
  ta.focus({ preventScroll: true });
  if (!isBox(ta)) {
    ta.setSelectionRange(start, end);
    grow(ta);
  }
  const box = ta.getBoundingClientRect();
  if (box.top < 0 || box.bottom > window.innerHeight) ta.scrollIntoView({ block: "nearest" });
}

while (true) {
  const msg = await dioxus.recv();
  if (msg.t === "focus") focusBlock(msg, 0);
  else if (msg.t === "menu") {
    menuOpen = msg.open;
    if (menuOpen) requestAnimationFrame(() => root.querySelector(".le-menu-item-on")?.scrollIntoView({ block: "nearest" }));
  } else if (msg.t === "pick_picture") {
    // Still within the key press or click that chose `/image`, so the
    // browser lets the file box open.
    root.querySelector(".le-picture")?.click();
  }
}
