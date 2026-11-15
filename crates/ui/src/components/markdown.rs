//! Markdown on screen: the `markdown` crate's HTML, drawn (`Markdown`,
//! `WikiMarkdown`, with embeds in place), and what the browser does to it
//! (`start_markdown`). Pages, wiki pages and work items show through the
//! editor instead (`components::editor`), read only or not.

use dioxus::prelude::*;

pub use markdown::{ItemLinks, Mentionable, to_html, to_wiki_html};
use markdown::{Part, split_embeds};

use super::{
    embed::{Embed, InEmbed},
    item_links::LinkSource,
    link_icon::LINK_GLYPH,
};

/// `markdown::to_chat_html`, with the app's icon for links to sites
/// without one of their own.
pub fn to_chat_html(source: &str, people: Mentionable<'_>) -> String {
    markdown::to_chat_html(source, people, &LINK_GLYPH.to_string())
}

/// `source` as HTML, in a `.markdown` block (styled in `markdown.css`).
/// Shows `empty` in its place when there's nothing to show.
#[component]
pub fn Markdown(source: String, #[props(default)] empty: String) -> Element {
    let items = use_item_links();
    if source.trim().is_empty() {
        return rsx! {
            div { class: "markdown markdown-empty", "{empty}" }
        };
    }
    let html = to_html(&source, items.as_ref());
    rsx! {
        MarkdownHtml { html, class: "markdown" }
    }
}

/// From now on, has the browser highlight code blocks in rendered Markdown
/// and draw its Mermaid diagrams, wherever they show (`reader.js`, which
/// only fetches a language, or the diagram drawer, once a page has one).
/// And soon after, once the app's drawn, loads the editor and what it
/// draws with (KaTeX and its fonts: `editor.js`'s `preload`), kept from
/// then on, so every page opens drawn at once. The app's root calls it
/// once.
pub fn start_markdown() {
    let start = document::eval(START_JS);
    let _ = start.send((super::editor::code::MODULES.to_string(), PRELOAD_AFTER_MS));
}

const START_JS: &str = r#"
const [base, after] = await dioxus.recv();
try { (await import(base + '/reader.js')).watchCode(); } catch (e) {}
setTimeout(() => import(base + '/editor.js').then((m) => m.preload()).catch(() => {}), after);
"#;

/// How long after the app starts it loads the editor (`start_markdown`):
/// out of the way of the first screen.
const PRELOAD_AFTER_MS: u32 = 300;

/// How links to other things show here: as the page's `LinkSource` has
/// them, if there's one; inside an embed, as words (embeds go one deep).
pub(crate) fn use_item_links() -> Option<ItemLinks> {
    if try_use_context::<InEmbed>().is_some() {
        return None;
    }
    try_use_context::<LinkSource>().map(|links| links.table())
}

/// Rendered Markdown in a block of `class`, with its embeds drawn where
/// they are.
#[component]
pub(crate) fn MarkdownHtml(html: String, class: String) -> Element {
    let parts = split_embeds(&html);
    if let [Part::Html(html)] = parts.as_slice() {
        return rsx! {
            div { class, dangerous_inner_html: "{html}" }
        };
    }
    rsx! {
        div { class,
            for (i, part) in parts.into_iter().enumerate() {
                match part {
                    Part::Html(html) => rsx! { div { key: "{i}", class: "md-flow", dangerous_inner_html: "{html}" } },
                    Part::Embed(item) => rsx! { Embed { key: "{i}", item } },
                }
            }
        }
    }
}

/// A wiki page's Markdown: as `Markdown` renders it, plus heading ids and
/// `[[links]]`, each going where `links` says (`models::wiki::link_table`:
/// title keys and addresses). A link to a title that isn't there shows as
/// its text, marked as missing.
#[component]
pub fn WikiMarkdown(source: String, links: Vec<(String, String)>, #[props(default)] empty: String) -> Element {
    let items = use_item_links();
    if source.trim().is_empty() {
        return rsx! {
            div { class: "markdown markdown-empty", "{empty}" }
        };
    }
    let html = to_wiki_html(&source, &links, items.as_ref());
    rsx! {
        MarkdownHtml { html, class: "markdown" }
    }
}
