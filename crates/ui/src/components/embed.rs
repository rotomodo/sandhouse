//! An embed: another thing on a board shown in place in a text
//! (`![](item:…)` on a line of its own; see `markdown`), as its page's
//! `LinkSource` looked it up. A frame with what it is and its title, which
//! opens it, around a preview: a page's opening words, a work item's
//! state, the whole diagram, a presentation's first slide, a deck's size.
//!
//! What's inside an embed doesn't embed again (`InEmbed`): links in a
//! slide shown in one are just their words. So embeds go one deep, and an
//! embed can't loop back on itself.

use dioxus::prelude::*;

use models::item::{ItemKind, ItemRef, LinkTarget, Preview};

use super::{
    Markdown,
    icon::{self, Icon},
    item_links::LinkSource,
};
use crate::pages::{DiagramThumb, SlideView};

/// Said by context inside an embed's preview: render links as words, and
/// embeds as links.
#[derive(Clone, Copy)]
pub(crate) struct InEmbed;

/// What an embedded thing is called, and its icon.
pub(crate) fn kind_icon(kind: ItemKind) -> &'static [&'static str] {
    match kind {
        ItemKind::Page => icon::PAGE,
        ItemKind::WorkItem => icon::WORK_ITEMS,
        ItemKind::Diagram => icon::DIAGRAM,
        ItemKind::Slides => icon::SLIDES,
        ItemKind::Deck => icon::DECK,
        ItemKind::Latex => icon::LATEX,
    }
}

#[component]
pub fn Embed(item: ItemRef) -> Element {
    let Some(links) = try_use_context::<LinkSource>() else {
        return rsx! {};
    };
    match links.embedded(item) {
        None => rsx! {
            div { class: "item-embed item-embed-waiting", "aria-busy": "true",
                Icon { paths: kind_icon(item.kind), size: 16 }
                span { "…" }
            }
        },
        Some((None, _)) => rsx! {
            div { class: "item-embed item-embed-gone", title: "This was moved, deleted, or made private",
                Icon { paths: kind_icon(item.kind), size: 16 }
                span { "This item is no longer visible" }
            }
        },
        Some((Some(target), preview)) => rsx! { Shown { links, target, preview } },
    }
}

#[component]
fn Shown(links: LinkSource, target: LinkTarget, preview: Option<Preview>) -> Element {
    let kind = target.item.kind;
    let to = links.href(&target);
    let title = target.shown_title().to_owned();
    let label = match (kind, target.number) {
        (ItemKind::WorkItem, Some(number)) => format!("#{number}"),
        _ => kind.label().to_owned(),
    };
    rsx! {
        div { class: "item-embed item-embed-{kind.slug()}",
            Link { class: "item-embed-head", to,
                Icon { paths: kind_icon(kind), size: 16 }
                span { class: "item-embed-title", "{title}" }
                span { class: "item-embed-kind", "{label}" }
            }
            Inert {
                match preview {
                    None => rsx! {},
                    Some(Preview::Page { excerpt }) => rsx! {
                        if excerpt.is_empty() {
                            p { class: "item-embed-empty", "Nothing written yet." }
                        } else {
                            p { class: "item-embed-excerpt", "{excerpt}" }
                        }
                    },
                    Some(Preview::WorkItem { state, priority, assignee }) => rsx! {
                        p { class: "item-embed-facts",
                            span { class: "item-embed-state state-{state.slug()}", "{state.label()}" }
                            span { "{priority.label()}" }
                            match assignee {
                                Some(name) => rsx! { span { "@{name}" } },
                                None => rsx! { span { "Unassigned" } },
                            }
                        }
                    },
                    Some(Preview::Diagram { doc }) => rsx! {
                        div { class: "item-embed-drawing", DiagramThumb { doc } }
                    },
                    Some(Preview::Slides { theme, first, slides }) => rsx! {
                        if let Some(slide) = first {
                            div { class: "item-embed-slide", SlideView { slide, theme } }
                        }
                        p { class: "item-embed-facts",
                            span { if slides == 1 { "1 slide" } else { "{slides} slides" } }
                        }
                    },
                    Some(Preview::Deck { description, cards }) => rsx! {
                        if !description.trim().is_empty() {
                            div { class: "item-embed-excerpt", Markdown { source: description } }
                        }
                        p { class: "item-embed-facts",
                            span { if cards == 1 { "1 card" } else { "{cards} cards" } }
                        }
                    },
                    Some(Preview::Latex { excerpt, files, compiled }) => rsx! {
                        if !excerpt.is_empty() {
                            p { class: "item-embed-excerpt", "{excerpt}" }
                        }
                        p { class: "item-embed-facts",
                            span { if files == 1 { "1 file" } else { "{files} files" } }
                            span { if compiled { "Has a PDF" } else { "Not compiled yet" } }
                        }
                    },
                }
            }
        }
    }
}

/// Its children, told they're inside an embed.
#[component]
fn Inert(children: Element) -> Element {
    use_context_provider(|| InEmbed);
    children
}
