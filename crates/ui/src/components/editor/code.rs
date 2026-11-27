//! The editor (see the module above): CodeMirror with live preview.
//!
//! The editor itself is JavaScript (`crates/ui/js/src/markdown/`, bundled
//! into `assets/markdown/`), run through `cm_bridge.js`. This side owns the
//! text, and takes `LiveEditor`'s props, with its promise about outside
//! changes (`on_shown`): one that comes while there's typing it hasn't
//! heard yet waits for it.
//!
//! Pictures and links to other things on the board show as the app's own
//! renderer has them (`markdown::piece_html`), which the editor calls
//! itself, as wasm beside it (`crates/editor-core`), with the link titles
//! this side tells it (`ItemLinks`, again when they change). Equations it
//! sets with KaTeX. In a wiki, it's told the wiki's pages for its
//! `[[links]]`.
//!
//! Tables show as a grid (in `js/src/markdown/table.js`) whose cells are
//! typed in there; changes to the grid itself (rows and columns added,
//! moved or deleted, sorting, a checkbox column) are `table::TableOp`s,
//! which the editor runs on the table's Markdown the same way
//! (`markdown::table::run_op`, in its wasm).
//!
//! Its menus (`/` commands, emoji, the link and template pickers, formatting) are
//! worked out here (`menus`) for the editor to show and make. `/image` uploads the file picked here, and
//! the editor puts the picture in where the command was.

mod menus;

use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::{document::Eval, html::FileData, prelude::*};
use serde::{Deserialize, Serialize};

use self::menus::{Edit, Kind, Menu, Menus, Offers, Place};
use super::{
    PLACEHOLDER,
    format::Format,
    shared_text::{Hooks, People, Placed, SharedText, ShownCaret},
    table::{TABLE_OPS, TableOp},
    templates::TemplateSource,
};
use crate::{
    components::{
        item_links::LinkSource,
        markdown::{ItemLinks, editor_html, use_item_links},
        pictures::{PictureTarget, picture_markdown},
        take_picked_files,
    },
    sleep,
};
use models::{
    gateway::CARET_REFRESH_SECS,
    item::LinkTarget,
    text_changes::{self, Change},
};

const BRIDGE: &str = include_str!("cm_bridge.js");
// `dx serve` copies this folder when it builds the app, not when what's in
// it changes: after `npm run build` in `crates/ui/js`, it serves the new
// bundle from its next rebuild (a change to Rust code, or a restart). It
// also bundles each script's chunks back into it (release builds undo that:
// `build/includes/split-markdown.sh`), so a path relative to a chunk can't
// be counted on (see `math.js`'s fonts). The app loads its
// `reader.js` and `editor.js` as it starts (`markdown::start_markdown`).
pub(crate) const MODULES: Asset = asset!("/assets/markdown", AssetOptions::folder());
/// How long typing in the link picker pauses before it searches, in
/// milliseconds; and the longest search it keeps open for.
const LINK_SEARCH_MS: u32 = 150;
const MAX_LINK_SEARCH: usize = 80;
/// How long the editor waits for its first look to come in (equations,
/// pictures and links' titles drawn), in milliseconds, before it shows as
/// it is. Nothing else ever draws the text meanwhile (read only too, it's
/// this editor), so it never changes look.
const SLOW_LOAD_MS: u32 = 1000;

