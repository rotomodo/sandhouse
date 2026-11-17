//! What makes a wiki more than its pages: `[[Page title]]` links between
//! them (and so which pages link to which), headings to jump to, and an
//! order to read them in. Plain functions over Markdown, shared by the
//! server (backlinks) and the browser (rendering).

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::page::PageSummary;

/// The Markdown everything on a board is written in: CommonMark plus
/// tables, strikethrough, task lists and equations (`$…$`, `$$…$$`).
pub const MARKDOWN: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_MATH);

/// The one piece of raw HTML that Markdown means: `<br>` (`<br/>`,
/// `<br />`, in any case), a line break, which is how a table's cell holds
/// one. Everything else people type as HTML shows as text, on screen
/// (`markdown`) and in PDFs (`ant-pdf`).
pub fn is_line_break(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "<br>" | "<br/>" | "<br />")
}

/// A wiki page as it's read: the page, the pages in its wiki (for the
/// contents down the side and resolving links), and the pages that link to
/// it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WikiPageView {
    pub page: super::page::Page,
    pub pages: Vec<PageSummary>,
    pub linked_from: Vec<PageSummary>,
}

/// A public wiki (or diagram, slides or study space) and the page open in
/// it, in one answer: the page asked for, or a wiki's home page when none
/// was. Its pages come once, in `wiki` (`view` puts them back together).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PublicWikiView {
    pub wiki: super::space::PublicWiki,
    pub page: Option<PublicWikiPage>,
}

/// The page open in a `PublicWikiView`, without who wrote it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PublicWikiPage {
    pub page: super::page::Page,
    pub linked_from: Vec<PageSummary>,
}

impl PublicWikiView {
    /// The open page as the reader takes it (`WikiPageView`).
    pub fn view(&self) -> Option<WikiPageView> {
        self.page.as_ref().map(|open| WikiPageView {
            page: open.page.clone(),
            pages: self.wiki.pages.clone(),
            linked_from: open.linked_from.clone(),
        })
    }
}

/// A piece of text with its `[[links]]` picked out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    /// `[[target]]` or `[[target|label]]`; `label` is the target when
    /// there's none.
    Link {
        target: &'a str,
        label: &'a str,
    },
}

/// Splits `text` around its `[[links]]`. Empty or unclosed brackets stay
/// text.
pub fn split_links(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("]]") else {
            break;
        };
        let inner = &after[..close];
        let (target, label) = match inner.split_once('|') {
            Some((target, label)) => (target.trim(), label.trim()),
            None => (inner.trim(), inner.trim()),
        };
        if target.is_empty() || inner.contains('\n') || inner.contains("[[") {
            // Not a link: keep the brackets and look past them.
            pieces.push(Piece::Text(&rest[..open + 2]));
            rest = after;
            continue;
        }
        if open > 0 {
            pieces.push(Piece::Text(&rest[..open]));
        }
        pieces.push(Piece::Link { target, label: if label.is_empty() { target } else { label } });
        rest = &after[close + 2..];
    }
    if !rest.is_empty() {
        pieces.push(Piece::Text(rest));
    }
    pieces
}

/// How titles are matched by links: case and surrounding space don't
/// count.
pub fn title_key(title: &str) -> String {
    title.trim().to_lowercase()
}

/// The titles a page links to, as `title_key`s, outside code. In the order
/// they appear, each once.
pub fn link_targets(source: &str) -> Vec<String> {
    let mut targets: Vec<String> = Vec::new();
    for text in texts(source) {
        for piece in split_links(&text) {
            if let Piece::Link { target, .. } = piece {
                let key = title_key(target);
                if !targets.contains(&key) {
                    targets.push(key);
                }
            }
        }
    }
    targets
}

