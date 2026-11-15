//! The editor (see the module above): CodeMirror with live preview.
//!
//! The editor itself is JavaScript (`crates/ui/js/src/markdown/`, bundled
//! into `assets/markdown/`), run through `cm_bridge.js`. This side owns the
//! text, and takes `LiveEditor`'s props, with its promise about outside
//! changes (`on_shown`): one that comes while there's typing it hasn't
//! heard yet waits for it.
//!
//! Equations, pictures and links to other things on the board show in the
//! editor as this side renders them (`render_piece`), with the same
//! renderer, rules and link titles as a page being read; it asks, and
//! asks again when the titles change. In a wiki, it's told the wiki's
//! pages for its `[[links]]`.
//!
//! Tables show as a grid (in `js/src/markdown/table.js`) whose cells are
//! typed in there; changes to the grid itself (rows and columns added,
//! moved or deleted, sorting, a checkbox column) are `table::TableOp`s,
//! done here on the table's Markdown (`table_op`), which goes back.
//!
//! Its menus (`/` commands, emoji, the link and template pickers, formatting) are
//! worked out here (`menus`) for the editor to show and make. `/image` uploads the file picked here, and
//! the editor puts the picture in where the command was.

mod menus;

use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::{document::Eval, html::FileData, prelude::*};
use serde::{Deserialize, Serialize};

use self::menus::{Edit, Kind, Menu, Offers, Place};
use super::{
    PLACEHOLDER,
    format::Format,
    shared_text::{Hooks, SharedText},
    table::{TABLE_OPS, Table, TableOp},
    templates::TemplateSource,
};
use crate::{
    components::{
        emoji,
        item_links::LinkSource,
        markdown::{ItemLinks, to_html, to_wiki_html, use_item_links},
        pictures::{PictureTarget, picture_markdown},
        take_picked_files,
    },
    sleep,
};
use models::{
    item::LinkTarget,
    text_changes::{self, Change},
};

const BRIDGE: &str = include_str!("cm_bridge.js");
// `dx serve` copies this folder when it builds the app, not when what's in
// it changes: after `npm run build` in `crates/ui/js`, it serves the new
// bundle from its next rebuild (a change to Rust code, or a restart). It
// also bundles each script's chunks back into it, so a path relative to a
// chunk can't be counted on (see `math.js`'s fonts). The app loads its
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
        /// The table menu: `[slug, label]` each.
        ops: Vec<(&'static str, &'static str)>,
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
    Rendered {
        items: Vec<Rendered>,
    },
    /// A table op done: the table's new Markdown (empty: it's gone), and
    /// the cell to go to.
    Tabled {
        key: String,
        src: String,
        row: usize,
        col: usize,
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
    Flush,
    Wiki {
        links: Option<&'a [(String, String)]>,
    },
    Anchors {
        list: &'a [String],
    },
    Start,
    Destroy,
}

/// A piece of Markdown it asked to have rendered, and the HTML.
#[derive(Serialize)]
struct Rendered {
    key: String,
    html: String,
}