/// What the bridge is told.
#[derive(Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum ToJs<'a> {
    Init {
        mount: &'a str,
        base: String,
        text: &'a str,
        /// The text's rev (`text_sync`): what its first typing is at.
        rev: u64,
        /// Not to be typed in: read only, or a shared text still opening.
        #[serde(rename = "readOnly")]
        read_only: bool,
        placeholder: &'a str,
        wiki: Option<&'a [(String, String)]>,
        /// The headings' anchors, for a reader's "On this page".
        anchors: Option<&'a [String]>,
        /// Its links to other things, as looked up so far.
        items: Option<&'a ItemLinks>,
        /// The table menu: `[slug, label]` each.
        ops: Vec<(&'static str, &'static str)>,
        /// How often to say where the caret is while it hasn't moved, in
        /// ms; never, for a text not shared.
        #[serde(rename = "caretEvery")]
        caret_every: Option<u32>,
    },
    /// Others' changes to the text as of `rev`, to take in unless there's
    /// typing it hasn't sent (`text_sync::Offer`).
    Offer {
        seq: u64,
        rev: u64,
        changes: &'a [Change],
    },
    /// Whether it can be typed in.
    #[serde(rename = "readonly")]
    ReadOnly {
        on: bool,
    },
    /// The text to start over from, at `rev`, dropping typing not sent.
    Reset {
        text: &'a str,
        rev: u64,
    },
    /// A menu asked for with `seq`.
    Menu {
        seq: u64,
        menu: Menu,
    },
    /// What a choice (or shortcut) asked for with `seq` does; `None`: nothing.
    Edit {
        seq: u64,
        edit: Option<Edit>,
    },
    /// A picture uploaded for `/image`, to put in.
    Picture {
        markdown: String,
    },
    /// Its links to other things, as looked up now (`None`: as words).
    Items {
        items: Option<&'a ItemLinks>,
    },
    Wiki {
        links: Option<&'a [(String, String)]>,
    },
    Anchors {
        list: &'a [String],
    },
    /// Others' carets, all of them, in the text as of `rev`.
    Carets {
        rev: u64,
        list: Vec<ShownCaret>,
    },
    Start,
    Destroy,
}

/// What it says.
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum FromJs {
    /// In its box (not yet showing: `Ready`).
    Mounted,
    Ready,
    /// Typing since the last, as changes to the text at `rev`.
    Typed {
        rev: u64,
        changes: Vec<Change>,
    },
    /// Offer `seq` taken in.
    Shown {
        seq: u64,
    },
    /// Where the selection is, `[anchor, head]` in the text at `rev`;
    /// none: focus left it.
    Caret {
        rev: u64,
        sel: Option<(usize, usize)>,
    },
    Open {
        href: String,
    },
    /// A menu to show: what it lists at `place`.
    Menu {
        seq: u64,
        kind: Kind,
        place: Place,
    },
    /// The menu's `index`th item chosen at `place`.
    Pick {
        seq: u64,
        kind: Kind,
        index: usize,
        place: Place,
    },
    /// A formatting shortcut (Ctrl/Cmd and `letter`) on the selection at
    /// `place`.
    Shortcut {
        seq: u64,
        letter: String,
        place: Place,
    },
    Leave,
    Failed {
        message: String,
    },
}

