//! `/boards/<id>/latex/<doc>`: a LaTeX document, Overleaf style. Its files
//! on the left (new, upload, rename, delete, which one's compiled), the
//! open file in the editor in the middle, the PDF on the right with what
//! the last compile said under it; clicking an error goes to its line.
//!
//! The editor and the PDF viewer are JavaScript (CodeMirror and pdf.js,
//! bundled in `assets/latex/`), driven through `bridge.js`. Text files are
//! edited by everyone at once, as pages are: the editor says what the file
//! reads after each pause in typing, `DocSync` makes that into edits that
//! go to the server (`api::latex::push_latex_file`) and merges everyone
//! else's in, which the editor shows unless there's typing it hasn't
//! passed on yet. The gateway's `Topic::Latex` says when there's something
//! new: edits, files, a compile.

use chrono::{DateTime, Utc};
use dioxus::{core::spawn_forever, document::Eval, prelude::*};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::super::{PaneHeader, page::SpaceCrumb, page_sync::DocSync, space::space_route, use_board};
use super::refs::RefsDialog;
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownSeparator, LoadError, Loading,
        icon::{self, Icon},
        use_mutation,
    },
    copy_link, error_text,
    gateway::use_topic,
    sleep,
};
use models::{
    board::Permission,
    collab::Bytes,
    gateway::Topic,
    latex::{Build, CompileStatus, Diagnostic, LatexDoc, LatexFile, LatexRef, MAX_TITLE, MAX_UPLOAD, Severity},
};

const BRIDGE: &str = include_str!("bridge.js");
/// The editor's and the PDF viewer's modules, and pdf.js's worker.
const MODULES: Asset = asset!("/assets/latex", AssetOptions::folder());

/// How long after the last change typing goes out, in milliseconds (the
/// editor waits 150 of its own first).
const PUSH_MS: u32 = 250;
/// How often an open document checks for news when the gateway isn't
/// telling it.
const CHECK_MS: u32 = 4_000;
/// How long news gathers before the document's files and last compile
/// are fetched again.
const REFRESH_MS: u32 = 1_200;
/// How long before trying again when the server can't be reached.
const RETRY_MS: u32 = 5_000;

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

/// How the open file stands with the server's.
#[derive(Clone, PartialEq)]
enum SaveState {
    Idle,
    Opening,
    Sending,
    Saved,
    Offline,
    Failed(String),
}

/// An address on the server, for the web view to fetch: the site's own
/// in the browser, the server's in the apps.
fn on_server(path: String) -> String {
    #[cfg(feature = "native")]
    return format!("{}{path}", crate::native::server_url());
    #[cfg(not(feature = "native"))]
    path
}

fn pdf_url(board: Uuid, doc: Uuid, built_at: DateTime<Utc>) -> String {
    on_server(format!("/api/boards/{board}/latex/{doc}/pdf?v={}", built_at.timestamp_millis()))
}