#[derive(Deserialize)]
struct ToRender {
    key: String,
    src: String,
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
    Render {
        items: Vec<ToRender>,
    },
    Open {
        href: String,
    },
    /// A table op (`TableOp::slug`, or `move_row` with `to`) on table `src`
    /// from the cell at `row`, `col`; `key` matches the answer to it.
    Table {
        key: String,
        src: String,
        op: String,
        row: usize,
        col: usize,
        to: Option<usize>,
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
    // The box's id, this editor's own: one closing as another opens with
    // the same `id` (another page) can still be on the page as this one's
    // bridge looks for its box, in the apps (see `cm_bridge.js`).
    let mount = use_hook(|| {
        static MOUNTS: AtomicU64 = AtomicU64::new(0);
        format!("{id}-cm{}", MOUNTS.fetch_add(1, Ordering::Relaxed))
    });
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
    let mut targets = use_signal(Vec::<LinkTarget>::new);
    let mut searching = use_signal(|| 0u64);
    let mut uploading = use_signal(|| false);
    let mut picture_error = use_signal(|| None::<String>);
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
        use_hook(move || {
            let (text, at, token) = match shared {
                Some(shared) => shared.attach(Hooks { opened: Some(reset), offer: Some(offer) }),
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
                ops: TABLE_OPS
                    .iter()
                    .filter(|op| **op != TableOp::AsMarkdown)
                    .map(|op| (op.slug(), op.label()))
                    .collect(),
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
                        FromJs::Render { items } => {
                            let links = items_now.peek().clone();
                            let items = items
                                .into_iter()
                                .map(|item| Rendered { html: render_piece(&item.src, links.as_ref()), key: item.key })
                                .collect();
                            let _ = eval.send(ToJs::Rendered { items });
                        }
                        FromJs::Table { key, src, op, row, col, to } => {
                            if let Some((src, row, col)) = table_op(&src, &op, row, col, to) {
                                let _ = eval.send(ToJs::Tabled { key, src, row, col });
                            }
                        }
                        FromJs::Menu { seq, kind, place } => {
                            let menu = match kind {
                                Kind::Slash => menus::command_menu(&place, offers),
                                Kind::Emoji => menus::emoji_menu(place.query()),
                                Kind::Format => menus::format_menu(place.cell),
                                Kind::Template => match templates {
                                    Some(templates) => menus::template_menu(&templates.find(place.query())),
                                    None => continue,
                                },
                                Kind::Link | Kind::Embed => {
                                    // Looked for once typing pauses; only
                                    // the latest search answers.
                                    let embed = kind == Kind::Embed;
                                    let query = place.query().trim().to_owned();
                                    searching.set(seq);
                                    let Some(links) = links else {
                                        continue;
                                    };
                                    if query.chars().count() > MAX_LINK_SEARCH {
                                        let _ =
                                            eval.send(ToJs::Menu { seq, menu: menus::link_menu(&[], embed, false) });
                                        continue;
                                    }
                                    spawn(async move {
                                        sleep(LINK_SEARCH_MS).await;
                                        if *searching.peek() != seq {
                                            return;
                                        }
                                        let found = links.find(query).await;
                                        if *searching.peek() == seq {
                                            let menu = menus::link_menu(&found, embed, true);
                                            targets.set(found);
                                            let _ = eval.send(ToJs::Menu { seq, menu });
                                        }
                                    });
                                    continue;
                                }
                            };
                            let _ = eval.send(ToJs::Menu { seq, menu });
                        }
                        FromJs::Pick { seq, kind, index, place } => {
                            let edit = match kind {
                                Kind::Slash => menus::commands_at(&place, offers)
                                    .get(index)
                                    .map(|c| menus::command_edit(&place, c)),
                                Kind::Emoji if place.query().ends_with(':') => menus::shortcode_edit(&place),
                                Kind::Emoji => emoji::find(place.query(), emoji::MENU_LIMIT)
                                    .get(index)
                                    .map(|found| menus::emoji_edit(&place, found)),
                                Kind::Format => {
                                    menus::formats(place.cell).get(index).map(|f| menus::format_edit_at(&place, *f))
                                }
                                // Its text is fetched first: the edit's
                                // sent once it's here.
                                Kind::Template => {
                                    let choice = templates.and_then(|t| t.find(place.query()).get(index).cloned());
                                    let (Some(templates), Some(choice)) = (templates, choice) else {
                                        let _ = eval.send(ToJs::Edit { seq, edit: None });
                                        continue;
                                    };
                                    spawn(async move {
                                        let edit = match templates.text(choice.id).await {
                                            Ok(body) => Some(menus::template_edit(&place, &body)),
                                            Err(err) => {
                                                picture_error.set(Some(format!("Couldn't use that template: {err}")));
                                                None
                                            }
                                        };
                                        let _ = eval.send(ToJs::Edit { seq, edit });
                                    });
                                    continue;
                                }
                                Kind::Link | Kind::Embed => {
                                    let target = targets.peek().get(index).cloned();
                                    target.map(|target| {
                                        if let Some(links) = links {
                                            links.picked(&target);
                                        }
                                        menus::link_edit(&place, &target, kind == Kind::Embed)
                                    })
                                }
                            };
                            let _ = eval.send(ToJs::Edit { seq, edit });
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
            items_now.set(items);
            if let Some(js) = *js.peek() {
                let _ = js.send(ToJs::Flush);
            }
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
                Ok(url) => {
                    if let Some(js) = *js.peek() {
                        let _ = js.send(ToJs::Picture { markdown: picture_markdown(&name, &url) });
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
            // server, it holds the text as HTML for whatever reads pages
            // without running them (search engines), never shown: the
            // bridge empties it.
            div {
                id: "{mount}",
                class: if ready() || (slow() && mounted()) { "le-code-mount markdown" } else { "le-code-mount le-code-waiting markdown" },
                dangerous_inner_html: server_html(&source, wiki_links.as_deref()),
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

/// The text as HTML in the editor's box, rendered on the server, for what
/// reads pages without running them; in the browser and the apps, nothing
/// (the editor draws it).
fn server_html(source: &str, wiki: Option<&[(String, String)]>) -> String {
    if !cfg!(feature = "server") {
        return String::new();
    }
    match wiki {
        Some(links) => to_wiki_html(source, links, None),
        None => to_html(source, None),
    }
}

/// `src`, a piece of a page's Markdown (an equation, a picture, a link to
/// something on the board), as a page being read shows it, without the
/// paragraph around it. An embed shows as a link to what it embeds, here.
fn render_piece(src: &str, items: Option<&ItemLinks>) -> String {
    let src = match src.strip_prefix('!') {
        Some(link) if link.contains("](item:") => link,
        _ => src,
    };
    let html = to_html(src, items);
    let html = html.trim_end();
    html.strip_prefix("<p>").and_then(|inner| inner.strip_suffix("</p>")).unwrap_or(html).to_owned()
}

/// Table `src` changed by op `slug` from the cell at `row`, `col` (the
/// header is row 0), or `move_row` to row `to`: its new Markdown (empty
/// when it's deleted, or its last row or column was) and the cell to go
/// to. `None` if it isn't a table, or the op's unknown or does nothing.
fn table_op(src: &str, slug: &str, row: usize, col: usize, to: Option<usize>) -> Option<(String, usize, usize)> {
    let mut table = Table::parse(src)?;
    let (row, col) = match (slug, to) {
        ("move_row", Some(to)) => {
            if !table.move_row(row, to) {
                return None;
            }
            (to, col)
        }
        _ => match TableOp::from_slug(slug)? {
            TableOp::DeleteTable => return Some((String::new(), 0, 0)),
            op => op.apply(&mut table, row, col)?,
        },
    };
    let src = if table.is_empty() { String::new() } else { table.to_markdown() };
    Some((src, row, col))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_ops_rewrite_the_tables_markdown() {
        let src = "| a | b |\n| --- | ---: |\n| 2 | x |\n| 10 | y |\n| 1 | z |";
        let (sorted, row, col) = table_op(src, "sort_descending", 2, 0, None).unwrap();
        assert_eq!(sorted, "| a | b |\n| --- | ---: |\n| 10 | y |\n| 2 | x |\n| 1 | z |");
        assert_eq!((row, col), (0, 0));
        let (moved, row, _) = table_op(src, "move_row", 3, 0, Some(1)).unwrap();
        assert!(moved.contains("| a | b |\n| --- | ---: |\n| 1 | z |\n| 2 | x |\n| 10 | y |"), "{moved}");
        assert_eq!(row, 1);
        let (wider, _, col) = table_op(src, "column_right", 1, 1, None).unwrap();
        assert!(wider.starts_with("| a | b |  |"), "{wider}");
        assert_eq!(col, 2);
        assert_eq!(table_op(src, "delete_table", 0, 0, None).unwrap().0, "");
        assert!(table_op(src, "move_row", 0, 0, Some(2)).is_none(), "the header stays put");
        assert!(table_op("not a table", "row_below", 0, 0, None).is_none());
        assert!(table_op(src, "as_markdown", 0, 0, None).is_none());
    }

    #[test]
    fn pieces_render_as_a_page_does_without_their_paragraph() {
        let math = render_piece("$x^2$", None);
        assert!(math.starts_with(r#"<span class="md-math""#) && !math.contains("<p>"), "{math}");
        let display = render_piece("$$\\frac{a}{b}$$", None);
        assert!(display.contains(r#"display="block""#), "{display}");
        let picture = render_piece("![A cat](https://example.com/cat.png)", None);
        assert!(picture.starts_with("<img") && picture.contains(r#"alt="A cat""#), "{picture}");
    }

    #[test]
    fn unsafe_pictures_are_dropped_and_embeds_are_links() {
        assert!(!render_piece("![x](javascript:alert(1))", None).contains("javascript"));
        let embed = render_piece("![](item:page/6fbd1ffb-2261-4a17-8d27-3cd7f4f12f4a)", None);
        assert!(!embed.contains("<!--") && !embed.contains("item:"), "{embed}");
    }
}