#[component]
pub(super) fn CodeEditor(
    id: String,
    source: String,
    editable: bool,
    /// What it says empty: the placeholder if blank.
    empty: String,
    anchors: Option<Vec<String>>,
    on_change: EventHandler<String>,
    on_leave: EventHandler<()>,
    wiki_links: Option<Vec<(String, String)>>,
    start: Option<Signal<u64>>,
    autofocus: bool,
    shared: Option<SharedText>,
) -> Element {
    let mount = use_hook(|| mount_id(&id));
    let mut js = use_signal(|| None::<Eval>);
    // The token `shared.attach` gave, to detach with.
    let mut attached = use_signal(|| 0u64);
    let mut ready = use_signal(|| false);
    // In its box, if not showing yet.
    let mut mounted = use_signal(|| false);
    // Still not ready after `SLOW_LOAD_MS`.
    let mut slow = use_signal(|| false);
    // Shared, it can't be typed in until the text's open.
    let read_only = !editable || shared.is_some_and(|shared| !(shared.ready)());
    use_hook(|| {
        spawn(async move {
            sleep(SLOW_LOAD_MS).await;
            slow.set(true);
        })
    });
    let mut failed = use_signal(|| None::<String>);
    // Without `shared`, the text it shows, and its rev: what it started
    // with, changed as it's typed into (`on_change` hears it whole).
    let mut known = use_signal(|| source.clone());
    let mut rev = use_signal(|| 0u64);
    // Links to other things, as looked up for this text so far: what the
    // editor's pieces render with.
    let items = use_item_links();
    let mut items_now = use_signal(|| items.clone());
    // What its menus can offer, and the link picker's latest finds and the
    // search they're for.
    let links = try_use_context::<LinkSource>().filter(LinkSource::can_link);
    let pictures = try_use_context::<PictureTarget>();
    let templates = try_use_context::<TemplateSource>();
    let offers = Offers { links: links.is_some(), pictures: pictures.is_some(), templates: templates.is_some() };
    let mut uploading = use_signal(|| false);
    let mut picture_error = use_signal(|| None::<String>);
    let lists = Menus {
        offers,
        links,
        templates,
        targets: use_signal(Vec::<LinkTarget>::new),
        searching: use_signal(|| 0u64),
        error: picture_error,
    };
    // Bumped to empty the file box after each pick.
    let mut picks = use_signal(|| 0u32);

    {
        let mount = mount.clone();
        let text = source.clone();
        let wiki = wiki_links.clone();
        let anchors = anchors.clone();
        let empty = empty.clone();
        // Shared, it hears others' changes, and starts over from the text
        // when it's opened again.
        let offer = use_callback(move |offer: super::text_sync::Offer| {
            if let Some(js) = *js.peek() {
                let _ = js.send(ToJs::Offer { seq: offer.seq, rev: offer.rev, changes: &offer.changes });
            }
        });
        let reset = use_callback(move |(text, rev): (String, u64)| {
            if let Some(js) = *js.peek() {
                let _ = js.send(ToJs::Reset { text: &text, rev });
            }
        });
        // Others' carets, with who they are, where the board says.
        let people = try_use_context::<People>();
        let carets = use_callback(move |(rev, placed): (u64, Vec<Placed>)| {
            if let (Some(js), Some(people)) = (*js.peek(), people) {
                let _ = js.send(ToJs::Carets { rev, list: people.show(placed) });
            }
        });
        use_hook(move || {
            let (text, at, token) = match shared {
                Some(shared) => shared.attach(Hooks {
                    opened: Some(reset),
                    offer: Some(offer),
                    carets: people.is_some().then_some(carets),
                }),
                None => (text, 0, 0),
            };
            attached.set(token);
            let eval = document::eval(BRIDGE);
            let _ = eval.send(ToJs::Init {
                mount: &mount,
                base: MODULES.to_string(),
                text: &text,
                rev: at,
                read_only,
                placeholder: if empty.is_empty() { PLACEHOLDER } else { &empty },
                wiki: wiki.as_deref(),
                anchors: anchors.as_deref(),
                items: items_now.peek().as_ref(),
                ops: TABLE_OPS
                    .iter()
                    .filter(|op| **op != TableOp::AsMarkdown)
                    .map(|op| (op.slug(), op.label()))
                    .collect(),
                caret_every: shared.map(|_| CARET_REFRESH_SECS * 1000),
            });
            js.set(Some(eval));
            if let Some(shared) = shared {
                shared.refresh();
            }
            spawn(async move {
                let mut eval = eval;
                while let Ok(msg) = eval.recv::<FromJs>().await {
                    match msg {
                        FromJs::Mounted => mounted.set(true),
                        FromJs::Ready => ready.set(true),
                        FromJs::Typed { rev: at, changes } => match shared {
                            Some(shared) => shared.typed(at, changes),
                            None => {
                                // Out of step (it started over meanwhile):
                                // dropped, as the shared text's are.
                                let applied =
                                    at == *rev.peek() && text_changes::apply(&mut known.write(), &changes).is_ok();
                                if applied {
                                    rev += 1;
                                    on_change.call(known.peek().clone());
                                }
                            }
                        },
                        FromJs::Shown { seq } => {
                            if let Some(shared) = shared {
                                shared.took(seq);
                            }
                        }
                        FromJs::Caret { rev: at, sel } => {
                            if let Some(shared) = shared {
                                shared.caret(at, sel);
                            }
                        }
                        FromJs::Menu { seq, kind, place } => menus::menu_for(lists, eval, seq, kind, place),
                        FromJs::Pick { seq, kind, index, place } => {
                            menus::edit_for(lists, eval, seq, kind, index, place)
                        }
                        FromJs::Shortcut { seq, letter, place } => {
                            let edit = Format::from_shortcut(&letter.to_lowercase())
                                .filter(|format| menus::formats(place.cell).contains(format))
                                .map(|format| menus::format_edit_at(&place, format));
                            let _ = eval.send(ToJs::Edit { seq, edit });
                        }
                        FromJs::Open { href } => {
                            navigator().push(href.as_str());
                        }
                        FromJs::Leave => on_leave.call(()),
                        FromJs::Failed { message } => failed.set(Some(message)),
                    }
                }
            });
        });
    }

    // Not shared, a change from outside: the editor starts over from it.
    // (Shared, `source` is just what shows while it loads.)
    use_effect(use_reactive!(|source| {
        if shared.is_none()
            && source != *known.peek()
            && let Some(js) = *js.peek()
        {
            let _ = js.send(ToJs::Reset { text: &source, rev: 0 });
            known.set(source);
            rev.set(0);
        }
    }));

    // Typing allowed once a shared text is open.
    let was_read_only = use_hook(|| CopyValue::new(read_only));
    use_effect(use_reactive!(|read_only| {
        let mut was = was_read_only;
        if *was.peek() != read_only {
            was.set(read_only);
            if let Some(js) = *js.peek() {
                let _ = js.send(ToJs::ReadOnly { on: read_only });
            }
        }
    }));

    // Links' titles came in or changed: rendered again.
    use_effect(use_reactive!(|items| {
        if *items_now.peek() != items {
            if let Some(js) = *js.peek() {
                let _ = js.send(ToJs::Items { items: items.as_ref() });
            }
            items_now.set(items);
        }
    }));

    // The text's headings changed: their anchors again.
    let anchors_now = use_hook(|| CopyValue::new(anchors.clone()));
    use_effect(use_reactive!(|anchors| {
        let mut anchors_now = anchors_now;
        if *anchors_now.peek() != anchors {
            if let (Some(js), Some(list)) = (*js.peek(), anchors.as_deref()) {
                let _ = js.send(ToJs::Anchors { list });
            }
            anchors_now.set(anchors);
        }
    }));

    // A wiki's pages changed (one added or renamed): its `[[links]]` again.
    let wiki_now = use_hook(|| CopyValue::new(wiki_links.clone()));
    use_effect(use_reactive!(|wiki_links| {
        let mut wiki_now = wiki_now;
        if *wiki_now.read() != wiki_links {
            if let Some(js) = *js.peek() {
                let _ = js.send(ToJs::Wiki { links: wiki_links.as_deref() });
            }
            wiki_now.set(wiki_links);
        }
    }));

    // To the top of the text: on opening, with `autofocus`, and when
    // `start` moves on from where it was then (Enter in a page's title).
    // Not before it's ready: its box is hidden till then, and a hidden box
    // can't take focus.
    let opened_at = use_hook(|| start.map(|start| *start.peek()));
    use_effect(move || {
        let bumped = matches!((start, opened_at), (Some(start), Some(at)) if start() != at);
        if (autofocus || bumped)
            && ready()
            && let Some(js) = *js.peek()
        {
            let _ = js.send(ToJs::Start);
        }
    });

    // The file picked for `/image`: uploaded, then put in.
    let mut add_picture = move |file: FileData| {
        let Some(target) = pictures else {
            return;
        };
        let name = file.name();
        uploading.set(true);
        picture_error.set(None);
        spawn(async move {
            match target.upload(file).await {
                Ok((url, size)) => {
                    if let Some(js) = *js.peek() {
                        let _ = js.send(ToJs::Picture { markdown: picture_markdown(&name, &url, size) });
                    }
                }
                Err(why) => picture_error.set(Some(why)),
            }
            uploading.set(false);
            picks += 1;
        });
    };

    use_drop(move || {
        if let Some(shared) = shared {
            shared.detach(*attached.peek());
            shared.caret(0, None);
        }
        if let Some(js) = *js.peek() {
            let _ = js.send(ToJs::Destroy);
        }
    });

    rsx! {
        div { id: "{id}", class: "le le-code",
            // CodeMirror's, run by the bridge; never by Dioxus. Out of
            // sight until its first look is in (or that's slow and it's
            // in its box: then as it is), but laid out, so it can draw
            // itself and the page keeps its height. Rendered on the
            // server, it holds the text as the editor draws it
            // (`markdown::editor_html`), showing from the start: the
            // editor takes its place once it's drawn the same (the
            // bridge), and hydrating keeps the server's class.
            div {
                id: "{mount}",
                class: if cfg!(feature = "server") || ready() || (slow() && mounted()) { "le-code-mount markdown" } else { "le-code-mount le-code-waiting markdown" },
                dangerous_inner_html: server_html(&source, wiki_links.as_deref(), items.as_ref(), read_only),
            }
            if pictures.is_some() {
                // `/image`'s file box, opened by the editor.
                input {
                    key: "{picks}",
                    id: "{mount}-picture",
                    class: "le-picture",
                    r#type: "file",
                    accept: "image/png,image/jpeg,image/webp,image/gif",
                    hidden: true,
                    tabindex: "-1",
                    onchange: move |event: FormEvent| {
                        take_picked_files(&event, move |files| {
                            if let Some(file) = files.into_iter().next() {
                                add_picture(file);
                            }
                        });
                    },
                }
            }
            if uploading() {
                div { class: "le-status", role: "status", "Uploading picture…" }
            }
            if let Some(err) = picture_error() {
                div { class: "form-error le-status", role: "alert", "{err}" }
            }
            if let Some(message) = failed() {
                p { class: "form-error", "The editor couldn't load ({message}). Reload the page to try again." }
            }
        }
    }
}

