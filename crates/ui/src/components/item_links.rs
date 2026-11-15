//! A text's links to other things on boards (`models::item`), as they show
//! to whoever's reading it. The page showing the text provides a
//! `LinkSource` (`use_link_source`): the item whose text it is, which
//! decides what its links may show. Every `Markdown` under it, and the
//! editor's rendered blocks, render links and embeds from it, and the
//! editor's `/link` and `/embed` search from it.
//!
//! Each link is looked up once (`use_links_in`), through the source's own
//! check (`api::items`): whoever can read the source sees what its links
//! show, and nothing past that. Except links to things on the same board
//! that this device holds (`held`): it only holds what you may read, so
//! they're answered from it, at once (a work item by the number its list
//! entry carries), and follow renames as they sync; the text then draws
//! with its titles from the start. Embeds come with what they show in
//! place (`Preview`), fetched when the page opens; they don't follow
//! changes to what they show until it's opened again.

use dioxus::prelude::*;
use uuid::Uuid;

use models::{
    item::{ItemKind, ItemRef, LinkTarget, Linked, Preview, embeds_in, refs_in},
    slides::SlideDoc,
    study::Card,
};

use super::markdown::ItemLinks;
use crate::device_docs::{DeviceDocs, use_device_docs};

#[derive(Clone, Copy, PartialEq)]
pub struct LinkSource {
    pub board: Uuid,
    /// The item whose text has the links.
    pub source: ItemRef,
    /// Read outside the board, on a public page: looked up and linked as
    /// anyone sees them, and nothing to write.
    pub public: bool,
    found: Signal<Vec<Linked>>,
    /// Embeds asked about, so one whose preview doesn't come isn't asked
    /// about again and again.
    asked: Signal<Vec<ItemRef>>,
}

impl LinkSource {
    /// What `Markdown` renders links with. Reading it means rendering again
    /// when more come in.
    pub fn table(&self) -> ItemLinks {
        ItemLinks(
            self.found
                .read()
                .iter()
                .map(|linked| {
                    (
                        linked.item,
                        linked.target.as_ref().map(|target| (target.shown_title().to_owned(), self.href(target))),
                    )
                })
                .collect(),
        )
    }

    /// An embed, as looked up: `None` until it is; then its target (`None`
    /// if it's not to be shown) and what it shows.
    pub fn embedded(&self, item: ItemRef) -> Option<(Option<LinkTarget>, Option<Preview>)> {
        self.found
            .read()
            .iter()
            .find(|linked| linked.item == item)
            .map(|linked| (linked.target.clone(), linked.preview.clone()))
    }

    /// Where a link to `target` goes from here: its public page for readers
    /// outside the board, or for something on another board (which the
    /// reader may not be on).
    pub fn href(&self, target: &LinkTarget) -> String {
        crate::item_path(target, self.public || target.board_id != self.board)
    }

    /// Whether links can be written from here (`/link`, `/embed`).
    pub fn can_link(&self) -> bool {
        !self.public
    }

    /// Things to link to from here, for the picker; nothing if the search
    /// fails (the picker says it found nothing).
    pub async fn find(&self, query: String) -> Vec<LinkTarget> {
        api::items::find_link_targets(self.board, self.source, query).await.unwrap_or_default()
    }

    /// A target just linked from the picker: shown straight away, without
    /// looking it up again; an embed's preview is still to come.
    pub fn picked(&self, target: &LinkTarget) {
        let mut found = self.found;
        if !found.peek().iter().any(|linked| linked.item == target.item) {
            found.write().push(Linked { item: target.item, target: Some(target.clone()), preview: None });
        }
    }
}

/// Provides the `LinkSource` for `source`'s text to everything under this
/// component. `public`: it's read on a public page.
pub fn use_link_source(board: Uuid, source: ItemRef, public: bool) -> LinkSource {
    let found = use_signal(Vec::new);
    let asked = use_signal(Vec::new);
    use_context_provider(|| LinkSource { board, source, public, found, asked })
}

