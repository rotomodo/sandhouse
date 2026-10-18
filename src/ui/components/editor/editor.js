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
const keyOf = (el) => Number(el.closest("[data-key]").dataset.key);

function grow(el) {
  if (!grows || !el) return;
  el.style.height = "auto";
  el.style.height = el.scrollHeight + "px";
}

// Where the cursor at `pos` sits, relative to the textarea's block, from a
// hidden copy of the textarea laid out the same way.
function caretXY(ta, pos) {
  const cs = getComputedStyle(ta);
  const copy = document.createElement("div");
  for (const p of ["boxSizing", "width", "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
    "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth", "fontFamily", "fontSize",
    "fontWeight", "fontStyle", "letterSpacing", "lineHeight", "textTransform", "wordSpacing", "textIndent", "tabSize"]) {
    copy.style[p] = cs[p];
  }
  Object.assign(copy.style, { position: "absolute", visibility: "hidden", whiteSpace: "pre-wrap", overflowWrap: "break-word", top: "0", left: "0" });
  copy.textContent = ta.value.slice(0, pos);
  const mark = document.createElement("span");
  mark.textContent = ta.value.slice(pos, pos + 1) || ".";
  copy.appendChild(mark);
  ta.parentElement.appendChild(copy);
  const line = parseFloat(cs.lineHeight) || parseFloat(cs.fontSize) * 1.5 || 22;
  const at = { x: ta.offsetLeft + mark.offsetLeft, y: ta.offsetTop + mark.offsetTop + line };
  copy.remove();
  return at;
}

root.addEventListener("keydown", (e) => {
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

root.addEventListener("input", (e) => {
  const ta = input(e.target);
  if (!ta) return;
  grow(ta);
  const at = ta.selectionStart;
  // A `/` at the start of a line or after a space opens the commands.
  if (e.inputType === "insertText" && e.data === "/" && (at === 1 || /\s/.test(ta.value[at - 2]))) {
    const { x, y } = caretXY(ta, at - 1);
    send({ t: "slash", key: keyOf(ta), value: ta.value, at: at - 1, x, y });
  } else if (menuOpen) {
    send({ t: "caret", key: keyOf(ta), value: ta.value, at });
  }
});

// Right-click on selected text: the formatting menu, instead of the
// browser's.
root.addEventListener("contextmenu", (e) => {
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
  if (!shown || !root.contains(shown) || !sel || sel.isCollapsed || sel.rangeCount === 0) return;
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

// A click on rendered text: edit that block, with the cursor about where
// the click was. Not for links, boxes and buttons, or after selecting text
// to copy it.
root.addEventListener("click", (e) => {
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
  send({ t: "click", key: keyOf(shown), before, rendered: shown.textContent });
});

// Focus leaving the editor altogether (menus keep it, see mousedown in
// mod.rs): editing stops.
root.addEventListener("focusout", () => {
  setTimeout(() => { if (!root.contains(document.activeElement)) send({ t: "left" }); }, 0);
});

// A press anywhere outside an open menu closes it.
document.addEventListener("mousedown", (e) => {
  if (menuOpen && !(e.target.closest && e.target.closest(".le-menu, .le-plus"))) send({ t: "dismiss" });
}, true);

// Focuses block `key`'s text box once it's drawn with the text Rust has
// (`len` units: a box whose text was just changed shows the old text for a
// frame), then selects `start..end`.
function focusBlock(key, start, end, len, tries) {
  const ta = document.getElementById(`${init.id}-b${key}`);
  if (!ta || (ta.value.length !== len && tries < 30)) {
    if (tries < 30) requestAnimationFrame(() => focusBlock(key, start, end, len, tries + 1));
    return;
  }
  ta.focus({ preventScroll: true });
  ta.setSelectionRange(start, end);
  grow(ta);
  const box = ta.getBoundingClientRect();
  if (box.top < 0 || box.bottom > window.innerHeight) ta.scrollIntoView({ block: "nearest" });
}

while (true) {
  const msg = await dioxus.recv();
  if (msg.t === "focus") focusBlock(msg.key, msg.start, msg.end, msg.len, 0);
  else if (msg.t === "menu") {
    menuOpen = msg.open;
    if (menuOpen) requestAnimationFrame(() => root.querySelector(".le-menu-item-on")?.scrollIntoView({ block: "nearest" }));
  }
}
