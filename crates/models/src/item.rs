//! Links between things on boards: a page linking to a diagram, a work
//! item to a page. Everything that can be linked to has one address, an
//! `ItemRef` (its kind and id), written in Markdown as a link to
//! `item:<kind>/<id>`:
//!
//! - `[](item:page/<id>)` shows the page's title, as it is now;
//! - `[some words](item:page/<id>)` shows those words;
//! - `![](item:diagram/<id>)` on a line of its own *embeds* it: shows the
//!   thing itself in place (`Preview`), as well as it fits. Anywhere else
//!   it's a link.
//!
//! Ids, not titles, so renaming never breaks a link. The editor's `/link`
//! and `/embed` write them; nobody types one.
//!
//! Who may link to what follows who can see it (`Audience`): a link's
//! target must be at least as visible as the page it's on
//! (`Audience::can_reference`), so a link never shows anyone something
//! they couldn't already open. That's checked every time a link is shown,
//! not just when it's written, since spaces can be made private later; a
//! link that fails it shows as "no longer visible", without the target's
//! title.

use pulldown_cmark::{Event, Parser, Tag};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    diagram::DiagramDoc,
    slides::{Slide, SlideDoc, SlideTheme},
    slug::slug_enum,
    space::SpaceKind,
    study::Card,
    wiki,
    work_item::{Priority, WorkItemState},
};

slug_enum! {
    /// What a link points at.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum ItemKind {
        /// A page of a pages space, a wiki or a study space's notes.
        Page = "page" { label: "Page" },
        WorkItem = "work-item" { label: "Work item" },
        Diagram = "diagram" { label: "Diagram" },
        /// A presentation in a slides space.
        Slides = "slides" { label: "Slides" },
        /// A study space's flash card deck.
        Deck = "deck" { label: "Deck" },
        /// A LaTeX space's document.
        Latex = "latex" { label: "LaTeX document" },
    }
}

/// Something on a board that can be linked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ItemRef {
    pub kind: ItemKind,
    pub id: Uuid,
}

impl ItemRef {
    /// What a link's address starts with.
    pub const SCHEME: &str = "item:";

    pub fn new(kind: ItemKind, id: Uuid) -> ItemRef {
        ItemRef { kind, id }
    }

    /// `item:<kind>/<id>`, as a link's address.
    pub fn href(&self) -> String {
        format!("{}{}/{}", Self::SCHEME, self.kind.slug(), self.id)
    }

    /// A link's address, if it's one of these, exactly as `href` writes
    /// it: lowercase kind and hyphenated lowercase id, nothing after (the
    /// database's `item_links` trigger reads the same form).
    pub fn parse(href: &str) -> Option<ItemRef> {
        let (kind, id) = href.strip_prefix(Self::SCHEME)?.split_once('/')?;
        let parsed = Uuid::parse_str(id).ok().filter(|parsed| parsed.hyphenated().to_string() == id)?;
        Some(ItemRef { kind: ItemKind::from_slug(kind)?, id: parsed })
    }

    /// A link to it in Markdown, showing its title.
    pub fn markdown(&self) -> String {
        format!("[]({})", self.href())
    }

    /// It embedded, in Markdown: on a line of its own, it shows in place.
    pub fn embed_markdown(&self) -> String {
        format!("![]({})", self.href())
    }
}

/// The items `markdown` links to or embeds, each once, in the order they
/// first come. Links inside code are text, as they render.
pub fn refs_in(markdown: &str) -> Vec<ItemRef> {
    linked_in(markdown, false)
}

/// The items `markdown` embeds (`![…](item:…)`), each once: those that may
/// show in place, so want a `Preview`.
pub fn embeds_in(markdown: &str) -> Vec<ItemRef> {
    linked_in(markdown, true)
}

fn linked_in(markdown: &str, embeds_only: bool) -> Vec<ItemRef> {
    let mut found: Vec<ItemRef> = Vec::new();
    for event in Parser::new_ext(markdown, wiki::MARKDOWN) {
        let dest_url = match event {
            Event::Start(Tag::Link { dest_url, .. }) if !embeds_only => dest_url,
            Event::Start(Tag::Image { dest_url, .. }) => dest_url,
            _ => continue,
        };
        if let Some(item) = ItemRef::parse(&dest_url)
            && !found.contains(&item)
        {
            found.push(item);
        }
    }
    found
}