/// The runs of plain text in `source`, with neighboring text events joined
/// (the parser splits text at brackets), so `[[links]]` arrive whole.
/// Code blocks' text is left out, as rendering leaves it be.
fn texts(source: &str) -> Vec<String> {
    let mut runs = Vec::new();
    let mut run = String::new();
    let mut in_code = false;
    for event in Parser::new_ext(source, MARKDOWN) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Text(text) if !in_code => {
                run.push_str(&text);
                continue;
            }
            _ => {}
        }
        if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

/// A heading, for the "On this page" list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// 1 to 6.
    pub level: u8,
    pub text: String,
    /// Its id on the page, unique there.
    pub anchor: String,
}

/// The page's headings in order, with the ids rendering gives them.
pub fn headings(source: &str) -> Vec<Heading> {
    let mut found = Vec::new();
    let mut current: Option<(u8, String)> = None;
    for event in Parser::new_ext(source, MARKDOWN) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => current = Some((level_number(level), String::new())),
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, text)) = current.take() {
                    found.push((level, link_labels(&text).trim().to_owned()));
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, heading)) = current.as_mut() {
                    heading.push_str(&text);
                }
            }
            _ => {}
        }
    }
    let mut used: Vec<String> = Vec::new();
    found
        .into_iter()
        .map(|(level, text)| {
            let base = slug(&text);
            let mut anchor = base.clone();
            let mut n = 2;
            while used.contains(&anchor) {
                anchor = format!("{base}-{n}");
                n += 1;
            }
            used.push(anchor.clone());
            Heading { level, text, anchor }
        })
        .collect()
}

/// `text` as it reads once its `[[links]]` are shown: their labels.
fn link_labels(text: &str) -> String {
    split_links(text)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Link { label, .. } => label,
        })
        .collect()
}

fn level_number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// A heading's text as an id: lowercase letters and digits, dashes between
/// words. Prefixed, so it can't clash with the app's own ids.
pub fn slug(text: &str) -> String {
    let mut out = String::from("h-");
    let mut dash = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if dash && out.len() > 2 {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    if out.len() == 2 {
        out.push_str("section");
    }
    out
}

/// The wiki's pages in reading order: depth first, each page's children in
/// their order. Pages whose parent isn't there count as top level; pages
/// caught in a cycle are left out.
pub fn reading_order(pages: &[PageSummary]) -> Vec<&PageSummary> {
    let is_top = |page: &PageSummary| page.parent_id.is_none_or(|parent| !pages.iter().any(|p| p.id == parent));
    let mut out = Vec::with_capacity(pages.len());
    let mut stack: Vec<&PageSummary> = pages.iter().filter(|page| is_top(page)).rev().collect();
    while let Some(page) = stack.pop() {
        if out.len() == pages.len() {
            break;
        }
        out.push(page);
        stack.extend(pages.iter().filter(|child| child.parent_id == Some(page.id)).rev());
    }
    out
}

/// Where the wiki opens: its home page (`Space::home_page`) if that's
/// among `pages`, or else its first page in reading order. `None` for a
/// wiki with no pages.
pub fn home(pages: &[PageSummary], home: Option<Uuid>) -> Option<&PageSummary> {
    home.and_then(|home| pages.iter().find(|page| page.id == home)).or_else(|| reading_order(pages).into_iter().next())
}

/// The wiki's pages in reading order, each with how deep it is (0 for top
/// level), for the contents down the side.
pub fn outline(pages: &[PageSummary]) -> Vec<(&PageSummary, usize)> {
    let mut depths: Vec<(Uuid, usize)> = Vec::with_capacity(pages.len());
    reading_order(pages)
        .into_iter()
        .map(|page| {
            // Parents come before their children in reading order.
            let depth = page
                .parent_id
                .and_then(|parent| depths.iter().find(|(id, _)| *id == parent))
                .map_or(0, |(_, depth)| depth + 1);
            depths.push((page.id, depth));
            (page, depth)
        })
        .collect()
}

/// A row of the wiki's contents down the side (`contents`).
#[derive(Clone, Debug, PartialEq)]
pub struct ContentsRow<'a> {
    pub page: &'a PageSummary,
    /// 0 for top level.
    pub depth: usize,
    /// Whether it has pages under it.
    pub parent: bool,
    /// Whether those show.
    pub open: bool,
}

