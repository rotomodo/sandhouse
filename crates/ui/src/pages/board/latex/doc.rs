//! `/boards/<id>/latex/<doc>`: a LaTeX document, Overleaf style. Its files
//! on the left (new, upload, rename, delete, which one's compiled), the
//! open file in the editor in the middle, the PDF on the right with what
//! the last compile said under it; clicking an error goes to its line.
//!
//! The editor and the PDF viewer are JavaScript (CodeMirror and pdf.js,
//! bundled in `assets/latex/`), driven through `bridge.js`.
//!
//! The title, the main file and the text files are the document's
//! (`LATEX`), on this device (`device_docs`): they open, and change, with
//! no connection in the apps, and go to the server with the board's next
//! push. Text files are edited by everyone at once, as pages are
//! (`SharedText`): the editor says what the file reads after each pause
//! in typing, which is made into edits, and everyone else's are merged in,
//! which the editor shows unless there's typing it hasn't passed on yet.
//! Uploaded files (figures, fonts) and compiles are the server's
//! (`api::latex`), fetched when the gateway says so (`Topic::Latex`).

use chrono::{DateTime, Utc};
use dioxus::{document::Eval, prelude::*};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::super::{PaneHeader, page::SpaceCrumb, pages_space::when_edited, space::space_route, use_board};
use super::refs::RefsDialog;
use crate::components::editor::{
    shared_text::{Hooks, SharedText, use_shared_text},
    text_sync::Offer,
};
use crate::{
    Route,
    components::{
        ConfirmAction, Dropdown, DropdownAction, DropdownSeparator, ErrorLine, Loading, NotHere, TitleField,
        TrashedBanner, ago, download,
        icon::{self, Icon},
        take_picked_files, use_mutation,
    },
    device_docs::{DeviceDocs, use_doc},
    error_text,
    gateway::use_topic,
    sleep,
};
use models::text_changes::Change;
use models::{
    board::Permission,
    collab::DocOf,
    gateway::Topic,
    latex::{
        Build, CompileStatus, Diagnostic, LATEX, LatexDoc, LatexFile, LatexProject, LatexRef, MAX_TITLE, MAX_UPLOAD,
        ProjectText, Severity, check_path, clean_path, is_text_path,
    },
    sync::DocMeta,
};

const BRIDGE: &str = include_str!("bridge.js");
/// The editor's and the PDF viewer's modules, and pdf.js's worker.
const MODULES: Asset = asset!("/assets/latex", AssetOptions::folder());

/// How long news gathers before the document's uploads and last compile
/// are fetched again.
const REFRESH_MS: u32 = 1_200;
/// How often uploads and compiles are looked for without the gateway.
const UPLOADS_POLL_MS: u32 = 15_000;

const EDITOR_ID: &str = "lx-editor";
const PDF_ID: &str = "lx-pdf";

/// What the bridge is told.
#[derive(Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum ToJs<'a> {
    Init {
        editor: &'a str,
        pdf: &'a str,
        base: String,
    },
    Open {
        path: &'a str,
        text: &'a str,
        /// The text's rev (`text_sync`): what its first typing is at.
        rev: u64,
        #[serde(rename = "readOnly")]
        read_only: bool,
    },
    /// Others' changes to the open file as of `rev`, to take in unless
    /// there's typing it hasn't sent (`text_sync::Offer`).
    Offer {
        seq: u64,
        rev: u64,
        changes: &'a [Change],
    },
    Close,
    Readonly {
        on: bool,
    },
    Complete {
        cites: Vec<Cite<'a>>,
        labels: Vec<String>,
    },
    Diagnostics {
        list: Vec<Mark<'a>>,
    },
    Goto {
        line: u32,
    },
    Pdf {
        url: String,
    },
    Zoom {
        by: &'static str,
    },
    Destroy,
}

#[derive(Serialize)]
struct Cite<'a> {
    key: &'a str,
    title: &'a str,
    authors: &'a str,
    year: &'a str,
}

#[derive(Serialize)]
struct Mark<'a> {
    line: u32,
    severity: Severity,
    message: &'a str,
}

/// What it says.
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum FromJs {
    Ready,
    /// Typing since the last, as changes to the open file at `rev`.
    Typed {
        rev: u64,
        changes: Vec<Change>,
    },
    /// Offer `seq` taken in.
    Shown {
        seq: u64,
    },
    Save,
    Failed {
        message: String,
    },
}

/// The built PDF, for the PDF pane (pdf.js fetches it). A path on the
/// server, which in the apps the web view gets through the signed-in proxy
/// (`native::use_api_proxy`), as it does pictures: the server's full
/// address would go without the session.
fn pdf_url(board: Uuid, doc: Uuid, built_at: DateTime<Utc>) -> String {
    format!("/api/boards/{board}/latex/{doc}/pdf?v={}", built_at.timestamp_millis())
}

/// A file's contents, as a path on the server: for a picture's `src` (in
/// the apps through the signed-in proxy, as `pdf_url`), and for
/// `components::download`.
fn raw_path(board: Uuid, doc: Uuid, path: &str) -> String {
    let path: String = url_escape(path);
    format!("/api/boards/{board}/latex/{doc}/raw?path={path}")
}