/// The id of the editor's box, which the bridge finds it by.
///
/// On the server and in the browser, `{id}-cm`: the same on both sides,
/// because hydrating keeps the server's attributes. An id the two worked
/// out apart (a counter) leaves the bridge looking for a box that isn't
/// there, and server-rendered text (a public wiki) hidden for good.
///
/// In the apps, it's unique to this editor. Dioxus sends the page's changes
/// by another way than it runs the bridge, so the box of an editor that just
/// closed (the page before, its editor with the same `id`) can still be on
/// the page, let go of, when the next one's bridge looks for its own. Found
/// by a shared id, the new editor drew into the box about to go, and its own
/// stayed empty: moving quickly between pages showed none of their text.
fn mount_id(id: &str) -> String {
    if cfg!(feature = "native") {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        format!("{id}-cm-{}", NEXT.fetch_add(1, Ordering::Relaxed))
    } else {
        format!("{id}-cm")
    }
}

/// The text in the editor's box, rendered on the server, as the editor
/// draws it; in the browser and the apps, nothing (the editor draws it).
fn server_html(source: &str, wiki: Option<&[(String, String)]>, items: Option<&ItemLinks>, read_only: bool) -> String {
    if !cfg!(feature = "server") {
        return String::new();
    }
    editor_html(source, wiki, items, read_only)
}