/// Looks up the links and embeds in `text` that haven't been yet, as it
/// changes.
pub fn use_links_in(links: LinkSource, text: String) {
    let docs = use_device_docs();
    use_effect(use_reactive!(|text| {
        let refs = refs_in(&text);
        held(links, docs, &refs);
        let found = links.found.peek().clone();
        let asked = links.asked.peek().clone();
        let known = |item: &ItemRef| found.iter().any(|linked| linked.item == *item);
        let embeds: Vec<ItemRef> = embeds_in(&text)
            .into_iter()
            .filter(|item| {
                // Shown, with no preview yet, and not asked about already.
                let wanted = found
                    .iter()
                    .find(|linked| linked.item == *item)
                    .is_none_or(|linked| linked.target.is_some() && linked.preview.is_none());
                wanted && !asked.contains(item)
            })
            .collect();
        let mut missing: Vec<ItemRef> = refs.into_iter().filter(|item| !known(item)).collect();
        for item in &embeds {
            if !missing.contains(item) {
                missing.push(*item);
            }
        }
        if missing.is_empty() {
            return;
        }
        let mut asked = links.asked;
        asked.write().extend(embeds.iter().copied());
        spawn(async move {
            let result = if links.public {
                api::items::resolve_public_links(links.source, missing, embeds).await
            } else {
                api::items::resolve_links(links.board, links.source, missing, embeds).await
            };
            // Not found or not allowed: they stay "…" rather than claiming
            // anything's gone.
            if let Ok(looked_up) = result {
                let mut found = links.found;
                let mut found = found.write();
                for linked in looked_up {
                    match found.iter_mut().find(|known| known.item == linked.item) {
                        Some(known) => *known = linked,
                        None => found.push(linked),
                    }
                }
            }
        });
    }));
}

/// Of `refs`, those to things on the source's board that this device holds
/// (not in the trash, which the server words its own way): into `found`
/// from what's held, or brought up to date with it. Not on a public page,
/// whose links show what anyone may see, the server's say; nor a work item
/// whose number (its address) the device's list doesn't have yet. Reads
/// the device's documents, so a rename there comes through.
fn held(links: LinkSource, docs: DeviceDocs, refs: &[ItemRef]) {
    if links.public {
        return;
    }
    let targets: Vec<LinkTarget> = refs
        .iter()
        .filter_map(|item| {
            let meta = docs.meta(links.board, item.id).filter(|meta| meta.trashed_at.is_none())?;
            if item.kind == ItemKind::WorkItem && meta.number.is_none() {
                return None;
            }
            Some(LinkTarget {
                item: *item,
                board_id: links.board,
                space_id: meta.space,
                title: meta.title,
                number: meta.number,
                public: false,
                board_name: None,
            })
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    let mut found = links.found;
    let stale = {
        let found = found.peek();
        targets.iter().any(|target| {
            found.iter().find(|linked| linked.item == target.item).is_none_or(|linked| {
                linked.target.as_ref().is_none_or(|known| {
                    known.title != target.title || known.space_id != target.space_id || known.number != target.number
                })
            })
        })
    };
    if !stale {
        return;
    }
    let mut found = found.write();
    for target in targets {
        match found.iter_mut().find(|linked| linked.item == target.item) {
            // The server's answer has more (whether it's public): only the
            // title, space and number follow what's held.
            Some(Linked { target: Some(known), .. }) => {
                known.title = target.title;
                known.space_id = target.space_id;
                known.number = target.number;
            }
            Some(linked) => linked.target = Some(target),
            None => found.push(Linked { item: target.item, target: Some(target), preview: None }),
        }
    }
}

/// `use_link_source` and `use_links_in` together: for a text that's all
/// there at once.
pub fn use_links(board: Uuid, source: ItemRef, public: bool, text: String) -> LinkSource {
    let links = use_link_source(board, source, public);
    use_links_in(links, text);
    links
}

/// A deck's links: its cards'.
pub fn use_deck_links(board: Uuid, deck: Uuid, public: bool, cards: &[Card]) -> LinkSource {
    let text = cards.iter().map(|card| format!("{}\n\n{}\n\n", card.front, card.back)).collect();
    use_links(board, ItemRef::new(ItemKind::Deck, deck), public, text)
}

/// A presentation's links: its slides'.
pub fn use_slides_links(board: Uuid, presentation: Uuid, public: bool, doc: Option<&SlideDoc>) -> LinkSource {
    let text = doc.map_or_else(String::new, |doc| {
        doc.slides.iter().map(|slide| format!("{}\n\n{}\n\n{}\n\n", slide.title, slide.body, slide.aside)).collect()
    });
    use_links(board, ItemRef::new(ItemKind::Slides, presentation), public, text)
}
