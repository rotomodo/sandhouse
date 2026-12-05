// Clicking a link in the Markdown editor: the one rule, for every place a
// link can show (the text, the app's rendered pieces like a link to a board
// item, and a table's cells), so they all behave alike:
//
// - A link showing as one (the cursor isn't in it, its Markdown hidden)
//   follows on a plain click.
// - Ctrl+click (Cmd on a Mac) follows any link, even one being edited.
// - On a touch screen a tap doesn't follow: it puts the cursor in, and the
//   link's card (editor.js, `linkCard`) has an Open button. Read only,
//   there's no cursor to put in, so a tap follows.
// - Shift and Alt clicks, and other buttons, are left to select text.
//
// Following one goes through `store.open`: a new tab for somewhere else,
// the app's router for the rest.

// The class on anything showing HTML the app's renderer made (a piece, a
// table cell's text): its links follow by `followRendered`, and editor.css
// gives them their look and cursor by it, so every place that follows
// links this way also looks like it does.
export const FOLLOWS = "cm-md-follows";

// A touch screen, where a tap edits rather than follows.
export const coarse = () => !!window.matchMedia?.("(pointer: coarse)").matches;

// Whether `event`, a mousedown on a link, follows it. `showing` says the
// link shows as one (not its Markdown, being edited); `readOnly`, that the
// text can't be edited.
export function follows(event, showing, readOnly = false) {
  if (event.button !== 0 || event.shiftKey || event.altKey) return false;
  if (event.ctrlKey || event.metaKey) return true;
  return showing && (readOnly || !coarse());
}

// A link in what the renderer made (`FOLLOWS`) follows or not on mousedown,
// so the click after it never does: else one that followed would open twice (a second tab, or this
// one going there too), and one that didn't would follow anyway. Listens
// on the editor's own element; the apps' `native::links` leaves these
// links alone for the same reason.
export function keepClicks(dom) {
  dom.addEventListener("click", (event) => {
    if (event.target.closest?.(`.${FOLLOWS} a[href]`)) event.preventDefault();
  });
}

// For HTML the app's renderer made (a piece, a table cell not being
// typed in): if `event` is a mousedown on an `<a>` in it that `follows`,
// follows it and says so; the caller leaves the click alone otherwise.
export function followRendered(event, store) {
  const link = event.target.closest?.("a[href]");
  if (!link || !follows(event, true, !!store.readOnly?.())) return false;
  event.preventDefault();
  event.stopPropagation();
  store.open(link.getAttribute("href") || "");
  return true;
}
