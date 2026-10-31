//! A text's links to other things on boards (`models::item`), as they show
//! to whoever's reading it. The page showing the text provides a
//! `LinkSource` (`use_link_source`): the item whose text it is, which
//! decides what its links may show. Every `Markdown` under it, and the
//! editor's rendered blocks, render links from it, and the editor's
//! `/link` searches from it.
//!
//! Each link is looked up once (`use_links_in`), through the source's own
//! check (`api::items`): whoever can read the source sees what its links
//! show, and nothing past that.

use dioxus::prelude::*;
use uuid::Uuid;

use models::item::{ItemRef, LinkTarget, Linked, refs_in};

use super::markdown::ItemLinks;

#[derive(Clone, Copy, PartialEq)]
pub struct LinkSource {
    pub board: Uuid,
    /// The item whose text has the links.
    pub source: ItemRef,
    /// Read outside the board, on a public wiki (its space): looked up and
    /// linked as anyone sees them, and nothing to write.
    pub public: Option<Uuid>,
    found: Signal<Vec<Linked>>,
}

impl LinkSource {
    /// What `Markdown` renders links with. Reading it means rendering again
    /// when more come in.
    pub fn table(&self) -> ItemLinks {
        let public = self.public.is_some();
        ItemLinks(
            self.found
                .read()
                .iter()
                .map(|linked| {
                    let shown = linked.target.as_ref().map(|target| (target.shown_title().to_owned(), href(target, public)));
                    (linked.item, shown)
                })
                .collect(),
        )
    }

    /// Whether links can be written from here (`/link`).
    pub fn can_link(&self) -> bool {
        self.public.is_none()
    }

    /// Things to link to from here, for the `/link` picker; nothing if the
    /// search fails (the picker says it found nothing).
    pub async fn find(&self, query: String) -> Vec<LinkTarget> {
        api::items::find_link_targets(self.board, self.source, query).await.unwrap_or_default()
    }

    /// A target just linked from the picker: shown straight away, without
    /// looking it up again.
    pub fn picked(&self, target: &LinkTarget) {
        let mut found = self.found;
        if !found.peek().iter().any(|linked| linked.item == target.item) {
            found.write().push(Linked { item: target.item, target: Some(target.clone()) });
        }
    }
}

/// Where a link to `target` goes, for readers on the board or (`public`)
/// outside it.
fn href(target: &LinkTarget, public: bool) -> String {
    crate::item_path(target, public)
}

/// Provides the `LinkSource` for `source`'s text to everything under this
/// component. `public` is the public wiki it's read on, if it is.
pub fn use_link_source(board: Uuid, source: ItemRef, public: Option<Uuid>) -> LinkSource {
    let found = use_signal(Vec::new);
    use_context_provider(|| LinkSource { board, source, public, found })
}

/// Looks up the links in `text` that haven't been yet, as it changes.
pub fn use_links_in(links: LinkSource, text: String) {
    use_effect(use_reactive!(|text| {
        let missing: Vec<ItemRef> =
            refs_in(&text).into_iter().filter(|item| !links.found.peek().iter().any(|linked| linked.item == *item)).collect();
        if missing.is_empty() {
            return;
        }
        spawn(async move {
            let result = match links.public {
                Some(space) => api::items::resolve_public_links(space, links.source.id, missing).await,
                None => api::items::resolve_links(links.board, links.source, missing).await,
            };
            // Not found or not allowed: they stay "…" rather than claiming
            // anything's gone.
            if let Ok(looked_up) = result {
                let mut found = links.found;
                let mut found = found.write();
                for linked in looked_up {
                    if !found.iter().any(|known| known.item == linked.item) {
                        found.push(linked);
                    }
                }
            }
        });
    }));
}