/// Who can see something, which comes from its space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Audience {
    /// Anyone, signed in or not: a public space.
    Public,
    /// The members of this board: a shared space.
    Board(Uuid),
    /// Some members of this board: a members-only space. `members` is
    /// sorted, without repeats (`Audience::members`).
    Members { board: Uuid, members: Vec<Uuid> },
    /// One member of this board: their private space.
    Private { board: Uuid, owner: Uuid },
}

impl Audience {
    /// A space's audience, from its row: `is_public`, `private_to`, and for
    /// a members-only space its members.
    pub fn of_space(board: Uuid, is_public: bool, private_to: Option<Uuid>, members: Option<Vec<Uuid>>) -> Audience {
        match (is_public, private_to, members) {
            (true, _, _) => Audience::Public,
            (false, Some(owner), _) => Audience::Private { board, owner },
            (false, None, Some(members)) => Audience::members(board, members),
            (false, None, None) => Audience::Board(board),
        }
    }

    /// Some members of `board`, in any order.
    pub fn members(board: Uuid, mut members: Vec<Uuid>) -> Audience {
        members.sort_unstable();
        members.dedup();
        Audience::Members { board, members }
    }

    /// Whether something seen by `self` may link to or embed something seen
    /// by `target`: only if everyone who can see it can see the target too,
    /// so the link gives nobody a look at anything new. Private links to
    /// its owner's private spaces, members-only spaces with them on the
    /// list, its board's and anything public; members-only to spaces whose
    /// lists include all its members (or the private space of its only
    /// member), its board's and anything public; a board's spaces to that
    /// board's and anything public; public only to public.
    pub fn can_reference(&self, target: &Audience) -> bool {
        match (self, target) {
            (_, Audience::Public) => true,
            (Audience::Board(from), Audience::Board(to)) => from == to,
            (Audience::Private { board, .. } | Audience::Members { board, .. }, Audience::Board(to)) => board == to,
            (Audience::Private { board, owner }, Audience::Private { board: to, owner: theirs }) => {
                board == to && owner == theirs
            }
            (Audience::Private { board, owner }, Audience::Members { board: to, members }) => {
                board == to && members.binary_search(owner).is_ok()
            }
            (Audience::Members { board, members: ours }, Audience::Members { board: to, members: theirs }) => {
                board == to && ours.iter().all(|member| theirs.binary_search(member).is_ok())
            }
            (Audience::Members { board, members }, Audience::Private { board: to, owner }) => {
                board == to && members.as_slice() == [*owner]
            }
            (Audience::Public, _) | (Audience::Board(_), Audience::Private { .. } | Audience::Members { .. }) => false,
        }
    }

    /// Whether changing who can see a target from `was` to `now` hides it
    /// from a link in `self`: allowed before, not after.
    pub fn loses(&self, was: &Audience, now: &Audience) -> bool {
        self.can_reference(was) && !self.can_reference(now)
    }

    /// The audience of a page in a space seen by `self`, given the limits
    /// on it and the pages above it (`page::PageLimit`), as the database
    /// sums them up: whether there are any (`limited`), the one person
    /// they limit it to (`owner`: the nil id if two limit it to different
    /// people) and who's on every list (`members`). Never wider than
    /// `self`; nobody at all is chosen members with none chosen. `of_page`
    /// first takes a public space's page down to its board.
    fn narrowed(self, limited: bool, owner: Option<Uuid>, members: Option<Vec<Uuid>>) -> Audience {
        if !limited {
            return self;
        }
        let board = match &self {
            Audience::Public => None,
            Audience::Board(board) | Audience::Members { board, .. } | Audience::Private { board, .. } => Some(*board),
        };
        let Some(board) = board else {
            return self;
        };
        let nobody = || Audience::Members { board, members: Vec::new() };
        let mut audience = self;
        if let Some(owner) = owner {
            audience = match audience {
                _ if owner.is_nil() => nobody(),
                Audience::Public | Audience::Board(_) => Audience::Private { board, owner },
                Audience::Members { members, .. } if members.binary_search(&owner).is_ok() => {
                    Audience::Private { board, owner }
                }
                Audience::Private { owner: theirs, .. } if theirs == owner => Audience::Private { board, owner },
                Audience::Members { .. } | Audience::Private { .. } => nobody(),
            };
        }
        if let Some(listed) = members {
            audience = match audience {
                Audience::Public | Audience::Board(_) => Audience::members(board, listed),
                Audience::Members { members, .. } => {
                    Audience::members(board, members.into_iter().filter(|member| listed.contains(member)).collect())
                }
                Audience::Private { owner, .. } if listed.contains(&owner) => Audience::Private { board, owner },
                Audience::Private { .. } => nobody(),
            };
        }
        audience
    }

