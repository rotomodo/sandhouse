// The browser's half of the CodeMirror Markdown editor (editor/code.rs): it
// loads the editor (assets/markdown/, built from crates/ui/js) into its box
// and passes messages between it and Rust, which owns the text. Like the
// LaTeX space's bridge (pages/board/latex/bridge.js).
//
// Rust sends { t: "init", mount, base, text, rev, readOnly, placeholder, wiki, anchors, items }
// first, then:
//   offer     { seq, rev, changes }: others' changes to the text as of
//             `rev` (text_sync.rs). Taken in if the editor's still at
//             `rev` with no typing waiting; else its typing goes instead,
//             and Rust offers again.
//   reset     { text, rev }: start over from `text`, typing not sent
//             dropped
//   readonly  { on }: whether it can be typed in
//   anchors   { list }: the headings' anchors, as the text has them now
//   items     { items }: its links to other things, as looked up now
//   wiki      { links: [[titleKey, href], …] | null }
//   menu      { seq, menu }: what a menu lists
//   edit      { seq, edit }: what a menu choice or shortcut does
//   picture   { markdown }: `/image`'s picture, uploaded
//   carets    { rev, list }: others' carets, { anchor, head, name, color }
//             each, in the text as of `rev`: shown if the editor's still
//             at it with no typing waiting
//   start     put the cursor at the top
//   destroy
// and hears back:
//   mounted   the editor's in its box (out of sight until `ready`)
//   ready     its first look is in: show it
//   typed     { rev, changes }: typing since the last, as changes to the
//             text at `rev` ([from, to, insert] each, UTF-16 units)
//   shown     { seq } an offer the editor took in
//   caret     { rev, sel }: where the selection is, [anchor, head] in the
//             text at `rev`, or null once focus has left; when it moves,
//             the rev moves on, and every `caretEvery` ms besides
//   open      { href }: a link in the app to follow
//   menu, pick, shortcut  { seq, … }: questions about the menus
//                         (code/menus.rs), answered by seq
//   leave     focus left it
//   failed    { message } the editor couldn't load
// The longest the editor stays out of sight for what it draws with (KaTeX,
// its Rust) to load, when it opens before they have.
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
// Its box: one with its id that no other editor holds, marked as this
// one's. In the browser the id is shared by editors of the same kind (it
// must match the server's render), and the box is on the page before this
// runs. In the apps the id is this editor's alone (`mount_id` in code.rs):
// Dioxus sends the page's changes by another way than it runs this, so a
// closed editor's box can still be there, let go of, and the box can come
// a moment later. Given up on if it never does (the editor closed first).
const TAKEN = "cmTaken";
const take = () => {
  for (const found of document.querySelectorAll(`[id="${CSS.escape(init.mount)}"]`)) {
    if (!found.dataset[TAKEN]) {
      found.dataset[TAKEN] = "1";
      return found;
    }
  }
  return null;
};
const el = take() || await new Promise((resolve) => {
  const done = (found) => {
    watch.disconnect();
    clearTimeout(timer);
    resolve(found);
  };
  const watch = new MutationObserver(() => {
    const found = take();
    if (found) done(found);
  });
  // Attributes too: a box let go of (`destroy`) can be taken again.
  watch.observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-cm-taken"] });
  const timer = setTimeout(() => done(null), 10000);
});
if (!el) {
  send({ t: "failed", message: "its box never showed up" });
  return;
}
// The text as the server drew it (`markdown::editor_html`), showing since
// the page came: it stays till the editor's drawn the same, laid out over
// it out of sight (`host`), then the editor takes its place in one frame.
const drawn = el.querySelector(":scope > .le-ssr");
let host = el;
if (drawn) {
  host = document.createElement("div");
  host.className = "le-code-over";
  el.style.position = "relative";
  el.style.visibility = "visible";
  el.appendChild(host);
} else {
  el.replaceChildren();
}

// What's happened to the text, counted as Rust counts it: each set of
// changes typed, and each offer taken in.
let rev = init.rev || 0;
// Where the selection is, for others: only once what's typed has gone (it
// has to be in the text Rust has at `rev`); the last said, so it isn't
// said again for nothing.
let saidCaret = null;
const sayCaret = (again) => {
  if (!editor || editor.hasTyping()) return;
  const sel = editor.selection();
  const said = sel ? `${rev}:${sel}` : "";
  if (said === saidCaret && !(again && sel)) return;
  saidCaret = said;
  send({ t: "caret", rev, sel });
};
const editor = mod.mountMarkdown(host, {
  text: init.text,
  placeholder: init.placeholder,
  readOnly: init.readOnly,
  onChanges: (changes) => {
    send({ t: "typed", rev, changes });
    rev += 1;
    sayCaret(false);
  },
  onSelection: () => sayCaret(false),
  wiki: init.wiki,
  items: init.items,
  anchors: init.anchors,
  onBlur: () => send({ t: "leave" }),
  onOpen: (href) => send({ t: "open", href }),
  ops: init.ops,
  onAsk: (msg) => send(msg),
  // `/image`: the file box Rust put next to the editor (its sibling, not
  // looked up by id, which another editor's can share).
  onPicture: () => el.parentElement?.querySelector(":scope > .le-picture")?.click(),
});
// Shown once it's drawn as it'll stay (`isSettled`): at once, unless what it
// draws with is still loading. It shows itself, in the frame it's drawn in,
// rather than waiting on Rust to; Rust hears it's ready after.
send({ t: "mounted" });
const show = () => {
  if (drawn?.isConnected) {
    drawn.remove();
    host.className = "";
    el.style.position = "";
  }
  el.style.visibility = "visible";
  el.style.pointerEvents = "auto";
  send({ t: "ready" });
};
// "On this page" asks the box (`reader.rs`).
if (host !== el) el.shGoto = (anchor) => host.shGoto?.(anchor) ?? false;
if (editor.isSettled()) show();
else editor.settled(SETTLE_MS).then(show);
// Said again now and then while it's here, so others' copy doesn't lapse.
const caretTimer = init.caretEvery ? setInterval(() => sayCaret(true), init.caretEvery) : null;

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
    sayCaret(false);
  } else if (msg.t === "carets") {
    if (msg.rev === rev && !editor.hasTyping()) editor.setCarets(msg.list);
  } else if (msg.t === "anchors") {
    editor.setAnchors(msg.list);
  } else if (msg.t === "readonly") {
    editor.setReadOnly(msg.on);
  } else if (msg.t === "reset") {
    editor.setText(msg.text);
    rev = msg.rev;
    editor.setCarets([]);
    sayCaret(false);
  } else if (msg.t === "menu") {
    editor.answer(msg.seq, msg.menu);
  } else if (msg.t === "edit") {
    editor.answer(msg.seq, msg.edit);
  } else if (msg.t === "picture") {
    editor.insertPicture(msg.markdown);
  } else if (msg.t === "items") {
    editor.setItems(msg.items);
  } else if (msg.t === "wiki") {
    editor.setWiki(msg.links);
  } else if (msg.t === "start") {
    editor.focusStart();
  } else if (msg.t === "destroy") {
    clearInterval(caretTimer);
    editor.destroy();
    if (host !== el) {
      delete el.shGoto;
      host.remove();
    }
    delete el.dataset[TAKEN];
    return;
  }
}