/// `id` and the pages it's under, from it up: the way to it from the top.
pub fn path_to(pages: &[PageSummary], id: Uuid) -> Vec<Uuid> {
    let mut path = vec![id];
    // Bounded, in case of a cycle (the schema doesn't rule one out).
    while path.len() <= pages.len() {
        let at = path[path.len() - 1];
        match pages.iter().find(|page| page.id == at).and_then(|page| page.parent_id) {
            Some(parent) if !path.contains(&parent) => path.push(parent),
            _ => break,
        }
    }
    path
}

/// The wiki's contents down the side: `outline`, with the pages under a
/// closed one left out. A page is open if `opened` says so, or else if it's
/// `current` or holds it, so a big wiki shows the way to the page being
/// read and keeps its other chapters folded.
pub fn contents<'a>(
    pages: &'a [PageSummary],
    current: Uuid,
    opened: &std::collections::HashMap<Uuid, bool>,
) -> Vec<ContentsRow<'a>> {
    let path = path_to(pages, current);
    let mut rows = Vec::new();
    // Rows deeper than this are under a closed page.
    let mut closed_at: Option<usize> = None;
    for (page, depth) in outline(pages) {
        if closed_at.is_some_and(|closed| depth > closed) {
            continue;
        }
        let parent = pages.iter().any(|child| child.parent_id == Some(page.id) && child.id != page.id);
        let open = parent && opened.get(&page.id).copied().unwrap_or_else(|| path.contains(&page.id));
        closed_at = (parent && !open).then_some(depth);
        rows.push(ContentsRow { page, depth, parent, open });
    }
    rows
}

/// Puts `picked` (some of `pages`) in reading order; any not among
/// `pages` go last.
pub fn sort_by_reading(pages: &[PageSummary], picked: &mut [PageSummary]) {
    let order: Vec<Uuid> = reading_order(pages).iter().map(|page| page.id).collect();
    picked.sort_by_key(|page| order.iter().position(|id| *id == page.id).unwrap_or(usize::MAX));
}

/// Where each title's links go, for rendering (the `markdown` crate):
/// `(title_key, href)`, the first page in reading order winning a shared
/// title, as `resolve` has it. Untitled pages can't be linked to.
pub fn link_table(pages: &[PageSummary], href: impl Fn(&PageSummary) -> String) -> Vec<(String, String)> {
    let mut table: Vec<(String, String)> = Vec::new();
    for page in reading_order(pages) {
        let key = title_key(&page.title);
        if !key.is_empty() && !table.iter().any(|(seen, _)| *seen == key) {
            table.push((key, href(page)));
        }
    }
    table
}

/// The start of what the page says, as plain text on one line, for a
/// search result's or a link preview's description: at most `max`
/// characters, ending in "…" when cut. A picture is its name
/// (`files::picture_alt`), never where it's kept.
pub fn excerpt(source: &str, max: usize) -> String {
    let flat = plain_text(source, Some(max * 4 + 64));
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    // At a word's end, when there's one not too far back.
    let cut = match cut.rfind(' ') {
        Some(at) if at > cut.len() / 2 => &cut[..at],
        _ => cut.as_str(),
    };
    format!("{}…", cut.trim_end_matches([' ', ',', ';', ':', '.']))
}

