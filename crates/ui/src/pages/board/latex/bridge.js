// The browser's half of a LaTeX document's page (latex/doc.rs): it loads
// the editor and PDF viewer (assets/latex/, built from crates/ui/js)
// and passes messages between them and Rust, which owns the files and
// their shared documents (page_sync.rs's DocSync).
//
// Rust sends { t: "init", editor, pdf, base } first, then:
//   open       a file to edit: { path, text, rev, readOnly } (a fresh
//              editor)
//   offer      { seq, rev, changes }: others' changes to the open file as
//              of `rev` (text_sync.rs). Taken in if the editor's still at
//              `rev` with no typing waiting; else its typing goes instead,
//              and Rust offers again.
//   readonly   { on }
//   complete   { cites: [{ key, title, authors, year }], labels: [..] }
//   diagnostics { list: [{ line, severity, message }] } for the open file
//   goto       { line }
//   pdf        { url } (load, keeping the reader's place), or url null
//   zoom       { by: "in" | "out" | "fit" }
//   carets     { rev, list }: others' carets in the open file,
//              { anchor, head, name, color } each, as of `rev`: shown if
//              the editor's still at it with no typing waiting
// and hears back:
//   ready      once the editor's modules are in
//   typed      { rev, changes }: typing since the last, as changes to the
//              open file at `rev` ([from, to, insert] each, UTF-16 units)
//   shown      { seq } an offer the editor took in
//   caret      { rev, sel }: where the selection is, [anchor, head] in the
//              open file at `rev`, or null once focus has left; when it
//              moves, the rev moves on, and every `caretEvery` ms besides
//   save       Ctrl/Cmd+S
//   failed     { message } the modules couldn't load
const init = await dioxus.recv();
const send = (msg) => { try { dioxus.send(msg); } catch (_) {} };
let editorMod, pdfMod;
try {
  [editorMod, pdfMod] = await Promise.all([import(init.base + "/editor.js"), import(init.base + "/pdf.js")]);
} catch (e) {
  send({ t: "failed", message: String(e && e.message || e) });
  return;
}

let editor = null;
// What's happened to the open file's text, counted as Rust counts it:
// each set of changes typed, and each offer taken in.
let rev = 0;
let completions = { cites: [], labels: [] };
let viewer = null;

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
// Said again now and then while it's here, so others' copy doesn't lapse.
const caretTimer = setInterval(() => sayCaret(true), init.caretEvery || 15000);

const typed = (changes) => {
  send({ t: "typed", rev, changes });
  rev += 1;
  sayCaret(false);
};

function mountPdf() {
  const el = document.getElementById(init.pdf);
  if (!el || viewer) return viewer;
  viewer = pdfMod.mountPdf(el, { workerUrl: init.base + "/pdf.worker.js" });
  return viewer;
}

send({ t: "ready" });

while (true) {
  const msg = await dioxus.recv();
  if (msg.t === "open") {
    if (editor) editor.destroy();
    editor = null;
    const el = document.getElementById(init.editor);
    if (!el) continue;
    el.replaceChildren();
    rev = msg.rev;
    editor = editorMod.mountEditor(el, {
      text: msg.text,
      path: msg.path,
      readOnly: msg.readOnly,
      completions,
      onChanges: typed,
      onSelection: () => sayCaret(false),
      onSave: () => send({ t: "save" }),
    });
    saidCaret = null;
  } else if (msg.t === "offer") {
    if (!editor) continue;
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
    if (editor && msg.rev === rev && !editor.hasTyping()) editor.setCarets(msg.list);
  } else if (msg.t === "close") {
    if (editor) editor.destroy();
    editor = null;
    document.getElementById(init.editor)?.replaceChildren();
  } else if (msg.t === "readonly") {
    editor?.setReadOnly(msg.on);
  } else if (msg.t === "complete") {
    completions = { cites: msg.cites || [], labels: msg.labels || [] };
    editor?.setCompletions(completions);
  } else if (msg.t === "diagnostics") {
    editor?.setDiagnostics(msg.list || []);
  } else if (msg.t === "goto") {
    editor?.goTo(msg.line);
  } else if (msg.t === "pdf") {
    const v = mountPdf();
    if (v && msg.url) v.load(msg.url).catch(() => {});
  } else if (msg.t === "zoom") {
    const v = mountPdf();
    if (!v) continue;
    if (msg.by === "in") v.zoomIn();
    else if (msg.by === "out") v.zoomOut();
    else v.setZoom("fit-width");
  } else if (msg.t === "destroy") {
    clearInterval(caretTimer);
    editor?.destroy();
    viewer?.destroy();
    editor = viewer = null;
    return;
  }
}