fn url_escape(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The `\label{…}`s in `text`, for `\ref{` to offer.
fn labels_in(text: &str) -> Vec<String> {
    let mut labels = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("\\label{") {
        rest = &rest[at + "\\label{".len()..];
        if let Some(end) = rest.find('}') {
            let label = rest[..end].trim();
            if !label.is_empty() && label.len() < 200 && !labels.iter().any(|it| it == label) {
                labels.push(label.to_owned());
            }
            rest = &rest[end..];
        }
    }
    labels
}

fn is_picture(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp"].iter().any(|ext| lower.ends_with(ext))
}

/// The document's page and everything on it. `Copy`, so every handler can
/// hold it.
#[derive(Clone, Copy, PartialEq)]
struct Work {
    board: Uuid,
    doc: Uuid,
    docs: DeviceDocs,
    /// Its uploads and last compile, as the server has them (its text
    /// files are the device's).
    server: Signal<Option<LatexDoc>>,
    js: Signal<Option<Eval>>,
    /// The bridge has its modules in.
    ready: Signal<bool>,
    /// The file open, by path.
    open: Signal<Option<String>>,
    /// The open file's text while it's a text file, edited together: what
    /// the editor shows, as far as this side knows, is its `shown`.
    text: SharedText,
    refreshing: Signal<bool>,
    compiling: Signal<bool>,
    /// What went wrong with the last compile request (not the compile's
    /// own errors, which are in its `Build`).
    compile_error: Signal<Option<String>>,
    /// When the PDF showing was made.
    pdf_at: Signal<Option<DateTime<Utc>>>,
    refs: Signal<Vec<LatexRef>>,
    /// A line to go to once the file being opened is in the editor.
    goto: Signal<Option<u32>>,
    can_edit: Signal<bool>,
    failed: Signal<Option<String>>,
}

impl Work {
    /// The document as it is on this device.
    fn project(self) -> Option<LatexProject> {
        self.docs.peek_value(self.board, self.doc)
    }

    /// Its files: the text files on this device, and the uploads the
    /// server has.
    fn files(self) -> Vec<LatexFile> {
        let project = self.project();
        let server = self.server.peek();
        all_files(project.as_ref(), server.as_ref())
    }

    fn send(self, msg: ToJs) {
        if let Some(js) = *self.js.peek() {
            let _ = js.send(msg);
        }
    }

    fn handle(self, msg: FromJs) {
        match msg {
            FromJs::Ready => {
                let mut ready = self.ready;
                ready.set(true);
                self.send_completions();
                self.show_build();
                let path = self.open.peek().clone();
                if let Some(path) = path {
                    self.start_file(&path);
                }
            }
            FromJs::Typed { rev, changes } => self.text.typed(rev, changes),
            FromJs::Shown { seq } => self.text.took(seq),
            FromJs::Save => self.compile(),
            FromJs::Failed { message } => {
                let mut failed = self.failed;
                failed.set(Some(format!("The editor couldn't load ({message}). Reload the page to try again.")));
            }
        }
    }

    /// Opens `path`: a text file in the editor, anything else as a preview.
    fn open_path(self, path: String) {
        if self.open.peek().as_deref() == Some(path.as_str()) {
            return;
        }
        self.leave();
        let mut open = self.open;
        open.set(Some(path.clone()));
        if *self.ready.peek() {
            self.start_file(&path);
        }
    }

    /// The file open, if it's a text file.
    fn file(self) -> Option<Uuid> {
        match self.text.of() {
            Some(DocOf::LatexFile { file, .. }) => Some(file),
            _ => None,
        }
    }

    /// Lets go of the file being left.
    fn leave(self) {
        self.text.switch(None);
    }

    fn start_file(self, path: &str) {
        let file = self.files().into_iter().find(|file| file.path == path);
        match file {
            Some(file) if file.text => self.text.switch(Some(DocOf::LatexFile { doc: self.doc, file: file.id })),
            _ => {
                self.text.switch(None);
                self.send(ToJs::Close);
            }
        }
    }

    /// A text file's document came in: into the editor.
    fn opened(self, text: String, rev: u64) {
        let path = self.open.peek().clone().unwrap_or_default();
        self.send(ToJs::Open { path: &path, text: &text, rev, read_only: !*self.can_edit.peek() });
        self.send_marks();
        self.send_completions();
        let mut goto = self.goto;
        if let Some(line) = goto.take() {
            self.send(ToJs::Goto { line });
        }
    }

    /// The document's uploads and last compile, fetched again once news
    /// has gathered for a moment.
    fn refresh(self) {
        let mut refreshing = self.refreshing;
        if *refreshing.peek() {
            return;
        }
        refreshing.set(true);
        spawn(async move {
            sleep(REFRESH_MS).await;
            refreshing.set(false);
            self.fetch().await;
        });
    }

    async fn fetch(self) {
        let Ok(latest) = api::latex::get_latex_doc(self.board, self.doc).await else {
            return;
        };
        let mut server = self.server;
        server.set(Some(latest));
        self.show_build();
        self.check_open();
    }

    /// After the files changed (here or by someone else): the open file
    /// renamed follows it, and one deleted (or made again) opens the main
    /// file (or the new one).
    fn check_open(self) {
        let Some(project) = self.project() else { return };
        let files = self.files();
        let open = self.open.peek().clone();
        // Renamed: the text file open keeps its id.
        if let Some(now) = self.file().and_then(|file| files.iter().find(|it| it.id == file)) {
            if open.as_deref() != Some(now.path.as_str()) {
                let mut current = self.open;
                current.set(Some(now.path.clone()));
            }
            return;
        }
        match open {
            Some(path) if files.iter().any(|file| file.path == path) => {
                // The same path, but a new text file (deleted and made
                // again), or one that's text now.
                if self.file().is_none() && files.iter().any(|file| file.path == path && file.text) {
                    let mut current = self.open;
                    current.set(None);
                    self.open_path(path);
                }
            }
            // Gone, or nothing open yet.
            _ => self.open_path(project.main),
        }
    }

    /// The last compile's PDF and marks, if it's newer than what's shown.
    fn show_build(self) {
        if !*self.ready.peek() {
            return;
        }
        let build = self.server.peek().as_ref().and_then(|doc| doc.build.clone());
        let Some(build) = build else {
            return;
        };
        let mut pdf_at = self.pdf_at;
        if *pdf_at.peek() == Some(build.built_at) {
            return;
        }
        pdf_at.set(Some(build.built_at));
        if build.has_pdf {
            self.send(ToJs::Pdf { url: pdf_url(self.board, self.doc, build.built_at) });
        }
        self.send_marks();
    }

    /// The last compile's errors and warnings in the open file, for the
    /// editor to underline.
    fn send_marks(self) {
        let server = self.server.peek();
        let open = self.open.peek();
        let (Some(doc), Some(open)) = (server.as_ref(), open.as_ref()) else {
            return;
        };
        let list: Vec<Mark> = doc
            .build
            .iter()
            .flat_map(|build| build.diagnostics.iter())
            .filter(|it| it.file.as_deref() == Some(open.as_str()))
            .filter_map(|it| Some(Mark { line: it.line?, severity: it.severity, message: &it.message }))
            .collect();
        self.send(ToJs::Diagnostics { list });
    }

    /// What `\cite{` and `\ref{` offer: the space's library, and the open
    /// file's labels.
    fn send_completions(self) {
        let refs = self.refs.peek();
        let cites = refs
            .iter()
            .map(|it| Cite { key: &it.key, title: &it.title, authors: &it.authors, year: &it.year })
            .collect();
        let labels = labels_in(&self.text.shown.peek());
        self.send(ToJs::Complete { cites, labels });
    }

    async fn load_refs(self, space: Uuid) {
        if let Ok(refs) = api::latex::latex_refs(self.board, space).await {
            let mut mine = self.refs;
            mine.set(refs);
            self.send_completions();
        }
    }

    /// Goes to a compile's message: its file, at its line.
    fn go_to(self, file: String, line: Option<u32>) {
        if self.open.peek().as_deref() == Some(file.as_str()) && *self.text.ready.peek() {
            if let Some(line) = line {
                self.send(ToJs::Goto { line });
            }
            return;
        }
        let mut goto = self.goto;
        goto.set(line);
        self.open_path(file);
    }

    /// Compiles it as it is now, once what's changed here has reached the
    /// server.
    fn compile(self) {
        let mut compiling = self.compiling;
        if *compiling.peek() || !*self.can_edit.peek() {
            return;
        }
        compiling.set(true);
        spawn(async move {
            self.docs.until_sent(self.board, self.doc, 6_000).await;
            let result = api::latex::compile_latex_doc(self.board, self.doc).await;
            compiling.set(false);
            let mut compile_error = self.compile_error;
            match result {
                Ok(build) => {
                    compile_error.set(None);
                    let mut server = self.server;
                    if let Some(doc) = server.write().as_mut() {
                        doc.build = Some(build);
                    }
                    self.show_build();
                    self.send_completions();
                }
                Err(err) => compile_error.set(Some(format!("Couldn't compile: {}", error_text(&err)))),
            }
        });
    }

    /// Changes the document on this device with `f`.
    fn change(self, f: impl FnOnce(&mut LatexProject)) -> Result<(), String> {
        self.docs.change::<LatexProject, _>(self.board, self.doc, f)
    }
}

/// The document's files: its text files (from `project`, as on this
/// device), and its uploads (from `server`, once fetched).
fn all_files(project: Option<&LatexProject>, server: Option<&LatexDoc>) -> Vec<LatexFile> {
    let updated_at = server.map_or_else(Utc::now, |doc| doc.updated_at);
    let texts = project.into_iter().flat_map(|project| &project.files).map(|file| LatexFile {
        id: Uuid::parse_str(&file.id).unwrap_or_default(),
        path: file.path.clone(),
        text: true,
        size: file.body.len() as i64,
        updated_at,
        updated_by: None,
    });
    let uploads = server.into_iter().flat_map(|doc| &doc.files).filter(|file| !file.text).cloned();
    texts.chain(uploads).collect()
}

/// Whether a file can go at `path`, among `files` (but `except`, the one
/// being moved there).
fn path_free(files: &[LatexFile], path: &str, except: Option<&str>) -> Result<(), String> {
    check_path(path)?;
    let lower = path.to_lowercase();
    for file in files.iter().filter(|file| Some(file.path.as_str()) != except) {
        let other = file.path.to_lowercase();
        if other == lower {
            return Err(format!("there's a `{}` already", file.path));
        }
        if other.starts_with(&format!("{lower}/")) || lower.starts_with(&format!("{other}/")) {
            return Err(format!("`{path}` would be both a file and a folder"));
        }
    }
    Ok(())
}

#[component]
pub fn LatexDocPage(id: Uuid, doc: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    // The document, on this device.
    let found = use_doc::<LatexProject>(id, doc, &LATEX);
    // The text's hooks reach the page's `Work` through here.
    let mut built = use_signal(|| None::<Work>);
    let hooks = Hooks {
        opened: Some(use_callback(move |(text, rev): (String, u64)| {
            if let Some(work) = *built.peek() {
                work.opened(text, rev);
            }
        })),
        offer: Some(use_callback(move |offer: Offer| {
            if let Some(work) = *built.peek() {
                work.send(ToJs::Offer { seq: offer.seq, rev: offer.rev, changes: &offer.changes });
            }
        })),
    };
    let work = Work {
        board: id,
        doc,
        docs: ctx.docs,
        server: use_signal(|| None),
        js: use_signal(|| None),
        ready: use_signal(|| false),
        open: use_signal(|| None),
        text: use_shared_text(id, None, "", hooks),
        refreshing: use_signal(|| false),
        compiling: use_signal(|| false),
        compile_error: use_signal(|| None),
        pdf_at: use_signal(|| None),
        refs: use_signal(Vec::new),
        goto: use_signal(|| None),
        can_edit: use_signal(|| false),
        failed: use_signal(|| None),
    };
    if built.peek().is_none() {
        built.set(Some(work));
    }

    // Its uploads and last compile, then its space's library.
    use_future(move || async move {
        work.fetch().await;
        let space = work.server.peek().as_ref().map(|found| found.space_id);
        if let Some(space) = space {
            work.load_refs(space).await;
        }
    });
    // Its files changed (here or by others): the open one follows.
    use_effect(move || {
        work.docs.track();
        work.check_open();
    });

    // Uploads or a compile (`Topic::Latex`); without the gateway, every so
    // often.
    let builds = use_topic(Topic::Latex(doc));
    use_future(move || async move {
        loop {
            builds.changed(UPLOADS_POLL_MS).await;
            work.refresh();
        }
    });

    use_drop(move || {
        work.leave();
        work.send(ToJs::Destroy);
    });

    // On phones, one at a time: the files and the source, or the PDF.
    let show_pdf = use_signal(|| false);

    // Whether it can be changed: the editor's read only when not.
    let editable = matches!(&found, Some(Ok((meta, _)))
        if meta.trashed_at.is_none() && ctx.space(meta.space).is_some() && ctx.can_in(meta.space, Permission::Edit));
    use_effect(use_reactive!(|editable| {
        let mut flag = work.can_edit;
        if *flag.peek() != editable {
            flag.set(editable);
            work.send(ToJs::Readonly { on: !editable });
        }
    }));

    let (meta, project) = match found {
        None => {
            return rsx! {
                PaneHeader { span { "LaTeX document" } }
                div { class: "bw-scroll", Loading {} }
            };
        }
        Some(Err(_)) => {
            return rsx! {
                PaneHeader { span { "LaTeX document" } }
                div { class: "bw-scroll",
                    NotHere { icon: icon::LATEX, noun: "document", back: Route::BoardPage { id },
                        hint: "It may have been deleted, or moved somewhere you can't see."
                    }
                }
            };
        }
        Some(Ok(found)) => found,
    };
    let can_edit = editable;
    let can_delete = ctx.can_in(meta.space, Permission::Delete);
    let server = work.server.read().clone();
    let files = all_files(Some(&project), server.as_ref());
    let build = server.as_ref().and_then(|doc| doc.build.clone());

    rsx! {
        document::Title { "{project.title} · {board_name} · SandHouse" }
        DocHead { work, meta: meta.clone(), title: project.title.clone(), has_pdf: build.as_ref().is_some_and(|build| build.has_pdf), can_edit, can_delete }
        if let Some(at) = meta.trashed_at {
            DocTrashed { work, at, can_delete }
        }
        if let Some(err) = work.failed.read().clone() {
            div { class: "dg-banner dg-banner-error", role: "alert", span { "{err}" } }
        }
        ViewSwitch { pdf: show_pdf }
        div {
            id: WORK_ID,
            // Its own sideways swipes (`ViewSwitch`), not the board's.
            class: "lx-work no-swipe",
            "data-view": if show_pdf() { "pdf" } else { "source" },
            FileTree { work, files: files.clone(), main: project.main.clone(), can_edit }
            EditorPane { work, files, can_edit }
            PdfPane { work, last: build }
        }
    }
}

/// The files, editor and PDF's box (`lx-work`), for `SWIPE_JS`.
const WORK_ID: &str = "lx-work";

/// Sends `true` for a swipe to the left across the document's box (to the
/// PDF), `false` for one to the right (back to the source). Not while
/// something under the finger can still scroll that way (a long line, a
/// zoomed-in PDF), or text is being selected. Phones only.
const SWIPE_JS: &str = r#"
const box = document.getElementById(await dioxus.recv());
const phone = matchMedia("(max-width: 720px), (max-height: 500px) and (pointer: coarse)");
let start = null;
box?.addEventListener("touchstart", (e) => {
  start = null;
  if (e.touches.length !== 1 || !phone.matches) return;
  const t = e.touches[0];
  start = { x: t.clientX, y: t.clientY, target: e.target };
}, { passive: true });
box?.addEventListener("touchend", (e) => {
  if (!start) return;
  const t = e.changedTouches[0];
  const dx = t.clientX - start.x, dy = t.clientY - start.y;
  const from = start.target;
  start = null;
  if (Math.abs(dx) < 60 || Math.abs(dx) < Math.abs(dy) * 2 || String(getSelection() || "")) return;
  for (let el = from; el && el !== box; el = el.parentElement) {
    const x = getComputedStyle(el).overflowX;
    if (el.scrollWidth <= el.clientWidth + 1 || (x !== "auto" && x !== "scroll")) continue;
    const more = dx < 0 ? el.scrollLeft + el.clientWidth < el.scrollWidth - 1 : el.scrollLeft > 0;
    if (more) return;
  }
  dioxus.send(dx < 0);
}, { passive: true });
"#;

/// On phones, which of the two shows (`pdf`): Source (the files and the
/// editor) or PDF. Swiping across them switches too (`SWIPE_JS`).
#[component]
fn ViewSwitch(pdf: Signal<bool>) -> Element {
    let mut pdf = pdf;
    use_future(move || async move {
        let mut swipes = document::eval(SWIPE_JS);
        if swipes.send(WORK_ID).is_err() {
            return;
        }
        while let Ok(to_pdf) = swipes.recv::<bool>().await {
            pdf.set(to_pdf);
        }
    });
    rsx! {
        div { class: "lx-views", role: "tablist", "aria-label": "Show",
            button {
                class: if pdf() { "lx-view" } else { "lx-view lx-view-on" },
                r#type: "button",
                role: "tab",
                "aria-selected": !pdf(),
                onclick: move |_| pdf.set(false),
                "Source"
            }
            button {
                class: if pdf() { "lx-view lx-view-on" } else { "lx-view" },
                r#type: "button",
                role: "tab",
                "aria-selected": pdf(),
                onclick: move |_| pdf.set(true),
                "PDF"
            }
        }
    }
}

/// The header: where it is, its title, compiling, and its ⋯ menu.
#[component]
fn DocHead(work: Work, meta: DocMeta, title: String, has_pdf: bool, can_edit: bool, can_delete: bool) -> Element {
    let ctx = use_board();
    let (board, doc_id, space) = (work.board, meta.id, meta.space);
    let menu = use_mutation();
    let mut renaming = use_signal(|| false);
    let mut library = use_signal(|| false);
    let title_pdf = title.clone();

    let on_trash = move |_| {
        work.docs.trash(board, doc_id, true);
        navigator().push(match ctx.space(space) {
            Some(space) => space_route(&space),
            None => Route::BoardPage { id: board },
        });
    };
    let saving = work.docs.status(board, doc_id).line(work.text.error.read().as_deref(), can_edit);
    let compiling = (work.compiling)();
    let download_pdf = move |_| {
        let (href, name) =
            (format!("/api/boards/{board}/latex/{doc_id}/pdf?download"), format!("{}.pdf", title_pdf.trim()));
        spawn(async move {
            if let Err(err) = download::download(&href, &name).await {
                menu.fail(err);
            }
        });
    };

    rsx! {
        PaneHeader {
            actions: rsx! {
                if !saving.is_empty() {
                    span { class: "dg-status", role: "status", "{saving}" }
                }
                if can_edit {
                    button {
                        class: "button button-primary button-small",
                        r#type: "button",
                        title: "Compile (Ctrl+S)",
                        disabled: compiling,
                        "aria-busy": compiling,
                        onclick: move |_| work.compile(),
                        Icon { paths: icon::PLAY, size: 14 }
                        if compiling { "Compiling…" } else { "Compile" }
                    }
                }
                Dropdown {
                    id: format!("latex-{doc_id}"),
                    class: "page-action",
                    label: format!("Rename, references and more: {title}"),
                    align_end: true,
                    trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
                    if can_edit {
                        DropdownAction { onclick: move |_| renaming.set(true),
                            Icon { paths: icon::PENCIL, size: 16 }
                            span { class: "dropdown-item-text", "Rename" }
                        }
                    }
                    DropdownAction { onclick: move |_| library.set(true),
                        Icon { paths: icon::BOOK, size: 16 }
                        span { class: "dropdown-item-text", "References" }
                    }
                    if has_pdf {
                        DropdownAction { onclick: download_pdf,
                            Icon { paths: icon::DOWNLOAD, size: 16 }
                            span { class: "dropdown-item-text", "Download PDF" }
                        }
                    }
                    if can_delete && meta.trashed_at.is_none() {
                        DropdownSeparator {}
                        DropdownAction { danger: true, onclick: on_trash,
                            Icon { paths: icon::TRASH, size: 16 }
                            span { class: "dropdown-item-text", "Move to trash" }
                        }
                    }
                }
            },
            SpaceCrumb { space }
            span { class: "wk-crumb-sep", "/" }
            if renaming() {
                TitleField {
                    title: title.clone(),
                    label: "Document title",
                    max: MAX_TITLE,
                    on_done: move |next: Option<String>| {
                        renaming.set(false);
                        let Some(next) = next else { return };
                        if let Err(err) = work.change(|project| project.title = next) {
                            menu.fail(format!("Couldn't rename it: {err}"));
                        }
                    },
                }
            } else if can_edit {
                button { class: "dg-title", r#type: "button", title: "Rename", onclick: move |_| renaming.set(true), "{title}" }
            } else {
                span { class: "dg-title", "{title}" }
            }
        }
        if let Some(err) = menu.error() {
            div { class: "dg-banner dg-banner-error", role: "alert",
                span { "{err}" }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| menu.clear(), "Dismiss" }
            }
        }
        if library() {
            RefsDialog {
                board,
                space,
                can_edit,
                on_close: move |_| {
                    library.set(false);
                    spawn(async move { work.load_refs(space).await });
                },
            }
        }
    }
}

/// The shared trash banner, for a document trashed `at`: Restore, or
/// Delete for good (then back to the board's trash).
#[component]
fn DocTrashed(work: Work, at: DateTime<Utc>, can_delete: bool) -> Element {
    let action = use_mutation();
    let (board, doc) = (work.board, work.doc);
    rsx! {
        TrashedBanner {
            noun: "document",
            when: when_edited(&ago(at)),
            can_delete,
            delete_prompt: "Delete it and its files for good?",
            mutation: action,
            on_restore: move |()| work.docs.trash(board, doc, false),
            on_delete: move |()| {
                action.run_as("delete it", work.docs.delete(board, doc), move |()| {
                    navigator().replace(Route::Trash { id: board });
                });
            },
        }
        ErrorLine { error: action.error(), class: "form-error wk-list-error" }
    }
}

/// A row of the file list: a folder, or a file under it.
#[derive(Clone, PartialEq)]
enum Row {
    Folder { path: String, depth: usize },
    File { file: LatexFile, depth: usize },
}

/// The files as a tree: each folder once, before what's in it.
fn rows(files: &[LatexFile]) -> Vec<Row> {
    let mut files = files.to_vec();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut out = Vec::new();
    let mut folders: Vec<String> = Vec::new();
    for file in files {
        let parts: Vec<&str> = file.path.split('/').collect();
        for depth in 1..parts.len() {
            let folder = parts[..depth].join("/");
            if !folders.contains(&folder) {
                folders.push(folder.clone());
                out.push(Row::Folder { path: folder, depth: depth - 1 });
            }
        }
        out.push(Row::File { depth: parts.len() - 1, file });
    }
    out
}

/// The document's files: open one, add, upload, rename, delete.
#[component]
fn FileTree(work: Work, files: Vec<LatexFile>, main: String, can_edit: bool) -> Element {
    let (board, doc_id) = (work.board, work.doc);
    let action = use_mutation();
    let mut adding = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let mut uploading = use_signal(|| 0usize);
    let open = work.open.read().clone();
    let shown = files.clone();

    // A new text file, empty; anything else is uploaded.
    let mut add = move || {
        let path = clean_path(&draft.peek());
        if path.is_empty() {
            adding.set(false);
            return;
        }
        let added = if is_text_path(&path) {
            path_free(&files, &path, None).and_then(|()| {
                work.change(|project| {
                    let id = Uuid::new_v4().to_string();
                    project.files.push(ProjectText { id, path: path.clone(), body: String::new() });
                })
            })
        } else {
            Err(format!("`{path}` isn't a text file: upload it instead"))
        };
        match added {
            Ok(()) => {
                adding.set(false);
                draft.set(String::new());
                work.open_path(path);
            }
            Err(err) => action.fail(format!("Couldn't add the file: {err}")),
        }
    };

    let upload = move |event: FormEvent| {
        take_picked_files(&event, move |files| {
            for file in files {
                if file.size() > MAX_UPLOAD as u64 {
                    action.fail(format!(
                        "{} is too big: files can be up to {} MB",
                        file.name(),
                        MAX_UPLOAD / 1024 / 1024
                    ));
                    continue;
                }
                let name = file.name();
                uploading += 1;
                spawn(async move {
                    let result = api::latex::upload_latex_file(board, doc_id, name.clone(), file.into()).await;
                    uploading -= 1;
                    match result {
                        Ok(_) => work.fetch().await,
                        Err(err) => action.fail(format!("Couldn't upload {name}: {}", error_text(&err))),
                    }
                });
            }
        })
    };

    rsx! {
        aside { class: "lx-files", "aria-label": "Files",
            div { class: "lx-files-head",
                span { "Files" }
                if can_edit {
                    button { class: "lx-icon-button", r#type: "button", title: "New file", "aria-label": "New file",
                        onclick: move |_| adding.set(true),
                        Icon { paths: icon::PLUS, size: 16 }
                    }
                    label { class: "lx-icon-button", title: "Upload files", "aria-label": "Upload files",
                        Icon { paths: icon::UPLOAD, size: 16 }
                        input { r#type: "file", multiple: true, hidden: true, onchange: upload }
                    }
                }
            }
            if adding() {
                form { class: "lx-new-file",
                    onsubmit: move |event: FormEvent| {
                        event.prevent_default();
                        add();
                    },
                    input {
                        r#type: "text",
                        value: "{draft}",
                        placeholder: "chapters/intro.tex",
                        "aria-label": "New file's path",
                        oninput: move |event| draft.set(event.value()),
                        onkeydown: move |event| {
                            if event.key() == Key::Named(NamedKey::Escape) {
                                adding.set(false);
                            }
                        },
                        onmounted: move |event| async move {
                            let _ = event.set_focus(true).await;
                        },
                    }
                }
            }
            if uploading() > 0 {
                div { class: "lx-note", role: "status", "Uploading…" }
            }
            if let Some(err) = action.error() {
                div { class: "lx-note form-error", role: "alert",
                    "{err} "
                    button { class: "button-link", r#type: "button", onclick: move |_| action.clear(), "Dismiss" }
                }
            }
            ul { class: "lx-tree",
                for row in rows(&shown) {
                    match row {
                        Row::Folder { path, depth } => rsx! {
                            li { key: "d:{path}", class: "lx-folder", style: "--depth: {depth}",
                                Icon { paths: icon::FOLDER, size: 14 }
                                span { "{path.rsplit('/').next().unwrap_or(&path)}" }
                            }
                        },
                        Row::File { file, depth } => rsx! {
                            FileRow {
                                key: "{file.id}",
                                work,
                                others: shown.clone(),
                                file: file.clone(),
                                depth,
                                open: open.as_deref() == Some(file.path.as_str()),
                                main: file.path == main,
                                can_edit,
                                onerror: move |err: String| action.fail(err),
                            }
                        },
                    }
                }
            }
        }
    }
}

#[component]
fn FileRow(
    work: Work,
    /// Every file, for where it may be moved.
    others: Vec<LatexFile>,
    file: LatexFile,
    depth: usize,
    open: bool,
    main: bool,
    can_edit: bool,
    onerror: EventHandler<String>,
) -> Element {
    let (board, doc) = (work.board, work.doc);
    let mut renaming = use_signal(|| false);
    let mut draft = use_signal(|| file.path.clone());
    let name = file.path.rsplit('/').next().unwrap_or(&file.path).to_owned();
    let path = file.path.clone();
    let is_tex = path.ends_with(".tex");

    let text = file.text;
    // A text file moves on this device; an upload, on the server.
    let rename = move |to: String| {
        let (from, to) = (path.clone(), clean_path(&to));
        if !text {
            spawn(async move {
                match api::latex::move_latex_file(board, doc, from, to).await {
                    Ok(_) => work.fetch().await,
                    Err(err) => onerror.call(format!("Couldn't rename it: {}", error_text(&err))),
                }
            });
            return;
        }
        let moved = path_free(&others, &to, Some(&from)).and_then(|()| {
            if !is_text_path(&to) {
                return Err(format!("`{to}` isn't a text file's name"));
            }
            work.change(|project| {
                if let Some(file) = project.files.iter_mut().find(|file| file.path == from) {
                    file.path = to.clone();
                }
                if project.main == from {
                    project.main = to.clone();
                }
            })
        });
        if let Err(err) = moved {
            onerror.call(format!("Couldn't rename it: {err}"));
        }
    };
    let path_main = file.path.clone();
    let make_main = move |_| {
        let path = path_main.clone();
        if let Err(err) = work.change(|project| project.main = path) {
            onerror.call(format!("Couldn't make it the main file: {err}"));
        }
    };
    // Asked in place (`ConfirmAction`), not with the browser's `confirm()`,
    // which the apps' webviews may not show.
    let mut confirming = use_signal(|| false);
    let removing = use_mutation();
    let path_del = file.path.clone();
    let delete = move |()| {
        if text {
            let path = path_del.clone();
            if let Err(err) = work.change(|project| project.files.retain(|file| file.path != path)) {
                onerror.call(format!("Couldn't delete it: {err}"));
            }
            confirming.set(false);
            return;
        }
        removing.run_with(
            api::latex::delete_latex_file(board, doc, path_del.clone()),
            move |()| {
                spawn(async move { work.fetch().await });
            },
            move |err| {
                // Shown with the tree's other errors.
                onerror.call(format!("Couldn't delete it: {}", error_text(&err)));
                None
            },
        );
    };
    let (raw, raw_name) = (raw_path(board, doc, &file.path), name.clone());
    let download_file = move |_| {
        let (href, name) = (raw.clone(), raw_name.clone());
        spawn(async move {
            if let Err(err) = download::download(&href, &name).await {
                onerror.call(err);
            }
        });
    };
    let open_this = file.path.clone();

    rsx! {
        li { class: if open { "lx-file lx-file-on" } else { "lx-file" }, style: "--depth: {depth}",
            if renaming() {
                input {
                    class: "lx-rename",
                    value: "{draft}",
                    "aria-label": "New path",
                    oninput: move |event| draft.set(event.value()),
                    onkeydown: move |event| match event.key() {
                        Key::Named(NamedKey::Enter) => {
                            renaming.set(false);
                            let to = draft.peek().trim().to_owned();
                            if !to.is_empty() && to != file.path {
                                rename(to);
                            }
                        }
                        Key::Named(NamedKey::Escape) => renaming.set(false),
                        _ => {}
                    },
                    onblur: move |_| renaming.set(false),
                    onmounted: move |event| async move {
                        let _ = event.set_focus(true).await;
                    },
                }
            } else if confirming() {
                ConfirmAction {
                    mutation: removing,
                    open: confirming,
                    prompt: "Delete {name} for good?",
                    label: "Delete",
                    busy_label: "Deleting…",
                    on_confirm: delete,
                }
            } else {
                button { class: "lx-file-open", r#type: "button", onclick: move |_| work.open_path(open_this.clone()),
                    Icon { paths: if file.text { icon::PAGE } else if is_picture(&file.path) { icon::IMAGE } else { icon::DOWNLOAD }, size: 14 }
                    span { class: "lx-file-name", "{name}" }
                    if main {
                        span { class: "lx-main", title: "This is the file that's compiled", "main" }
                    }
                }
                Dropdown {
                    id: format!("lx-file-{}", file.id),
                    class: "lx-file-menu",
                    label: format!("More for {name}"),
                    align_end: true,
                    trigger: rsx! { Icon { paths: icon::DOTS, size: 14 } },
                    if can_edit {
                        DropdownAction { onclick: move |_| renaming.set(true),
                            Icon { paths: icon::PENCIL, size: 16 }
                            span { class: "dropdown-item-text", "Rename or move" }
                        }
                        if is_tex && !main {
                            DropdownAction { onclick: make_main,
                                Icon { paths: icon::PLAY, size: 16 }
                                span { class: "dropdown-item-text", "Compile this one" }
                            }
                        }
                    }
                    DropdownAction { onclick: download_file,
                        Icon { paths: icon::DOWNLOAD, size: 16 }
                        span { class: "dropdown-item-text", "Download" }
                    }
                    if can_edit && !main {
                        DropdownSeparator {}
                        DropdownAction { danger: true, onclick: move |_| confirming.set(true),
                            Icon { paths: icon::TRASH, size: 16 }
                            span { class: "dropdown-item-text", "Delete" }
                        }
                    }
                }
            }
        }
    }
}

/// The editor, or a preview of a file that isn't text.
#[component]
fn EditorPane(work: Work, files: Vec<LatexFile>, can_edit: bool) -> Element {
    let open = work.open.read().clone();
    let file = open.as_ref().and_then(|path| files.iter().find(|file| file.path == *path).cloned());
    let text = file.as_ref().is_none_or(|file| file.text);

    // The browser's half, once the editor's box is on the page.
    use_effect(move || {
        let eval = document::eval(BRIDGE);
        let _ = eval.send(ToJs::Init { editor: EDITOR_ID, pdf: PDF_ID, base: MODULES.to_string() });
        let mut js = work.js;
        js.set(Some(eval));
        spawn(async move {
            let mut eval = eval;
            while let Ok(msg) = eval.recv::<FromJs>().await {
                work.handle(msg);
            }
        });
    });

    rsx! {
        section { class: "lx-editor-pane", "aria-label": "Editor",
            // CodeMirror's, managed by the bridge; never by Dioxus.
            div { id: EDITOR_ID, class: "lx-editor", hidden: !text }
            if !*work.ready.read() && work.failed.read().is_none() {
                div { class: "lx-editor-loading", Loading {} }
            }
            if let Some(file) = file.filter(|file| !file.text) {
                div { class: "lx-preview",
                    if is_picture(&file.path) {
                        img { src: raw_path(work.board, work.doc, &file.path), alt: "{file.path}" }
                    } else {
                        Icon { paths: icon::DOWNLOAD, size: 28 }
                    }
                    p { class: "lx-preview-name", "{file.path}" }
                    p { class: "lx-note", "{models::files::size_label(file.size)}. It can be used in the document, but not edited here." }
                }
            }
            if !can_edit && text {
                div { class: "lx-readonly", "Read only" }
            }
        }
    }
}

/// The PDF, and what the last compile said.
#[component]
fn PdfPane(work: Work, last: Option<Build>) -> Element {
    let build = last;
    let mut show_log = use_signal(|| false);
    // The compile whose problems were closed; the next one shows them again.
    let mut closed_for = use_signal(|| None::<DateTime<Utc>>);
    let built_at = build.as_ref().map(|build| build.built_at);
    let has_pdf = build.as_ref().is_some_and(|build| build.has_pdf);
    let compile_error = work.compile_error.read().clone();
    let summary = build.as_ref().map(|build| {
        let errors = build.diagnostics.iter().filter(|it| it.severity == Severity::Error).count();
        let warnings = build.diagnostics.iter().filter(|it| it.severity == Severity::Warning).count();
        let what = match build.status {
            CompileStatus::Success if warnings == 0 => "Compiled".to_owned(),
            CompileStatus::Success => format!("Compiled, {}", count(warnings, "warning")),
            CompileStatus::Failed => format!("{}, {}", count(errors, "error"), count(warnings, "warning")),
            CompileStatus::TooBig => "Stopped: it took too long or too much memory".to_owned(),
            CompileStatus::Invalid => "Couldn't be compiled as it is".to_owned(),
        };
        let ok = build.status == CompileStatus::Success;
        (what, ok, format!("{:.1}s", build.took_ms as f64 / 1000.0))
    });
    let problems: Vec<Diagnostic> = build
        .as_ref()
        .map(|build| build.diagnostics.iter().filter(|it| it.severity != Severity::Typesetting).cloned().collect())
        .unwrap_or_default();
    let layout = build
        .as_ref()
        .map_or(0, |build| build.diagnostics.iter().filter(|it| it.severity == Severity::Typesetting).count());
    let log = build.as_ref().map(|build| build.log.clone()).unwrap_or_default();

    rsx! {
        section { class: "lx-pdf-pane", "aria-label": "PDF",
            div { class: "lx-pdf-bar",
                if let Some((what, ok, took)) = summary {
                    span { class: if ok { "lx-pill lx-pill-ok" } else { "lx-pill lx-pill-bad" }, "{what}" }
                    span { class: "lx-note", "{took}" }
                }
                span { class: "lx-spacer" }
                button { class: "lx-icon-button", r#type: "button", title: "Zoom out", "aria-label": "Zoom out",
                    onclick: move |_| work.send(ToJs::Zoom { by: "out" }), "−"
                }
                button { class: "lx-icon-button", r#type: "button", title: "Fit width", "aria-label": "Fit width",
                    onclick: move |_| work.send(ToJs::Zoom { by: "fit" }),
                    Icon { paths: icon::FIT, size: 14 }
                }
                button { class: "lx-icon-button", r#type: "button", title: "Zoom in", "aria-label": "Zoom in",
                    onclick: move |_| work.send(ToJs::Zoom { by: "in" }), "+"
                }
            }
            if let Some(err) = compile_error {
                div { class: "lx-note form-error lx-pdf-error", role: "alert", "{err}" }
            }
            div { class: "lx-pdf-box",
                // pdf.js's, managed by the bridge.
                div { id: PDF_ID, class: "lx-pdf" }
                if !has_pdf {
                    div { class: "lx-pdf-empty",
                        Icon { paths: icon::LATEX, size: 28 }
                        p { if build.is_some() { "This compile didn't make a PDF." } else { "Compile to see the PDF here." } }
                    }
                }
            }
            if (!problems.is_empty() || layout > 0 || !log.is_empty()) && closed_for() != built_at {
                div { class: "lx-problems",
                    ul {
                        for (i, it) in problems.into_iter().enumerate() {
                            li { key: "{i}",
                                button {
                                    class: if it.severity == Severity::Error { "lx-problem lx-problem-error" } else { "lx-problem" },
                                    r#type: "button",
                                    disabled: it.file.is_none(),
                                    title: "{it.details}",
                                    onclick: {
                                        let (file, line) = (it.file.clone(), it.line);
                                        move |_| {
                                            if let Some(file) = file.clone() {
                                                work.go_to(file, line);
                                            }
                                        }
                                    },
                                    span { class: "lx-problem-where",
                                        match (&it.file, it.line) {
                                            (Some(file), Some(line)) => format!("{file}:{line}"),
                                            (Some(file), None) => file.clone(),
                                            _ => "Log".to_owned(),
                                        }
                                    }
                                    span { class: "lx-problem-text", "{it.message}" }
                                }
                            }
                        }
                    }
                    div { class: "lx-problems-foot",
                        if layout > 0 {
                            span { class: "lx-note", "{count(layout, \"layout note\")} (overfull or underfull boxes)" }
                        }
                        button { class: "button-link", r#type: "button", onclick: move |_| show_log.toggle(),
                            if show_log() { "Hide the log" } else { "Show the log" }
                        }
                        span { class: "lx-spacer" }
                        button { class: "lx-icon-button", r#type: "button", title: "Close", "aria-label": "Close",
                            onclick: move |_| {
                                closed_for.set(built_at);
                                show_log.set(false);
                            },
                            Icon { paths: icon::CLOSE, size: 14 }
                        }
                    }
                    if show_log() {
                        pre { class: "lx-log", "{log}" }
                    }
                }
            }
        }
    }
}

fn count(n: usize, what: &str) -> String {
    if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> LatexFile {
        LatexFile { id: Uuid::nil(), path: path.into(), text: true, size: 0, updated_at: Utc::now(), updated_by: None }
    }

    #[test]
    fn files_show_under_their_folders() {
        let rows = rows(&[file("main.tex"), file("ch/b.tex"), file("ch/a.tex"), file("ch/fig/x.png")]);
        let shown: Vec<String> = rows
            .iter()
            .map(|row| match row {
                Row::Folder { path, depth } => format!("{depth}d {path}"),
                Row::File { file, depth } => format!("{depth} {}", file.path),
            })
            .collect();
        assert_eq!(shown, ["0d ch", "1 ch/a.tex", "1 ch/b.tex", "1d ch/fig", "2 ch/fig/x.png", "0 main.tex"]);
    }

    #[test]
    fn labels_and_addresses() {
        assert_eq!(labels_in("\\label{sec:a} x \\label{ fig:1 }\\label{sec:a}"), ["sec:a", "fig:1"]);
        assert_eq!(url_escape("fig s/a&b.png"), "fig%20s/a%26b.png");
    }
}
