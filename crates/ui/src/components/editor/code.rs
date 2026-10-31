//! The CodeMirror Markdown editor, Obsidian style: the text stays Markdown,
//! shown styled as it's typed, with its marks (`## `, `**`, a link's URL)
//! hidden but where the cursor is. It's replacing the block editor
//! (`Editing`) a stage at a time; until it does everything that one does,
//! it's off unless switched on (`use_code_editor`, `set_code_editor`).
//!
//! The editor itself is JavaScript (`crates/ui/js/src/markdown/`, bundled
//! into `assets/markdown/`), run through `cm_bridge.js`. This side owns the
//! text, and takes the same props as `LiveEditor`, with the same promise
//! about outside changes (`on_shown`): one that comes while there's typing
//! it hasn't heard yet waits for it.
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

use dioxus::{document::Eval, prelude::*};
use serde::{Deserialize, Serialize};

use super::{
    PLACEHOLDER,
    table::{TABLE_OPS, Table, TableOp},
};
use crate::components::markdown::{ItemLinks, Markdown, WikiMarkdown, to_html, use_item_links};

const BRIDGE: &str = include_str!("cm_bridge.js");
// `dx serve` copies this folder when it builds the app, not when what's in
// it changes: after `npm run build` in `crates/ui/js`, it serves the new
// bundle from its next rebuild (a change to Rust code, or a restart).
const MODULES: Asset = asset!("/assets/markdown", AssetOptions::folder());
/// Where the switch is kept, on this device.
const SWITCH_KEY: &str = "sandhouse.code-editor";

/// What the bridge is told.
#[derive(Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum ToJs<'a> {
    Init {
        mount: &'a str,
        base: String,
        text: &'a str,
        placeholder: &'a str,
        wiki: Option<&'a [(String, String)]>,
        /// The table menu: `[slug, label]` each.
        ops: Vec<(&'static str, &'static str)>,
    },
    Offer {
        text: &'a str,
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
    Flush,
    Wiki {
        links: Option<&'a [(String, String)]>,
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
    Ready,
    Typed {
        text: String,
    },
    Shown {
        text: String,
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
    Leave,
    Failed {
        message: String,
    },
}

/// Whether this device uses this editor: `None` until it's been read from
/// the browser's storage.
static SWITCH: GlobalSignal<Option<bool>> = Signal::global(|| None);

/// Whether to use this editor rather than the block one. Off on the server
/// and until the browser says.
pub fn use_code_editor() -> bool {
    use_effect(|| {
        if SWITCH.peek().is_none() {
            spawn(async {
                let on = document::eval(&format!("return localStorage.getItem({SWITCH_KEY:?}) === '1'"))
                    .join::<bool>()
                    .await
                    .unwrap_or(false);
                *SWITCH.write() = Some(on);
            });
        }
    });
    SWITCH().unwrap_or(false)
}

/// Switches this editor on or off, on this device.
pub fn set_code_editor(on: bool) {
    let script = match on {
        true => format!("localStorage.setItem({SWITCH_KEY:?}, '1')"),
        false => format!("localStorage.removeItem({SWITCH_KEY:?})"),
    };
    document::eval(&script);
    *SWITCH.write() = Some(on);
}

#[component]
pub(super) fn CodeEditor(
    id: String,
    source: String,
    on_change: EventHandler<String>,
    on_leave: EventHandler<()>,
    wiki_links: Option<Vec<(String, String)>>,
    start: Option<Signal<u64>>,
    on_shown: Option<EventHandler<String>>,
) -> Element {
    let mount = format!("{id}-cm");
    let mut js = use_signal(|| None::<Eval>);
    let mut ready = use_signal(|| false);
    let mut failed = use_signal(|| None::<String>);
    // The text the editor was last known to show: what it started with, or
    // last said it typed or took in.
    let mut known = use_signal(|| source.clone());
    // Links to other things, as looked up for this text so far: what the
    // editor's pieces render with.
    let items = use_item_links();
    let mut items_now = use_signal(|| items.clone());

    {
        let mount = mount.clone();
        let text = source.clone();
        let wiki = wiki_links.clone();
        use_hook(move || {
            let eval = document::eval(BRIDGE);
            let _ = eval.send(ToJs::Init {
                mount: &mount,
                base: MODULES.to_string(),
                text: &text,
                placeholder: PLACEHOLDER,
                wiki: wiki.as_deref(),
                ops: TABLE_OPS
                    .iter()
                    .filter(|op| **op != TableOp::AsMarkdown)
                    .map(|op| (op.slug(), op.label()))
                    .collect(),
            });
            js.set(Some(eval));
            spawn(async move {
                let mut eval = eval;
                while let Ok(msg) = eval.recv::<FromJs>().await {
                    match msg {
                        FromJs::Ready => ready.set(true),
                        FromJs::Typed { text } => {
                            known.set(text.clone());
                            on_change.call(text);
                        }
                        FromJs::Shown { text } => {
                            known.set(text.clone());
                            if let Some(on_shown) = on_shown {
                                on_shown.call(text);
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

    // A change from outside: offered, and taken in unless there's typing on
    // its way, which comes back first.
    use_effect(use_reactive!(|source| {
        if source != *known.peek()
            && let Some(js) = *js.peek()
        {
            let _ = js.send(ToJs::Offer { text: &source });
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

    // Enter in a page's title: to the top of the text. Counted from where
    // it was when the editor opened.
    let opened_at = use_hook(|| start.map(|start| *start.peek()));
    use_effect(move || {
        if let (Some(start), Some(opened_at)) = (start, opened_at)
            && start() != opened_at
            && let Some(js) = *js.peek()
        {
            let _ = js.send(ToJs::Start);
        }
    });

    use_drop(move || {
        if let Some(js) = *js.peek() {
            let _ = js.send(ToJs::Destroy);
        }
    });

    rsx! {
        div { id: "{id}", class: "le le-code",
            // CodeMirror's, run by the bridge; never by Dioxus.
            div { id: "{mount}", class: "le-code-mount markdown", hidden: !ready() }
            // Until it's in: the text as it reads.
            if !ready() {
                match wiki_links {
                    Some(links) => rsx! { WikiMarkdown { source: source.clone(), links, empty: PLACEHOLDER } },
                    None => rsx! { Markdown { source: source.clone(), empty: PLACEHOLDER } },
                }
            }
            if let Some(message) = failed() {
                p { class: "form-error", "The editor couldn't load ({message}). Reload the page to try again." }
            }
        }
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
        assert!(math.starts_with("<math") && !math.contains("<p>"), "{math}");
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
