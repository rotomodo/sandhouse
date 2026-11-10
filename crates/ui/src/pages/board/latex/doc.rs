//! `/boards/<id>/latex/<doc>`: a LaTeX document, Overleaf style. Its files
//! on the left (new, upload, rename, delete, which one's compiled), the
//! open file in the editor in the middle, the PDF on the right with what
//! the last compile said under it; clicking an error goes to its line.
//!
//! The editor and the PDF viewer are JavaScript (CodeMirror and pdf.js,
//! bundled in `assets/latex/`), driven through `bridge.js`. Text files are
//! edited by everyone at once, as pages are (`SharedText`): the editor says
//! what the file reads after each pause in typing, which is made into edits
//! that go to the server, and everyone else's are merged in, which the
//! editor shows unless there's typing it hasn't passed on yet. The
//! gateway says when there's something new: `Topic::SpaceDoc` for edits,
//! files, the title and the main file; `Topic::Latex` for uploads and
//! compiles.

use chrono::{DateTime, Utc};
use dioxus::{document::Eval, prelude::*};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::super::{
    PaneHeader,
    page::SpaceCrumb,
    pages_space::when_edited,
    shared_text::{CHECK_MS, Hooks, SharedText, SyncState, use_shared_text},
    space::space_route,
    use_board,
};
use super::refs::RefsDialog;
use crate::{
    Route,
    components::{
        ConfirmAction, Dropdown, DropdownAction, DropdownSeparator, ErrorLine, LoadError, Loading, TitleField,
        TrashedBanner, ago, download,
        icon::{self, Icon},
        take_picked_files, use_mutation,
    },
    error_text,
    gateway::use_topic,
    sleep,
};
use models::{
    board::Permission,
    collab::DocOf,
    gateway::Topic,
    latex::{Build, CompileStatus, Diagnostic, LatexDoc, LatexFile, LatexRef, MAX_TITLE, MAX_UPLOAD, Severity},
};

const BRIDGE: &str = include_str!("bridge.js");
/// The editor's and the PDF viewer's modules, and pdf.js's worker.
const MODULES: Asset = asset!("/assets/latex", AssetOptions::folder());

/// How long news gathers before the document's files and last compile
/// are fetched again.
const REFRESH_MS: u32 = 1_200;
/// How often uploads and compiles are looked for without the gateway; the
/// edits' polling fetches them too, so this is only a backstop.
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
        #[serde(rename = "readOnly")]
        read_only: bool,
    },
    Offer {
        text: &'a str,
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
    Typed { text: String },
    Shown { text: String },
    Save,
    Failed { message: String },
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
    data: Signal<Option<LatexDoc>>,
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
            FromJs::Typed { text } => self.text.typed(text),
            FromJs::Shown { text } => self.text.took(text),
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

    /// Lets go of the file being left: what's unsent of it goes first.
    fn leave(self) {
        self.text.switch(None);
    }

    fn start_file(self, path: &str) {
        let file = self.data.peek().as_ref().and_then(|doc| doc.files.iter().find(|file| file.path == path).cloned());
        match file {
            Some(file) if file.text => self.text.switch(Some(DocOf::LatexFile { doc: self.doc, file: file.id })),
            _ => {
                self.text.switch(None);
                self.send(ToJs::Close);
            }
        }
    }

    /// A text file's document came in: into the editor.
    fn opened(self, text: String) {
        let path = self.open.peek().clone().unwrap_or_default();
        self.send(ToJs::Open { path: &path, text: &text, read_only: !*self.can_edit.peek() });
        self.send_marks();
        self.send_completions();
        let mut goto = self.goto;
        if let Some(line) = goto.take() {
            self.send(ToJs::Goto { line });
        }
    }

    async fn pull(self) {
        self.text.pull().await;
    }

    /// The document's files and last compile, fetched again once news has
    /// gathered for a moment.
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
        self.took_doc(latest);
    }

    /// A fresh copy of the document: its files, and a new compile to show.
    fn took_doc(self, latest: LatexDoc) {
        let mut data = self.data;
        let main = latest.main_file.clone();
        let open = self.open.peek().clone();
        let still_there = open.as_ref().is_some_and(|path| latest.files.iter().any(|file| file.path == *path));
        let open_id =
            open.as_ref().and_then(|path| latest.files.iter().find(|file| file.path == *path)).map(|file| file.id);
        data.set(Some(latest));
        self.show_build();
        // The open file was renamed or deleted (here or by someone else).
        if !still_there {
            self.open_path(main);
        } else if open_id.is_some() && open_id != self.file() && self.file().is_some() {
            // The same path, but a new file (deleted and made again).
            let mut current = self.open;
            current.set(None);
            if let Some(path) = open {
                self.open_path(path);
            }
        }
    }

    /// The last compile's PDF and marks, if it's newer than what's shown.
    fn show_build(self) {
        if !*self.ready.peek() {
            return;
        }
        let build = self.data.peek().as_ref().and_then(|doc| doc.build.clone());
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
        let data = self.data.peek();
        let open = self.open.peek();
        let (Some(doc), Some(open)) = (data.as_ref(), open.as_ref()) else {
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
        if self.open.peek().as_deref() == Some(file.as_str()) && self.text.sync.peek().is_some() {
            if let Some(line) = line {
                self.send(ToJs::Goto { line });
            }
            return;
        }
        let mut goto = self.goto;
        goto.set(line);
        self.open_path(file);
    }

    /// Compiles it as it is now, once what's typed has reached the server.
    fn compile(self) {
        let mut compiling = self.compiling;
        if *compiling.peek() || !*self.can_edit.peek() {
            return;
        }
        compiling.set(true);
        spawn(async move {
            self.text.push();
            for _ in 0..60 {
                if !self.text.unsaved() {
                    break;
                }
                sleep(100).await;
            }
            let result = api::latex::compile_latex_doc(self.board, self.doc).await;
            compiling.set(false);
            let mut compile_error = self.compile_error;
            match result {
                Ok(build) => {
                    compile_error.set(None);
                    let mut data = self.data;
                    if let Some(doc) = data.write().as_mut() {
                        doc.build = Some(build);
                    }
                    self.show_build();
                    self.send_completions();
                }
                Err(err) => compile_error.set(Some(format!("Couldn't compile: {}", error_text(&err)))),
            }
        });
    }
}

