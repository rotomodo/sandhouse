// Numbered lists keep counting: a line added or taken out of one (Enter,
// deleting an item, pasting lines in), or an item's number deleted,
// renumbers the items after it. A list
// numbered all the same (`1.` `1.` `1.`, which Markdown counts up itself)
// is left so.
//
// Plain functions over a CodeMirror `Text` (`line(n).text`, `lines`), so
// they can be tried without an editor.

// An ordered item's start: its indent, number and `.` or `)`.
const ORDERED = /^(\s*)(\d{1,9})([.)])( +|$)/;

// The ordered item `text` starts, if it does: its indent's width, number,
// delimiter, and where the number is in the line.
export function orderedItem(text) {
  const found = ORDERED.exec(text);
  if (!found) return null;
  const width = found[1].length;
  return { width, n: Number(found[2]), delim: found[3], from: width, to: width + found[2].length };
}

const indentOf = (text) => /^\s*/.exec(text)[0].length;

// What starts a block of its own rather than carrying on a paragraph:
// a heading, quote, list item, code fence, table row or rule.
const BLOCK = /^\s*(#|>|[-*+](\s|$)|\d{1,9}[.)](\s|$)|```|~~~|\||(\*\s*){3,}$|(-\s*){3,}$|(_\s*){3,}$)/;

// The line numbers of the items in the ordered list that line `lineNo`
// starts an item of, top to bottom: those at its indent with its
// delimiter, with only blank lines, ones indented further (an item's own
// lines, lists in it) and a paragraph's carried-on lines between. Null if
// the line isn't an item.
export function listItems(doc, lineNo) {
  const item = orderedItem(doc.line(lineNo).text);
  if (!item) return null;
  const sibling = (n) => {
    const other = orderedItem(doc.line(n).text);
    return !!other && other.width === item.width && other.delim === item.delim;
  };
  const between = (n) => {
    const text = doc.line(n).text;
    if (!text.trim() || indentOf(text) > item.width) return true;
    // Markdown's lazy lines: right under a line of the item, not a block.
    return n > 1 && !!doc.line(n - 1).text.trim() && !BLOCK.test(text);
  };
  let first = lineNo;
  for (let n = lineNo - 1; n >= 1; n--) {
    if (sibling(n)) first = n;
    else if (!between(n)) break;
  }
  const items = [];
  for (let n = first; n <= doc.lines; n++) {
    if (sibling(n)) items.push(n);
    else if (!between(n)) break;
  }
  return items;
}

const numbers = (doc, items) => items.map((n) => orderedItem(doc.line(n).text).n);
const allSame = (list) => list.length > 1 && list.every((n) => n === list[0]);

// The number for a new item after line `lineNo`'s: the next one, or the
// same if the list is numbered all the same.
export function nextNumber(doc, lineNo) {
  const item = orderedItem(doc.line(lineNo).text);
  const items = listItems(doc, lineNo);
  const at = items.indexOf(lineNo);
  if (at > 0 && orderedItem(doc.line(items[at - 1]).text).n === item.n) return item.n;
  return item.n + 1;
}

// After a change that added or took out lines, or an item's number: the edits (in the new
// text) that renumber the lists it touched, counting up from where each
// started before it. `changes` is a `ChangeSet` from `old` to `doc`;
// `skip(pos)` says a position's in code, where nothing's a list.
export function renumber(old, doc, changes, skip) {
  const touched = new Set();
  changes.iterChanges((fromA, toA, fromB, toB, inserted) => {
    const lines = inserted.lines > 1 || old.sliceString(fromA, toA).includes("\n");
    // Or an item's number taken off (Backspace after it).
    const unmarked = orderedItem(old.lineAt(fromA).text) && !orderedItem(doc.lineAt(fromB).text);
    if (!lines && !unmarked) return;
    const last = doc.lineAt(toB).number;
    for (const n of [doc.lineAt(fromB).number, last, last + 1]) {
      if (n <= doc.lines) touched.add(n);
    }
  });
  const inverse = changes.invertedDesc;
  const done = new Set();
  const edits = [];
  for (const n of touched) {
    const line = doc.line(n);
    if (skip(line.from)) continue;
    const items = listItems(doc, n);
    if (!items || done.has(items[0])) continue;
    done.add(items[0]);
    const now = numbers(doc, items);
    if (allSame(now)) continue;
    // Where the list started before: its first item may be what went.
    const head = orderedItem(doc.line(items[0]).text);
    let start = head.n;
    const before = old.lineAt(inverse.mapPos(doc.line(items[0]).from, -1));
    const was = orderedItem(before.text);
    if (was && was.width === head.width && was.delim === head.delim) {
      const oldItems = listItems(old, before.number);
      const then = numbers(old, oldItems);
      if (allSame(then)) continue;
      start = then[0];
    }
    items.forEach((lineNo, i) => {
      const want = start + i;
      if (now[i] === want) return;
      const at = doc.line(lineNo);
      const item = orderedItem(at.text);
      edits.push({ from: at.from + item.from, to: at.from + item.to, insert: String(want) });
    });
  }
  return edits;
}