    /// `narrowed`, for a page of a space on `board` seen by `self`: a public
    /// space's page with any limit is its board's members' at most.
    pub fn of_page(self, board: Uuid, limited: bool, owner: Option<Uuid>, members: Option<Vec<Uuid>>) -> Audience {
        let start = if limited && self == Audience::Public { Audience::Board(board) } else { self };
        start.narrowed(limited, owner, members)
    }
}

/// An item a link may go to, with what it takes to show the link: its
/// title, and where it is (the UI makes the address).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinkTarget {
    pub item: ItemRef,
    pub board_id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    /// A work item's number, which its address uses.
    pub number: Option<i32>,
    /// In a public space, so it has a public address too (`/w/…`,
    /// `/diagrams/…`, …).
    pub public: bool,
    /// The board it's on, when that's not the board of the text linking to
    /// it (a public diagram from another board, say): for the picker to say
    /// where it's from.
    #[serde(default)]
    pub board_name: Option<String>,
}

impl LinkTarget {
    /// Its title as a link shows it: "Untitled" for a page without one.
    pub fn shown_title(&self) -> &str {
        if self.title.trim().is_empty() { "Untitled" } else { &self.title }
    }
}

/// One of a text's links, looked up for whoever's reading it: `None` if
/// it isn't there to show them (gone, in the trash, or no longer visible
/// to everyone who can read the text). An embedded one comes with what to
/// show in place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Linked {
    pub item: ItemRef,
    pub target: Option<LinkTarget>,
    #[serde(default)]
    pub preview: Option<Preview>,
}

/// What an embedded item shows in place: enough to see what it is, not all
/// of it. Opening it shows the rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Preview {
    /// Its opening words (`wiki::excerpt`, at most `EXCERPT_CHARS`).
    Page { excerpt: String },
    WorkItem { state: WorkItemState, priority: Priority, assignee: Option<String> },
    /// The whole drawing.
    Diagram { doc: DiagramDoc },
    /// Its first slide, and how many there are.
    Slides { theme: SlideTheme, first: Option<Slide>, slides: usize },
    Deck { description: String, cards: i64 },
    /// Its abstract (or opening words), its files, and whether it's been
    /// compiled.
    Latex { excerpt: String, files: i64, compiled: bool },
}

/// How much of a page an embed shows.
pub const EXCERPT_CHARS: usize = 320;

/// The most embeds one text shows in place; past that, they're links.
pub const MAX_EMBEDS: usize = 30;

/// What changing who can see a space would hide: links and embeds from
/// texts elsewhere that may show what's in it now but couldn't after
/// (`Audience::loses`), counted by text. Counts only, since some are in
/// places the person changing it can't see.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenLinks {
    /// Texts on this board.
    pub here: i64,
    /// Texts on other boards (public pages embedding a public diagram,
    /// say).
    pub elsewhere: i64,
}

impl HiddenLinks {
    pub fn any(&self) -> bool {
        self.here + self.elsewhere > 0
    }
}

/// Where a public item is, for its public page: its space and board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PublicPlace {
    pub board_id: Uuid,
    pub board_name: String,
    pub space_id: Uuid,
    pub space_kind: SpaceKind,
    pub space_title: String,
    pub space_emoji: Option<String>,
}