#[component]
pub fn LatexDocPage(id: Uuid, doc: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    let mut first = use_signal(|| None::<Result<(), String>>);
    // The text's hooks reach the page's `Work` through here.
    let mut built = use_signal(|| None::<Work>);
    let hooks = Hooks {
        opened: Some(use_callback(move |text: String| {
            if let Some(work) = *built.peek() {
                work.opened(text);
            }
        })),
        show: Some(use_callback(move |text: String| {
            if let Some(work) = *built.peek() {
                work.send(ToJs::Offer { text: &text });
            }
        })),
        ..Hooks::default()
    };
    let work = Work {
        board: id,
        doc,
        data: use_signal(|| None),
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

    // The document, then its library.
    use_future(move || async move {
        match api::latex::get_latex_doc(id, doc).await {
            Ok(found) => {
                let space = found.space_id;
                let mut open = work.open;
                open.set(Some(found.main_file.clone()));
                let mut data = work.data;
                data.set(Some(found));
                first.set(Some(Ok(())));
                work.load_refs(space).await;
            }
            Err(err) => first.set(Some(Err(error_text(&err)))),
        }
    });

    // News: edits to the open file, files or the title changed (the
    // document's own), and uploads or a compile (`Topic::Latex`). Without
    // the gateway, the first loop's polling covers both.
    let edits = use_topic(Topic::SpaceDoc(doc));
    use_future(move || async move {
        loop {
            edits.changed(CHECK_MS).await;
            work.pull().await;
            work.refresh();
        }
    });
    let builds = use_topic(Topic::Latex(doc));
    use_future(move || async move {
        loop {
            builds.changed(UPLOADS_POLL_MS).await;
            work.refresh();
        }
    });

    use_drop(move || {
        work.text.leave();
        work.send(ToJs::Destroy);
    });

    // On phones, one at a time: the files and the source, or the PDF.
    let show_pdf = use_signal(|| false);

    // Whether it can be changed: the editor's read only when not.
    let editable = use_memo(move || {
        work.data.read().as_ref().is_some_and(|doc| {
            doc.trashed_at.is_none() && ctx.space(doc.space_id).is_some() && ctx.can_in(doc.space_id, Permission::Edit)
        })
    });
    use_effect(move || {
        let on = editable();
        let mut flag = work.can_edit;
        if *flag.peek() != on {
            flag.set(on);
            work.send(ToJs::Readonly { on: !on });
        }
    });

    let loaded = first.read().clone();
    match loaded {
        None => {
            return rsx! {
                PaneHeader { span { "LaTeX document" } }
                div { class: "bw-scroll", Loading {} }
            };
        }
        Some(Err(err)) => {
            return rsx! {
                PaneHeader { span { "LaTeX document" } }
                div { class: "bw-scroll", LoadError { what: "open this document", err } }
            };
        }
        Some(Ok(())) => {}
    }
    let Some(found) = work.data.read().clone() else {
        return rsx! {};
    };
    let can_edit = editable();
    let can_delete = ctx.can_in(found.space_id, Permission::Delete);

    rsx! {
        document::Title { "{found.title} · {board_name} · SandHouse" }
        DocHead { work, doc: found.clone(), can_edit, can_delete }
        if let Some(at) = found.trashed_at {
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
            FileTree { work, doc: found.clone(), can_edit }
            EditorPane { work, can_edit }
            PdfPane { work, last: found.build.clone() }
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
fn DocHead(work: Work, doc: LatexDoc, can_edit: bool, can_delete: bool) -> Element {
    let ctx = use_board();
    let (board, doc_id, space) = (work.board, doc.id, doc.space_id);
    let menu = use_mutation();
    let mut renaming = use_signal(|| false);
    let mut library = use_signal(|| false);
    let title = doc.title.clone();
    let title_pdf = doc.title.clone();
    let has_pdf = doc.build.as_ref().is_some_and(|build| build.has_pdf);

    let on_trash = move |_| {
        menu.run_as("move it to the trash", api::latex::trash_latex_doc(board, doc_id), move |()| {
            let to = match ctx.space(space) {
                Some(space) => space_route(&space),
                None => Route::BoardPage { id: board },
            };
            navigator().push(to);
        });
    };
    let saving = match work.text.state.read().clone() {
        SyncState::Idle => String::new(),
        SyncState::Opening(None) => "Opening…".into(),
        SyncState::Opening(Some(why)) => format!("Couldn't open the file: {why}. Trying again…"),
        SyncState::Saving => "Saving…".into(),
        SyncState::Saved => "Saved".into(),
        SyncState::Updated => "Updated with others' changes".into(),
        SyncState::Offline => "Offline: saved on this device, and goes when it can".into(),
        SyncState::Failed(why) => why,
    };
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
                    if can_delete && doc.trashed_at.is_none() {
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
                        menu.run_as("rename it", api::latex::rename_latex_doc(board, doc_id, next.clone()), move |()| {
                            let mut data = work.data;
                            if let Some(doc) = data.write().as_mut() {
                                doc.title = next;
                            }
                        });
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
            on_restore: move |()| {
                action.run_as("put it back", api::latex::restore_latex_doc(board, doc), move |()| {
                    spawn(async move { work.fetch().await });
                });
            },
            on_delete: move |()| {
                action.run_as("delete it", api::latex::delete_latex_doc(board, doc), move |()| {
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
fn FileTree(work: Work, doc: LatexDoc, can_edit: bool) -> Element {
    let (board, doc_id) = (work.board, doc.id);
    let action = use_mutation();
    let mut adding = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let mut uploading = use_signal(|| 0usize);
    let open = work.open.read().clone();
    let main = doc.main_file.clone();

    let mut add = move || {
        let path = draft.peek().trim().to_owned();
        if path.is_empty() {
            adding.set(false);
            return;
        }
        action.run_as("add the file", api::latex::write_latex_file(board, doc_id, path, String::new()), move |path| {
            adding.set(false);
            draft.set(String::new());
            spawn(async move {
                work.fetch().await;
                work.open_path(path);
            });
        });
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
                            if event.key() == Key::Escape {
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
                for row in rows(&doc.files) {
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

    let rename = move |to: String| {
        let from = path.clone();
        spawn(async move {
            match api::latex::move_latex_file(board, doc, from, to).await {
                Ok(_) => work.fetch().await,
                Err(err) => onerror.call(format!("Couldn't rename it: {}", error_text(&err))),
            }
        });
    };
    let path_main = file.path.clone();
    let make_main = move |_| {
        let path = path_main.clone();
        spawn(async move {
            match api::latex::set_latex_main(board, doc, path).await {
                Ok(()) => work.fetch().await,
                Err(err) => onerror.call(format!("Couldn't make it the main file: {}", error_text(&err))),
            }
        });
    };
    // Asked in place (`ConfirmAction`), not with the browser's `confirm()`,
    // which the apps' webviews may not show.
    let mut confirming = use_signal(|| false);
    let removing = use_mutation();
    let path_del = file.path.clone();
    let delete = move |()| {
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
                        Key::Enter => {
                            renaming.set(false);
                            let to = draft.peek().trim().to_owned();
                            if !to.is_empty() && to != file.path {
                                rename(to);
                            }
                        }
                        Key::Escape => renaming.set(false),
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
fn EditorPane(work: Work, can_edit: bool) -> Element {
    let open = work.open.read().clone();
    let file = work.data.read().as_ref().and_then(|doc| open.as_ref().and_then(|path| doc.file(path).cloned()));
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
            if !problems.is_empty() || layout > 0 || !log.is_empty() {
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
