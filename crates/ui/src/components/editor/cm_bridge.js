// The browser's half of the CodeMirror Markdown editor (editor/code.rs): it
// loads the editor (assets/markdown/, built from crates/ui/js) into its box
// and passes messages between it and Rust, which owns the text. Like the
// LaTeX space's bridge (pages/board/latex/bridge.js).
//
// Rust sends { t: "init", mount, base, text, rev, readOnly, placeholder, wiki, anchors }
// first, then:
//   offer     { seq, rev, changes }: others' changes to the text as of
//             `rev` (text_sync.rs). Taken in if the editor's still at
//             `rev` with no typing waiting; else its typing goes instead,
//             and Rust offers again.
//   reset     { text, rev }: start over from `text`, typing not sent
//             dropped
//   readonly  { on }: whether it can be typed in
//   anchors   { list }: the headings' anchors, as the text has them now
//   rendered  { items: [{ key, html }] }: what a render asked for
//   flush     forget what's been rendered (links' titles came in)
//   wiki      { links: [[titleKey, href], …] | null }
//   tabled    { key, src, row, col }: a table change done
//   menu      { seq, menu }: what a menu lists
//   edit      { seq, edit }: what a menu choice or shortcut does
//   picture   { markdown }: `/image`'s picture, uploaded
//   start     put the cursor at the top
//   destroy
// and hears back:
//   mounted   the editor's in its box (out of sight until `ready`)
//   ready     its first look is in: show it
//   typed     { rev, changes }: typing since the last, as changes to the
//             text at `rev` ([from, to, insert] each, UTF-16 units)
//   shown     { seq } an offer the editor took in
//   render    { items: [{ key, src }] }: Markdown to render
//   open      { href }: a link in the app to follow
//   table     { key, src, op, row, col, to }: a change to a table to make
//   menu, pick, shortcut  { seq, … }: questions about the menus
//                         (code/menus.rs), answered by seq
//   leave     focus left it
//   failed    { message } the editor couldn't load
// The longest the editor stays out of sight for its first look to come in.
const SETTLE_MS = 500;
const init = await dioxus.recv();
const send = (msg) => { try { dioxus.send(msg); } catch (_) {} };
let mod;
try {
  mod = await import(init.base + "/editor.js");
} catch (e) {
  send({ t: "failed", message: String(e && e.message || e) });
  return;
}
// Its box. In the browser it's on the page before this runs; in the apps
// Dioxus sends the page's changes by another way than it runs this, and
// the box can come a moment later. Given up on if it never does (the
// editor closed first).
const el = document.getElementById(init.mount) || await new Promise((resolve) => {
  const done = (found) => {
    watch.disconnect();
    clearTimeout(timer);
    resolve(found);
  };
  const watch = new MutationObserver(() => {
    const found = document.getElementById(init.mount);
    if (found) done(found);
  });
  watch.observe(document, { childList: true, subtree: true });
  const timer = setTimeout(() => done(null), 10000);
});
if (!el) {
  send({ t: "failed", message: "its box never showed up" });
  return;
}
el.replaceChildren();

// What's happened to the text, counted as Rust counts it: each set of
// changes typed, and each offer taken in.
let rev = init.rev || 0;
const editor = mod.mountMarkdown(el, {
  text: init.text,
  placeholder: init.placeholder,
  readOnly: init.readOnly,
  onChanges: (changes) => {
    send({ t: "typed", rev, changes });
    rev += 1;
  },
  wiki: init.wiki,
  anchors: init.anchors,
  onBlur: () => send({ t: "leave" }),
  onRender: (items) => send({ t: "render", items }),
  onOpen: (href) => send({ t: "open", href }),
  ops: init.ops,
  onTable: (request) => send({ t: "table", ...request }),
  onAsk: (msg) => send(msg),
  // `/image`: the file box Rust put next to the editor.
  onPicture: () => document.getElementById(init.mount + "-picture")?.click(),
});
// Ready (and shown) once its first look is in, so it doesn't show half
// drawn and then change: what Rust renders for it comes through the loop
// below meanwhile.
send({ t: "mounted" });
editor.settled(SETTLE_MS).then(() => send({ t: "ready" }));

while (true) {
  const msg = await dioxus.recv();
  if (msg.t === "offer") {
    // Typing waiting goes first; the offer that comes back has it in.
    if (editor.hasTyping()) {
      editor.flush();
      continue;
    }
    if (msg.rev !== rev || !editor.applyChanges(msg.changes)) continue;
    rev += 1;
    send({ t: "shown", seq: msg.seq });
  } else if (msg.t === "anchors") {
    editor.setAnchors(msg.list);
  } else if (msg.t === "readonly") {
    editor.setReadOnly(msg.on);
  } else if (msg.t === "reset") {
    editor.setText(msg.text);
    rev = msg.rev;
  } else if (msg.t === "rendered") {
    editor.setRendered(msg.items);
  } else if (msg.t === "tabled") {
    editor.tableDone(msg.key, msg.src, msg.row, msg.col);
  } else if (msg.t === "menu") {
    editor.answer(msg.seq, msg.menu);
  } else if (msg.t === "edit") {
    editor.answer(msg.seq, msg.edit);
  } else if (msg.t === "picture") {
    editor.insertPicture(msg.markdown);
  } else if (msg.t === "flush") {
    editor.clearRendered();
  } else if (msg.t === "wiki") {
    editor.setWiki(msg.links);
  } else if (msg.t === "start") {
    editor.focusStart();
  } else if (msg.t === "destroy") {
    editor.destroy();
    return;
  }
}