fn raw_url(board: Uuid, doc: Uuid, path: &str) -> String {
    let path: String = url_escape(path);
    on_server(format!("/api/boards/{board}/latex/{doc}/raw?path={path}"))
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
    /// The file open, by path, and its id while it's a text file being
    /// edited.
    open: Signal<Option<String>>,
    file: Signal<Option<Uuid>>,
    sync: Signal<Option<DocSync>>,
    /// What the editor shows, as far as this side knows.
    shown: Signal<String>,
    edits: Signal<u64>,
    pulling: Signal<bool>,
    retrying: Signal<bool>,
    refreshing: Signal<bool>,
    saving: Signal<SaveState>,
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

    fn set_saving(self, next: SaveState) {
        let mut saving = self.saving;
        if *saving.peek() != next {
            saving.set(next);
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
            FromJs::Typed { text } => self.typed(text),
            FromJs::Shown { text } => self.took(text),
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

    /// Sends what hasn't gone of the file being left: the same edit again
    /// is harmless if it's on its way already.
    fn leave(self) {
        let (mut sync, mut file) = (self.sync, self.file);
        let unsent = sync.peek().as_ref().and_then(DocSync::unsent);
        if let (Some(edit), Some(file_id)) = (unsent, *file.peek()) {
            let (board, doc) = (self.board, self.doc);
            // On the app's root, so it goes even as the page closes.
            spawn_forever(async move {
                let _ = api::latex::push_latex_file(board, doc, file_id, Bytes(edit)).await;
            });
        }
        sync.set(None);
        file.set(None);
    }

    fn start_file(self, path: &str) {
        let file = self.data.peek().as_ref().and_then(|doc| doc.files.iter().find(|file| file.path == path).cloned());
        match file {
            Some(file) if file.text => {
                let mut current = self.file;
                current.set(Some(file.id));
                self.set_saving(SaveState::Opening);
                spawn(async move { self.load(file.id).await });
            }
            _ => self.send(ToJs::Close),
        }
    }

    /// Opens a text file's shared document and puts it in the editor.
    /// Tries until it can, unless another file's been opened meanwhile.
    async fn load(self, file: Uuid) {
        loop {
            let opened = api::latex::open_latex_file(self.board, self.doc, file).await;
            if *self.file.peek() != Some(file) {
                return;
            }
            match opened.map(|state| DocSync::open(&state.state.0, state.head, None)) {
                Ok(Ok(opened)) => {
                    let text = opened.text();
                    let (mut sync, mut shown) = (self.sync, self.shown);
                    sync.set(Some(opened));
                    shown.set(text.clone());
                    let path = self.open.peek().clone().unwrap_or_default();
                    self.send(ToJs::Open { path: &path, text: &text, read_only: !*self.can_edit.peek() });
                    self.send_marks();
                    self.send_completions();
                    let mut goto = self.goto;
                    if let Some(line) = goto.take() {
                        self.send(ToJs::Goto { line });
                    }
                    self.set_saving(SaveState::Idle);
                    return;
                }
                Ok(Err(err)) => self.set_saving(SaveState::Failed(err.to_string())),
                Err(err) if err.status.is_client_error() => {
                    return self.set_saving(SaveState::Failed(error_text(&err)));
                }
                Err(_) => self.set_saving(SaveState::Offline),
            }
            sleep(RETRY_MS).await;
        }
    }

    /// The editor's text now: made into edits, which go once typing pauses.
    fn typed(self, text: String) {
        let (mut sync, mut shown) = (self.sync, self.shown);
        let changed = sync.write().as_mut().is_some_and(|sync| sync.typed(&text));
        shown.set(text.clone());
        if !changed {
            return;
        }
        // Others' edits came in meanwhile: show them with this typing.
        let merged = sync.peek().as_ref().map(DocSync::text);
        if let Some(merged) = merged.filter(|merged| *merged != text) {
            self.send(ToJs::Offer { text: &merged });
        }
        let mut edits = self.edits;
        edits += 1;
        let seen = *edits.peek();
        spawn(async move {
            sleep(PUSH_MS).await;
            if *edits.peek() == seen {
                self.push();
            }
        });
    }

    /// The editor took in what it was offered.
    fn took(self, text: String) {
        let (mut sync, mut shown) = (self.sync, self.shown);
        let unsaved = sync.write().as_mut().is_some_and(|sync| {
            sync.shown(&text);
            sync.unsaved()
        });
        shown.set(text);
        if unsaved {
            self.push();
        }
    }

    /// Sends what hasn't gone yet, unless something's on its way already.
    fn push(self) {
        let (mut sync, mut retrying) = (self.sync, self.retrying);
        let Some(file) = *self.file.peek() else {
            return;
        };
        let Some(edit) = sync.write().as_mut().and_then(DocSync::next_send) else {
            return;
        };
        self.set_saving(SaveState::Sending);
        spawn(async move {
            let result = api::latex::push_latex_file(self.board, self.doc, file, Bytes(edit)).await;
            // Another file's open now: this one's edits went with `leave`.
            if *self.file.peek() != Some(file) {
                return;
            }
            match result {
                Ok(_) => {
                    let unsaved = sync.write().as_mut().is_some_and(|sync| {
                        sync.sent();
                        sync.unsaved()
                    });
                    if unsaved {
                        self.push();
                    } else {
                        self.set_saving(SaveState::Saved);
                    }
                }
                // Not an edit it'll take: start over from the server's.
                Err(err) if err.status.as_u16() == 400 => {
                    if let Some(sync) = sync.write().as_mut() {
                        sync.refused();
                    }
                    self.set_saving(SaveState::Failed(format!(
                        "{}. This is the file as it's saved now",
                        error_text(&err)
                    )));
                    self.reopen();
                }
                Err(err) if err.status.is_client_error() => {
                    if let Some(sync) = sync.write().as_mut() {
                        sync.not_sent();
                    }
                    self.set_saving(SaveState::Failed(error_text(&err)));
                }
                Err(_) => {
                    if let Some(sync) = sync.write().as_mut() {
                        sync.not_sent();
                    }
                    self.set_saving(SaveState::Offline);
                    if !*retrying.peek() {
                        retrying.set(true);
                        spawn(async move {
                            sleep(RETRY_MS).await;
                            retrying.set(false);
                            self.push();
                        });
                    }
                }
            }
        });
    }

    /// The open file, from the server's document again.
    fn reopen(self) {
        let (mut sync, file) = (self.sync, self.file);
        sync.set(None);
        if let Some(file) = *file.peek() {
            spawn(async move { self.load(file).await });
        }
    }

    /// Takes in what's new in the open file.
    async fn pull(self) {
        let (mut sync, mut pulling) = (self.sync, self.pulling);
        if *pulling.peek() {
            return;
        }
        let (Some(file), Some(since)) = (*self.file.peek(), sync.peek().as_ref().map(DocSync::head)) else {
            return;
        };
        pulling.set(true);
        let pulled = api::latex::pull_latex_file(self.board, self.doc, file, since).await;
        pulling.set(false);
        let Ok(pulled) = pulled else {
            return;
        };
        if *self.file.peek() != Some(file) {
            return;
        }
        let heard = sync.write().as_mut().map(|sync| sync.heard(pulled));
        match heard {
            Some(Ok(true)) => {
                let text = sync.peek().as_ref().map(DocSync::text).unwrap_or_default();
                self.send(ToJs::Offer { text: &text });
            }
            Some(Err(_)) => self.reopen(),
            _ => {}
        }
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
        } else if open_id.is_some() && open_id != *self.file.peek() && self.file.peek().is_some() {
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
        let labels = labels_in(&self.shown.peek());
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
        if self.open.peek().as_deref() == Some(file.as_str()) && self.sync.peek().is_some() {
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
            self.push();
            for _ in 0..60 {
                if !self.sync.peek().as_ref().is_some_and(DocSync::unsaved) {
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
    let work = Work {
        board: id,
        doc,
        data: use_signal(|| None),
        js: use_signal(|| None),
        ready: use_signal(|| false),
        open: use_signal(|| None),
        file: use_signal(|| None),
        sync: use_signal(|| None),
        shown: use_signal(String::new),
        edits: use_signal(|| 0),
        pulling: use_signal(|| false),
        retrying: use_signal(|| false),
        refreshing: use_signal(|| false),
        saving: use_signal(|| SaveState::Idle),
        compiling: use_signal(|| false),
        compile_error: use_signal(|| None),
        pdf_at: use_signal(|| None),
        refs: use_signal(Vec::new),
        goto: use_signal(|| None),
        can_edit: use_signal(|| false),
        failed: use_signal(|| None),
    };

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

    // News: edits to the open file, files changed, a compile.
    let news = use_topic(Topic::Latex(doc));
    use_future(move || async move {
        loop {
            news.changed(CHECK_MS).await;
            work.pull().await;
            work.refresh();
        }
    });

    use_drop(move || {
        work.leave();
        work.send(ToJs::Destroy);
    });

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
    let trashed = found.trashed_at.is_some();
    let can_edit = editable();
    let can_delete = ctx.can_in(found.space_id, Permission::Delete);

    rsx! {
        document::Title { "{found.title} · {board_name} · SandHouse" }
        DocHead { work, doc: found.clone(), can_edit, can_delete }
        if trashed {
            TrashedBanner { work, can_delete }
        }
        if let Some(err) = work.failed.read().clone() {
            div { class: "dg-banner dg-banner-error", role: "alert", span { "{err}" } }
        }
        div { class: "lx-work",
            FileTree { work, doc: found.clone(), can_edit }
            EditorPane { work, can_edit }
            PdfPane { work, last: found.build.clone() }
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
    let mut copied = use_signal(|| false);
    let title = doc.title.clone();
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
    let on_copy = move |_| {
        spawn(async move {
            if copy_link(&Route::LatexDocPage { id: board, doc: doc_id }).await {
                copied.set(true);
            } else {
                menu.fail("Couldn't copy the link; copy it from the address bar instead");
            }
        });
    };
    let saving = match work.saving.read().clone() {
        SaveState::Idle => String::new(),
        SaveState::Opening => "Opening…".into(),
        SaveState::Sending => "Saving…".into(),
        SaveState::Saved => "Saved".into(),
        SaveState::Offline => "Offline: will save when it can".into(),
        SaveState::Failed(why) => why,
    };
    let compiling = (work.compiling)();
    let download = on_server(format!("/api/boards/{board}/latex/{doc_id}/pdf?download"));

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
                    label: if copied() { "Link copied".to_owned() } else { format!("Rename, references and more: {title}") },
                    align_end: true,
                    trigger: rsx! { Icon { paths: if copied() { icon::CHECK } else { icon::DOTS }, size: 16 } },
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
                    if has_pdf && !cfg!(feature = "native") {
                        DropdownAction { onclick: move |_| { document::eval(&format!("window.open({download:?}, '_blank', 'noopener')")); },
                            Icon { paths: icon::DOWNLOAD, size: 16 }
                            span { class: "dropdown-item-text", "Download PDF" }
                        }
                    }
                    DropdownAction { onclick: on_copy,
                        Icon { paths: icon::LINK, size: 16 }
                        span { class: "dropdown-item-text", "Copy link" }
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
                    class: "dg-title-input",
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

#[component]
fn TrashedBanner(work: Work, can_delete: bool) -> Element {
    let menu = use_mutation();
    let (board, doc) = (work.board, work.doc);
    rsx! {
        div { class: "dg-banner",
            span { "This document is in the trash. Put it back to change it." }
            if can_delete {
                button { class: "button button-ghost button-small", r#type: "button", disabled: menu.busy(),
                    onclick: move |_| {
                        menu.run_as("put it back", api::latex::restore_latex_doc(board, doc), move |()| {
                            spawn(async move { work.fetch().await });
                        });
                    },
                    "Put it back"
                }
            }
            if let Some(err) = menu.error() {
                span { class: "form-error", "{err}" }
            }
        }
    }
}

/// A box to type a document's new title in: Enter or clicking away saves
/// (`Some`), Esc doesn't (`None`). Also the list's rename box (`mod.rs`).
#[component]
pub(super) fn TitleField(title: String, class: &'static str, on_done: EventHandler<Option<String>>) -> Element {
    let mut draft = use_signal(|| title.clone());
    let mut finished = use_signal(|| false);
    let original = use_signal(|| title.clone());
    let mut finish = move |save: bool| {
        if finished() {
            return;
        }
        finished.set(true);
        let next = draft.peek().trim().to_owned();
        if save && next != *original.peek() && LatexDoc::validate_title(&next).is_ok() {
            on_done.call(Some(next));
        } else {
            on_done.call(None);
        }
    };
    rsx! {
        input {
            class,
            "aria-label": "Document title",
            maxlength: MAX_TITLE as i64,
            value: "{draft}",
            oninput: move |event| draft.set(event.value()),
            onkeydown: move |event| match event.key() {
                Key::Enter => finish(true),
                Key::Escape => finish(false),
                _ => {}
            },
            onblur: move |_| finish(true),
            onmounted: move |event| async move {
                let _ = event.data().set_focus(true).await;
                document::eval("document.activeElement?.select?.();");
            },
        }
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
        let files = event.files();
        for file in files {
            if file.size() > MAX_UPLOAD as u64 {
                action.fail(format!("{} is too big: files can be up to {} MB", file.name(), MAX_UPLOAD / 1024 / 1024));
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
    let path_del = file.path.clone();
    let delete = move |_| {
        let path = path_del.clone();
        spawn(async move {
            let sure = document::eval(&format!("return confirm({:?});", format!("Delete {path} for good?")))
                .join::<bool>()
                .await
                .unwrap_or(false);
            if !sure {
                return;
            }
            match api::latex::delete_latex_file(board, doc, path).await {
                Ok(()) => work.fetch().await,
                Err(err) => onerror.call(format!("Couldn't delete it: {}", error_text(&err))),
            }
        });
    };
    let download = raw_url(board, doc, &file.path);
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
                    if !cfg!(feature = "native") {
                        DropdownAction { onclick: move |_| { document::eval(&format!("window.open({download:?}, '_blank', 'noopener')")); },
                            Icon { paths: icon::DOWNLOAD, size: 16 }
                            span { class: "dropdown-item-text", "Download" }
                        }
                    }
                    if can_edit && !main {
                        DropdownSeparator {}
                        DropdownAction { danger: true, onclick: delete,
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
                        img { src: raw_url(work.board, work.doc, &file.path), alt: "{file.path}" }
                    } else {
                        Icon { paths: icon::DOWNLOAD, size: 28 }
                    }
                    p { class: "lx-preview-name", "{file.path}" }
                    p { class: "lx-note", "{size_text(file.size)}. It can be used in the document, but not edited here." }
                }
            }
            if !can_edit && text {
                div { class: "lx-readonly", "Read only" }
            }
        }
    }
}

fn size_text(bytes: i64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} bytes"),
        b if b < 1024 * 1024 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / 1024.0 / 1024.0),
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