/// What a page says as plain text on one line: Markdown dropped, links as
/// their labels, pictures as their names. Stops reading once it has about
/// `budget` bytes, if given.
fn plain_text(source: &str, budget: Option<usize>) -> String {
    let mut text = String::new();
    // Inside a picture: its alt text so far.
    let mut alt: Option<String> = None;
    for event in Parser::new_ext(source, MARKDOWN) {
        let piece = match event {
            Event::Start(Tag::Image { .. }) => {
                alt = Some(String::new());
                continue;
            }
            Event::End(TagEnd::Image) => {
                let name = crate::files::picture_alt(&alt.take().unwrap_or_default());
                format!(" {name} ").into()
            }
            Event::Text(piece) | Event::Code(piece) if alt.is_some() => {
                if let Some(alt) = alt.as_mut() {
                    alt.push_str(&piece);
                }
                continue;
            }
            Event::Text(piece) | Event::Code(piece) => piece,
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::TableCell
                | TagEnd::CodeBlock
                | TagEnd::BlockQuote(_),
            ) => " ".into(),
            _ => continue,
        };
        text.push_str(&piece);
        if budget.is_some_and(|budget| text.len() > budget) {
            break;
        }
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    link_labels(&words.join(" "))
}

/// The most a wiki search looks for, in characters.
pub const MAX_SEARCH: usize = 100;

/// What a wiki search looks for, from what was typed: trimmed and cut to
/// `MAX_SEARCH`. `None` for under two characters, which would match
/// nearly everything.
pub fn search_text(typed: &str) -> Option<String> {
    let text: String = typed.trim().chars().take(MAX_SEARCH).collect();
    let text = text.trim_end().to_owned();
    (text.chars().count() >= 2).then_some(text)
}

/// A wiki page that matched a search (`search_text`), with a bit of what
/// it says around the match.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WikiHit {
    pub id: Uuid,
    pub title: String,
    pub emoji: Option<String>,
    pub snippet: String,
}

impl WikiHit {
    pub fn display_title(&self) -> &str {
        super::page::display_title(&self.title)
    }
}

/// About `max` characters of what `source` says as plain text, around the
/// first place it says `text` (ignoring case), with "…" where it's cut. The
/// start of the page if it doesn't say it (the match was the title, or
/// Markdown that doesn't show).
pub fn snippet(source: &str, text: &str, max: usize) -> String {
    let flat: Vec<char> = plain_text(source, None).chars().collect();
    // One lowercase char per char, so positions line up with `flat`.
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let folded: Vec<char> = flat.iter().copied().map(fold).collect();
    let needle: Vec<char> = text.chars().map(fold).collect();
    let at = (!needle.is_empty()).then(|| folded.windows(needle.len()).position(|w| w == needle.as_slice())).flatten();
    let Some(at) = at else {
        return excerpt(source, max);
    };
    if flat.len() <= max {
        return flat.into_iter().collect();
    }
    // A third of the room before the match, starting at a word.
    let mut start = at.saturating_sub(max / 3);
    if start > 0
        && let Some(space) = flat[start..at].iter().position(|c| *c == ' ')
    {
        start += space + 1;
    }
    // Ending at a word, after the match.
    let mut end = (start + max).min(flat.len());
    if end < flat.len()
        && end > at + needle.len()
        && let Some(space) = flat[at + needle.len()..end].iter().rposition(|c| *c == ' ')
    {
        end = at + needle.len() + space;
    }
    let middle: String = flat[start..end].iter().collect();
    let middle = middle.trim();
    format!("{}{middle}{}", if start > 0 { "…" } else { "" }, if end < flat.len() { "…" } else { "" })
}

/// The pages before and after `id` in reading order.
pub fn neighbors(pages: &[PageSummary], id: Uuid) -> (Option<&PageSummary>, Option<&PageSummary>) {
    let order = reading_order(pages);
    let Some(at) = order.iter().position(|page| page.id == id) else {
        return (None, None);
    };
    (at.checked_sub(1).map(|i| order[i]), order.get(at + 1).copied())
}