/// A diagram, presentation or deck in a public space, as anyone reads it.
/// Without who made it or changed it, as for public wikis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PublicItem<T> {
    pub id: Uuid,
    pub place: PublicPlace,
    pub title: String,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub content: T,
}

pub type PublicDiagram = PublicItem<DiagramDoc>;
pub type PublicPresentation = PublicItem<SlideDoc>;

/// A public deck's description and cards, without anyone's progress.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeckContent {
    pub description: String,
    pub cards: Vec<Card>,
}

pub type PublicDeck = PublicItem<DeckContent>;

/// The most links one look-up takes; a text with more shows the rest as
/// not found.
pub const MAX_REFS: usize = 200;

/// What a search for something to link to finds at most.
pub const MAX_FOUND: usize = 12;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    #[test]
    fn kinds_round_trip_and_are_the_wire_names() {
        round_trips::<ItemKind>();
        serde_is_slug::<ItemKind>();
    }

    #[test]
    fn addresses_read_back_and_nothing_else_does() {
        let page = ItemRef::new(ItemKind::Page, id(7));
        assert_eq!(ItemRef::parse(&page.href()), Some(page));
        let item = ItemRef::new(ItemKind::WorkItem, id(9));
        assert_eq!(item.href(), format!("item:work-item/{}", id(9)));
        assert_eq!(ItemRef::parse(&item.href()), Some(item));
        for bad in [
            "item:page".to_owned(),
            format!("item:pages/{}", id(7)),
            format!("item:Page/{}", id(7)),
            format!("item:page/{}/x", id(7)),
            format!("item:page/{}", id(7).simple()),
            format!("item:page/{}", Uuid::from_u128(0xABCD).hyphenated().to_string().to_uppercase()),
            format!("https://x/item:page/{}", id(7)),
        ] {
            assert_eq!(ItemRef::parse(&bad), None, "{bad}");
        }
    }

    #[test]
    fn links_are_found_once_each_outside_code() {
        let (a, b) = (ItemRef::new(ItemKind::Page, id(1)), ItemRef::new(ItemKind::Diagram, id(2)));
        let text = format!(
            "See {} and [the map]({}), then {} again.\n\n`{}`\n\n```\n{}\n```\n\n[web](https://example.com)",
            a.markdown(),
            b.href(),
            a.markdown(),
            a.markdown(),
            ItemRef::new(ItemKind::Deck, id(3)).markdown(),
        );
        assert_eq!(refs_in(&text), [a, b]);
        assert!(embeds_in(&text).is_empty());
    }

    #[test]
    fn embeds_are_the_pictures() {
        let (a, b) = (ItemRef::new(ItemKind::Diagram, id(1)), ItemRef::new(ItemKind::Page, id(2)));
        let text = format!("{}\n\nSee {} and {}.\n\n`{}`", a.embed_markdown(), b.markdown(), a.embed_markdown(), b.embed_markdown());
        assert_eq!(a.embed_markdown(), format!("![](item:diagram/{})", id(1)));
        assert_eq!(embeds_in(&text), [a]);
        assert_eq!(refs_in(&text), [a, b]);
    }

    #[test]
    fn a_change_hides_only_what_was_allowed_before() {
        let (board, fred, ray) = (id(1), id(10), id(11));
        let (public, shared, freds) =
            (Audience::Public, Audience::Board(board), Audience::Private { board, owner: fred });
        let both = Audience::members(board, vec![ray, fred]);
        // Unpublishing hides it from public texts, not the board's.
        assert!(public.loses(&public, &shared));
        assert!(!shared.loses(&public, &shared));
        // Making it private hides it from everyone else's texts.
        assert!(shared.loses(&shared, &freds));
        assert!(!freds.loses(&shared, &freds));
        // Already hidden doesn't count again.
        assert!(!public.loses(&shared, &freds));
        // Choosing members hides it from the board's texts, not from theirs.
        assert!(shared.loses(&shared, &both));
        assert!(!freds.loses(&shared, &both));
        assert!(!both.loses(&shared, &both));
        // Taking someone off the list hides it from texts they all see.
        assert!(both.loses(&both, &Audience::members(board, vec![fred])));
    }

    #[test]
    fn targets_must_be_at_least_as_visible_as_the_source() {
        let (one, two) = (id(1), id(2));
        let (fred, ray, maya) = (id(10), id(11), id(12));
        let public = Audience::Public;
        let board = Audience::Board(one);
        let other_board = Audience::Board(two);
        let freds = Audience::Private { board: one, owner: fred };
        let rays = Audience::Private { board: one, owner: ray };
        let freds_elsewhere = Audience::Private { board: two, owner: fred };
        let fred_ray = Audience::members(one, vec![ray, fred]);
        let all_three = Audience::members(one, vec![maya, fred, ray]);
        let just_fred = Audience::members(one, vec![fred]);
        let fred_ray_elsewhere = Audience::members(two, vec![fred, ray]);

        // Allowed: the same tier, or a more visible one.
        for (from, to) in [
            (&freds, &freds),
            (&freds, &board),
            (&freds, &public),
            (&board, &board),
            (&board, &public),
            (&public, &public),
            (&freds, &fred_ray),
            (&fred_ray, &fred_ray),
            (&fred_ray, &all_three),
            (&fred_ray, &board),
            (&fred_ray, &public),
            (&just_fred, &freds),
        ] {
            assert!(from.can_reference(to), "{from:?} -> {to:?}");
        }
        // Blocked: anything that would show someone what they can't see.
        for (from, to) in [
            (&public, &board),
            (&public, &freds),
            (&board, &freds),
            (&board, &other_board),
            (&freds, &rays),
            (&freds, &other_board),
            (&freds, &freds_elsewhere),
            (&rays, &just_fred),
            (&all_three, &fred_ray),
            (&fred_ray, &freds),
            (&fred_ray, &fred_ray_elsewhere),
            (&fred_ray, &other_board),
            (&board, &fred_ray),
            (&public, &fred_ray),
        ] {
            assert!(!from.can_reference(to), "{from:?} -> {to:?}");
        }
    }

    #[test]
    fn a_spaces_row_says_its_audience() {
        let (board, fred, ray) = (id(1), id(10), id(11));
        assert_eq!(Audience::of_space(board, true, None, None), Audience::Public);
        assert_eq!(Audience::of_space(board, false, None, None), Audience::Board(board));
        assert_eq!(Audience::of_space(board, false, Some(fred), None), Audience::Private { board, owner: fred });
        assert_eq!(
            Audience::of_space(board, false, None, Some(vec![ray, fred, ray])),
            Audience::Members { board, members: vec![fred, ray] },
        );
    }

    #[test]
    fn page_limits_narrow_who_sees_a_page() {
        let board = Uuid::from_u128(1);
        let (ada, bo, cy) = (Uuid::from_u128(10), Uuid::from_u128(11), Uuid::from_u128(12));
        // No limits: the space's.
        assert_eq!(Audience::Public.of_page(board, false, None, None), Audience::Public);
        // Any limit takes a public wiki's page off the public site.
        assert_eq!(Audience::Public.of_page(board, true, None, None), Audience::Board(board));
        assert_eq!(Audience::Board(board).of_page(board, true, Some(ada), None), Audience::Private { board, owner: ada });
        assert_eq!(
            Audience::Board(board).of_page(board, true, None, Some(vec![bo, ada])),
            Audience::members(board, vec![ada, bo])
        );
        // Within chosen members: those on both lists.
        let space = Audience::members(board, vec![ada, bo]);
        assert_eq!(space.clone().of_page(board, true, None, Some(vec![bo, cy])), Audience::members(board, vec![bo]));
        // Limited to someone the space hides it from: nobody.
        let nobody = Audience::members(board, Vec::new());
        assert_eq!(space.clone().of_page(board, true, Some(cy), None), nobody);
        assert_eq!(space.of_page(board, true, Some(Uuid::nil()), None), nobody);
        let mine = Audience::Private { board, owner: ada };
        assert_eq!(mine.clone().of_page(board, true, Some(ada), Some(vec![ada, bo])), mine);
        assert_eq!(mine.of_page(board, true, None, Some(vec![bo])), nobody);
        // Nobody may be linked to from anything that somebody sees.
        assert!(!Audience::Board(board).can_reference(&nobody));
    }
}
