// The browser's half of a LaTeX document's page (latex/doc.rs): it loads
// the editor and PDF viewer (assets/latex/, built from crates/ui/js/latex)
// and passes messages between them and Rust, which owns the files and
// their shared documents (page_sync.rs's DocSync).
//
// Rust sends { t: "init", editor, pdf, base } first, then:
//   open       a file to edit: { path, text, readOnly } (a fresh editor)
//   offer      everything known for the open file: { text }. Shown unless
//              there's typing Rust hasn't heard yet; then that goes
//              instead, and Rust offers again.
//   readonly   { on }
//   complete   { cites: [{ key, title, authors, year }], labels: [..] }
//   diagnostics { list: [{ line, severity, message }] } for the open file
//   goto       { line }
//   pdf        { url } (load, keeping the reader's place), or url null
//   zoom       { by: "in" | "out" | "fit" }
// and hears back:
//   ready      once the editor's modules are in
//   typed      { text } the open file as it now reads
//   shown      { text } an offer the editor took in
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
// The text Rust last knew the editor to show: what it sent last, or the
// last offer taken in. Anything else in the editor is typing on its way.
let known = "";
let completions = { cites: [], labels: [] };
let viewer = null;

const typed = (text) => {
  known = text;
  send({ t: "typed", text });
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
    known = msg.text;
    editor = editorMod.mountEditor(el, {
      text: msg.text,
      path: msg.path,
      readOnly: msg.readOnly,
      completions,
      onChange: typed,
      onSave: () => send({ t: "save" }),
    });
  } else if (msg.t === "offer") {
    if (!editor) continue;
    const now = editor.getText();
    if (now !== known) {
      typed(now);
      continue;
    }
    editor.setText(msg.text);
    known = editor.getText();
    send({ t: "shown", text: msg.text });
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
    editor?.destroy();
    viewer?.destroy();
    editor = viewer = null;
    return;
  }
}