/// The page a link to `target` goes to: the first, in reading order, with
/// that title.
pub fn resolve<'a>(pages: &'a [PageSummary], target: &str) -> Option<&'a PageSummary> {
    let key = title_key(target);
    reading_order(pages).into_iter().find(|page| title_key(&page.title) == key)
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    #[test]
    fn links_are_picked_out_of_text() {
        use Piece::*;
        assert_eq!(
            split_links("See [[Setup]] and [[Rules|the rules]]."),
            [
                Text("See "),
                Link { target: "Setup", label: "Setup" },
                Text(" and "),
                Link { target: "Rules", label: "the rules" },
                Text(".")
            ]
        );
        assert_eq!(split_links("[[ ]] and [[open"), [Text("[["), Text(" ]] and [[open")]);
        assert_eq!(split_links("plain"), [Text("plain")]);
    }

    #[test]
    fn link_targets_skip_code_and_repeat_once() {
        let body = "Read [[Setup]], then [[setup]] again.\n\n`[[Not a link]]`\n\n```\n[[Nor this]]\n```\n\n- [[Rules]]";
        assert_eq!(link_targets(body), ["setup", "rules"]);
    }

    #[test]
    fn headings_get_unique_anchors() {
        let found = headings("# Getting started\n\ntext\n\n## Install `ant`\n\n## Getting started\n\n### ???");
        let anchors: Vec<(u8, &str)> = found.iter().map(|h| (h.level, h.anchor.as_str())).collect();
        assert_eq!(
            anchors,
            [(1, "h-getting-started"), (2, "h-install-ant"), (2, "h-getting-started-2"), (3, "h-section")]
        );
        assert_eq!(found[1].text, "Install ant");
    }

    fn page(id: u128, parent: Option<u128>, title: &str) -> PageSummary {
        PageSummary {
            id: Uuid::from_u128(id),
            space_id: Uuid::nil(),
            parent_id: parent.map(Uuid::from_u128),
            title: title.into(),
            emoji: None,
            is_template: false,
            updated_at: Utc::now(),
            folder: false,
        }
    }

    #[test]
    fn headings_show_link_labels() {
        let found = headings("## See [[Setup|the setup]]");
        assert_eq!((found[0].text.as_str(), found[0].anchor.as_str()), ("See the setup", "h-see-the-setup"));
    }

    #[test]
    fn excerpts_are_plain_and_cut_at_a_word() {
        assert_eq!(
            excerpt("# Rules\n\nOne **sees** the [[Room|room]].\n\n- `two`", 100),
            "Rules One sees the room. two"
        );
        assert_eq!(excerpt("alpha beta gamma delta", 12), "alpha beta…");
        assert_eq!(excerpt("", 10), "");
        // A picture is its file's name, not where it's kept.
        assert_eq!(
            excerpt(
                "See ![Bucket: dropbox-files, Key: users/123/files/photo.jpg, Size: 4.2 MB](/api/card-images/x) here",
                100
            ),
            "See photo.jpg · 4.2 MB here"
        );
    }

    #[test]
    fn outline_and_links_follow_reading_order() {
        let pages = [
            page(1, None, "Intro"),
            page(2, None, "Rules"),
            page(3, Some(1), "Setup"),
            page(4, Some(3), "rules"),
            page(5, None, ""),
        ];
        let depths: Vec<(u128, usize)> = outline(&pages).iter().map(|(p, d)| (p.id.as_u128(), *d)).collect();
        assert_eq!(depths, [(1, 0), (3, 1), (4, 2), (2, 0), (5, 0)]);
        let table = link_table(&pages, |p| format!("/p/{}", p.id.as_u128()));
        assert_eq!(
            table,
            [("intro".into(), "/p/1".into()), ("setup".into(), "/p/3".into()), ("rules".into(), "/p/4".into())]
        );
    }

    #[test]
    fn contents_fold_all_but_the_way_to_the_page_read() {
        // 1 > 3 > 4, 2 > 6, 5
        let pages = [
            page(1, None, "Intro"),
            page(2, None, "Rules"),
            page(3, Some(1), "Setup"),
            page(4, Some(3), "More"),
            page(5, None, "End"),
            page(6, Some(2), "Scoring"),
        ];
        let shown = |current: u128, opened: &[(u128, bool)]| -> Vec<(u128, bool)> {
            let opened = opened.iter().map(|(id, open)| (Uuid::from_u128(*id), *open)).collect();
            contents(&pages, Uuid::from_u128(current), &opened)
                .iter()
                .map(|row| (row.page.id.as_u128(), row.open))
                .collect()
        };
        // Reading 4: its chapter is open, the others folded.
        assert_eq!(shown(4, &[]), [(1, true), (3, true), (4, false), (2, false), (5, false)]);
        // Reading 3 shows what's under it too.
        assert_eq!(shown(3, &[]), [(1, true), (3, true), (4, false), (2, false), (5, false)]);
        // Folded and unfolded by hand.
        assert_eq!(shown(4, &[(1, false), (2, true)]), [(1, false), (2, true), (6, false), (5, false)]);
        assert_eq!(path_to(&pages, Uuid::from_u128(4)), [4, 3, 1].map(Uuid::from_u128));
    }

    #[test]
    fn wikis_open_on_their_home_or_else_their_first_page() {
        let pages = [page(1, None, "Intro"), page(2, None, "Rules"), page(3, Some(1), "Setup")];
        assert_eq!(home(&pages, Some(Uuid::from_u128(3))).unwrap().id.as_u128(), 3);
        assert_eq!(home(&pages, None).unwrap().id.as_u128(), 1);
        // Trashed, or in another space: not among them.
        assert_eq!(home(&pages, Some(Uuid::from_u128(9))).unwrap().id.as_u128(), 1);
        assert!(home(&[], Some(Uuid::from_u128(1))).is_none());
    }

    #[test]
    fn pages_read_depth_first_with_neighbors() {
        let pages = [page(1, None, "Intro"), page(2, None, "Rules"), page(3, Some(1), "Setup")];
        let order: Vec<u128> = reading_order(&pages).iter().map(|p| p.id.as_u128()).collect();
        assert_eq!(order, [1, 3, 2]);
        let (prev, next) = neighbors(&pages, Uuid::from_u128(3));
        assert_eq!((prev.unwrap().id.as_u128(), next.unwrap().id.as_u128()), (1, 2));
        assert_eq!(neighbors(&pages, Uuid::from_u128(1)).0, None);
        assert_eq!(resolve(&pages, " setup ").unwrap().id.as_u128(), 3);
        assert!(resolve(&pages, "Missing").is_none());
    }

    #[test]
    fn searches_need_two_characters_and_are_capped() {
        assert_eq!(search_text("  dice  ").as_deref(), Some("dice"));
        assert_eq!(search_text(" a "), None);
        assert_eq!(search_text("   "), None);
        assert_eq!(search_text(&"x".repeat(500)).unwrap().chars().count(), MAX_SEARCH);
    }

    #[test]
    fn snippets_show_the_match_as_plain_text() {
        // Short: the whole page, without its Markdown.
        assert_eq!(
            snippet("## Setup\n\nRoll **two** dice, see [[Rules|the rules]].", "DICE", 80),
            "Setup Roll two dice, see the rules."
        );
        // Long: around the match, cut at words, marked where it's cut.
        let body = format!(
            "{} The dragon sleeps under the mountain. {}",
            "Lorem ipsum dolor sit amet. ".repeat(10),
            "Consectetur adipiscing elit. ".repeat(10)
        );
        let shown = snippet(&body, "dragon", 60);
        assert!(shown.starts_with('…') && shown.ends_with('…'), "{shown}");
        assert!(shown.contains("The dragon sleeps"), "{shown}");
        assert!(shown.chars().count() <= 62, "{shown}");
        // Not in what shows (the title matched): the page's start.
        assert_eq!(snippet("Plain words here.", "dragon", 80), "Plain words here.");
        // Case folding that changes length doesn't shift the match.
        assert!(snippet(&format!("{}İstanbul ferry times", "word ".repeat(40)), "ferry", 30).contains("ferry"));
    }
}
